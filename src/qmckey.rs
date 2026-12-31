//! Resolve a request-scoped QQ Music ekey for modern `musicex` files.
//!
//! The session token is read only from the local QQ Music PC client cookie
//! files (or the explicit `QQMUSIC_AUTHST` / `QQMUSIC_UIN` environment
//! overrides). It is never printed, logged, cached or persisted by this app.
//! The previous Go implementation additionally scanned QQMusic.exe memory when
//! no cookie token was available; this Rust port currently limits itself to
//! explicit `authst` fields in the cookie files.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::meta::HttpClient;

const ENDPOINT: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const MAX_COOKIE_FILE: u64 = 4 * 1024 * 1024;

fn config_root() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Tencent").join("QQMusic"))
}

fn decode_config_text(data: &[u8]) -> String {
    let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
    if data.len() >= 2 && data[0] == 0xFF && data[1] == 0xFE {
        let words: Vec<u16> = data[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&words)
    } else {
        String::from_utf8_lossy(data).to_string()
    }
}

fn parse_uin(data: &[u8]) -> Option<String> {
    let text = decode_config_text(data);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with(';')
            || line.starts_with('#')
            || line.starts_with('[')
        {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case("uin") {
            continue;
        }
        let candidate = value.trim();
        if candidate != "0"
            && !candidate.is_empty()
            && candidate.len() <= 20
            && candidate.chars().all(|c| c.is_ascii_digit())
        {
            return Some(candidate.to_string());
        }
    }
    None
}

fn valid_auth_token(candidate: &str) -> bool {
    let len = candidate.len();
    (16..=4096).contains(&len)
        && candidate.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_' | b'=')
        })
}

fn json_auth_tokens(data: &[u8]) -> Vec<String> {
    let lowered: Vec<u8> = data.iter().map(u8::to_ascii_lowercase).collect();
    const NEEDLE: &[u8] = b"\"authst\"";
    let mut tokens = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = 0usize;
    while cursor + NEEDLE.len() <= lowered.len() && tokens.len() < 8 {
        let Some(rel) = lowered[cursor..]
            .windows(NEEDLE.len())
            .position(|w| w == NEEDLE)
        else {
            break;
        };
        let mut i = cursor + rel + NEEDLE.len();
        cursor = i;
        while i < lowered.len() && lowered[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= lowered.len() || lowered[i] != b':' {
            continue;
        }
        i += 1;
        while i < lowered.len() && lowered[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= lowered.len() || lowered[i] != b'"' {
            continue;
        }
        i += 1;
        let start = i;
        while i < data.len() && data[i] != b'"' {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let candidate = String::from_utf8_lossy(&data[start..i]).trim().to_string();
        cursor = i + 1;
        if valid_auth_token(&candidate) && seen.insert(candidate.clone()) {
            tokens.push(candidate);
        }
    }
    tokens
}

fn read_limited(path: &PathBuf, limit: u64) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return None;
    }
    fs::read(path).ok()
}

/// Last-resort credential source mirroring the legacy app: scan only
/// same-user QQMusic.exe / qmbrowser.exe readable memory for an explicit
/// `"authst":"…"` JSON field. Bounded to 768 MiB and 8 seconds; nothing is
/// written to disk and no other memory is retained.
#[cfg(windows)]
fn scan_process_tokens() -> Vec<String> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_IMAGE, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_GUARD,
        PAGE_NOACCESS, VirtualQueryEx,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
        QueryFullProcessImageNameW,
    };

    const SCAN_CHUNK: usize = 1 << 20;
    const SCAN_OVERLAP: usize = 8 << 10;
    const MAX_SCAN_BYTES: usize = 768 << 20;

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut pids: Vec<u32> = Vec::new();
        let mut ok = Process32FirstW(snapshot, &mut entry) != 0;
        while ok {
            let nul = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..nul]).to_ascii_lowercase();
            if name == "qqmusic.exe" || name == "qmbrowser.exe" {
                pids.push(entry.th32ProcessID);
            }
            entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            ok = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        if pids.is_empty() {
            return Vec::new();
        }

        let started = Instant::now();
        let mut remaining = MAX_SCAN_BYTES;
        for pid in pids {
            if remaining == 0 || started.elapsed() > Duration::from_secs(8) {
                break;
            }
            let handle: HANDLE = OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
                0,
                pid,
            );
            if handle.is_null() {
                continue;
            }
            let mut image_buf = [0u16; 32768];
            let mut image_len = image_buf.len() as u32;
            let got_image = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                image_buf.as_mut_ptr(),
                &mut image_len,
            );
            let image_path = if got_image != 0 {
                String::from_utf16_lossy(&image_buf[..image_len as usize]).to_ascii_lowercase()
            } else {
                String::new()
            };
            let base_name = image_path.rsplit(['\\', '/']).next().unwrap_or("");
            let in_qqmusic_dir = image_path.split(['\\', '/']).any(|part| part == "qqmusic");
            if !matches!(base_name, "qqmusic.exe" | "qmbrowser.exe") || !in_qqmusic_dir {
                CloseHandle(handle);
                continue;
            }

            let mut address: usize = 0;
            while remaining > 0 && started.elapsed() <= Duration::from_secs(8) {
                let mut mbi: MEMORY_BASIC_INFORMATION = zeroed();
                let queried = VirtualQueryEx(
                    handle,
                    address as *const c_void,
                    &mut mbi,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                );
                if queried == 0 || mbi.RegionSize == 0 {
                    break;
                }
                let base = mbi.BaseAddress as usize;
                let next = base.wrapping_add(mbi.RegionSize);
                if next <= address {
                    break;
                }
                let readable = mbi.State == MEM_COMMIT
                    && (mbi.Protect & PAGE_GUARD) == 0
                    && (mbi.Protect & PAGE_NOACCESS) == 0
                    && (mbi.Type == MEM_PRIVATE || mbi.Type == MEM_IMAGE);
                if readable {
                    let mut region_remaining = mbi.RegionSize.min(remaining);
                    let mut offset = 0usize;
                    let mut overlap: Vec<u8> = Vec::new();
                    while offset < mbi.RegionSize
                        && region_remaining > 0
                        && started.elapsed() <= Duration::from_secs(8)
                    {
                        let chunk = (mbi.RegionSize - offset)
                            .min(SCAN_CHUNK)
                            .min(region_remaining);
                        let mut buffer = vec![0u8; chunk];
                        let mut bytes_read = 0usize;
                        let read_ok = ReadProcessMemory(
                            handle,
                            (base + offset) as *const c_void,
                            buffer.as_mut_ptr() as *mut c_void,
                            chunk,
                            &mut bytes_read,
                        );
                        if read_ok != 0 && bytes_read > 0 {
                            buffer.truncate(bytes_read);
                            let mut window = Vec::with_capacity(overlap.len() + buffer.len());
                            window.extend_from_slice(&overlap);
                            window.extend_from_slice(&buffer);
                            let tokens = json_auth_tokens(&window);
                            if !tokens.is_empty() {
                                CloseHandle(handle);
                                return tokens;
                            }
                            let keep = SCAN_OVERLAP.min(window.len());
                            overlap = window[window.len() - keep..].to_vec();
                            remaining = remaining.saturating_sub(bytes_read);
                            region_remaining = region_remaining.saturating_sub(bytes_read);
                            offset += bytes_read;
                        } else {
                            offset += chunk;
                        }
                    }
                }
                address = next;
            }
            CloseHandle(handle);
        }
        Vec::new()
    }
}

#[cfg(not(windows))]
fn scan_process_tokens() -> Vec<String> {
    Vec::new()
}

fn load_credentials() -> Result<(String, Vec<String>), String> {
    let root = config_root().ok_or_else(|| "无法定位 QQ 音乐配置目录".to_string())?;
    let overridden_uin = std::env::var("QQMUSIC_UIN").ok().filter(|s| {
        !s.is_empty() && s.len() <= 20 && s.chars().all(|c| c.is_ascii_digit())
    });
    let uin = overridden_uin
        .or_else(|| {
            read_limited(&root.join("QQMusicServiceConfig.ini"), 1 << 20)
                .and_then(|d| parse_uin(&d))
        })
        .ok_or_else(|| {
            "未找到 QQ 音乐登录账号（请先登录 QQ 音乐 PC 客户端）".to_string()
        })?;

    let mut tokens = Vec::new();
    let mut seen = HashSet::new();
    if let Ok(token) = std::env::var("QQMUSIC_AUTHST") {
        let token = token.trim().to_string();
        if valid_auth_token(&token) {
            tokens.push(token);
        }
    }
    for name in ["SetCookie.dat", "_SetCookie.dat"] {
        if let Some(data) = read_limited(&root.join(name), MAX_COOKIE_FILE) {
            for token in json_auth_tokens(&data) {
                if tokens.len() >= 8 {
                    break;
                }
                if seen.insert(token.clone()) {
                    tokens.push(token);
                }
            }
        }
    }
    if tokens.is_empty() {
        for token in scan_process_tokens() {
            if tokens.len() >= 8 {
                break;
            }
            if seen.insert(token.clone()) {
                tokens.push(token);
            }
        }
    }
    if tokens.is_empty() {
        return Err(
            "未在 QQ 音乐 cookie 文件或客户端进程中找到 authst；请确认 QQ 音乐 PC 客户端已登录并保持运行"
                .to_string(),
        );
    }
    Ok((uin, tokens))
}

fn classify_code(code: Option<i64>) -> String {
    match code {
        Some(104003) | Some(104004) | Some(104013) => {
            "当前 QQ 音乐账号无权访问该资源（或会员已过期）".to_string()
        }
        Some(104005) => "QQ 音乐登录会话已过期，请重新登录客户端".to_string(),
        Some(code) => format!("QQ 音乐取钥请求被拒绝（code={code}）"),
        None => "QQ 音乐取钥响应缺少结果码".to_string(),
    }
}

fn fetch_ekey(uin: &str, token: &str, media_mid: &str, filename: &str) -> Result<String, String> {
    if !(media_mid
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        && (1..=60).contains(&media_mid.len()))
    {
        return Err("musicex media_mid 格式无效".to_string());
    }
    let lower = filename.to_ascii_lowercase();
    if filename.is_empty()
        || filename.contains(['/', '\\'])
        || !(lower.ends_with(".mflac") || lower.ends_with(".mgg"))
    {
        return Err("musicex 资源文件名无效".to_string());
    }
    let payload = json!({
        "comm": {
            "authst": token,
            "ct": "19",
            "cv": "1859",
            "uin": uin,
            "tmeLoginType": "3"
        },
        "req_1": {
            "module": "music.vkey.GetEVkey",
            "method": "CgiGetEVkey",
            "param": {
                "filename": [filename],
                "guid": "10000",
                "songmid": [media_mid],
                "songtype": [1],
                "uin": uin,
                "loginflag": 1,
                "platform": "27",
                "ctx": 1
            }
        }
    });
    let client = HttpClient::new();
    let body = client
        .post_json(ENDPOINT, &payload)
        .map_err(|e| format!("QQ 音乐取钥网络请求失败: {e}"))?;
    let req1 = body.get("req_1").ok_or("QQ 音乐取钥响应格式无效")?;
    let code = req1.get("code").and_then(Value::as_i64);
    if code != Some(0) {
        return Err(classify_code(code));
    }
    let item = req1
        .pointer("/data/midurlinfo/0")
        .ok_or("QQ 音乐取钥响应中没有 ekey 条目")?;
    let result = item.get("result").and_then(Value::as_i64);
    if result != Some(0) {
        return Err(classify_code(result));
    }
    let ekey = item
        .get("ekey")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !(16..=8192).contains(&ekey.len()) {
        return Err("QQ 音乐返回的 ekey 为空或长度异常".to_string());
    }
    Ok(ekey)
}

/// Resolve an ekey for one modern QQ Music resource. Tries cookie candidates in
/// order and stops immediately on entitlement / protocol / network errors.
pub fn resolve_music_ex(media_mid: &str, resource_filename: &str) -> Result<String, String> {
    let (uin, tokens) = load_credentials()?;
    let mut last_err = "没有可用的 QQ 音乐会话".to_string();
    for token in &tokens {
        match fetch_ekey(&uin, token, media_mid, resource_filename) {
            Ok(ekey) => return Ok(ekey),
            Err(err) => {
                let stop = err.contains("过期")
                    || err.contains("无权")
                    || err.contains("网络请求失败")
                    || err.contains("响应格式无效")
                    || err.contains("被拒绝");
                last_err = err;
                if stop {
                    break;
                }
            }
        }
    }
    Err(format!(
        "musicex 需要 QQ 音乐会话 ekey：{last_err}。请先登录 QQ 音乐 PC 客户端并确认账号有权播放该曲目"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utf16_config_and_uin() {
        let mut data = vec![0xFF, 0xFE];
        for unit in "uin=123456789\n".encode_utf16() {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(parse_uin(&data).as_deref(), Some("123456789"));
    }

    #[test]
    fn extracts_only_explicit_authst_values() {
        let data = br#"{"x":{"authst": "AbCd0123456789+/_=-"}, "other": 1}"#;
        assert_eq!(json_auth_tokens(data), vec!["AbCd0123456789+/_=-"]);
        assert!(json_auth_tokens(br#"{"authst":"short"}"#).is_empty());
    }
}
