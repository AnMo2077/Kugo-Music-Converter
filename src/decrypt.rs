//! Native decryptors for QQ Music (QMC / QTag / musicex), Kugou KGM/KGMA/VPR/KGG,
//! NetEase NCM and Kuwo KWM containers. Everything here is pure Rust; the
//! original Go/Wails implementation preserved on the `legacy-go` branch is
//! only a reference.
//!
//! The QMC helpers are a faithful port of unlock-music's algorithms (MIT).
//! KGG database decryption is a port of the Kugou PC database loader used by
//! the previous app. Secrets are only kept in memory; database pages are
//! deserialized directly into SQLite's memory database and never written to disk.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, KeyInit};
use base64::Engine as _;
use md5::{Digest as _, Md5};
use rusqlite::Connection;
use rusqlite::serialize::OwnedData;
use rusqlite::DatabaseName;
use serde::Deserialize;

use crate::qmckey;

pub const PLAIN_AUDIO_EXTS: [&str; 8] = ["mp3", "flac", "ogg", "m4a", "wav", "aac", "wma", "dff"];
pub const ENCRYPTED_EXTS: [&str; 32] = [
    "kgg", "kgm", "kgma", "vpr", "ncm", "kwm", "qmc0", "qmc2", "qmc3", "qmc4", "qmc6", "qmc8",
    "qmcflac", "qmcogg", "tkm", "mflac", "mgg", "mflac0", "mflac1", "mflaca", "mflach", "mflacl",
    "mflacm", "mgg0", "mgg1", "mgga", "mggh", "mggl", "mggm", "bkcmp3", "bkcm4a", "bkcflac",
];

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct NcmMeta {
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub format: String,
    pub cover_url: String,
}

#[derive(Debug, Clone)]
pub struct DecryptedAudio {
    pub bytes: Vec<u8>,
    pub ext: String,
    pub note: String,
    #[allow(dead_code)]
    pub ncm_meta: Option<NcmMeta>,
}

impl DecryptedAudio {
    fn new(bytes: Vec<u8>, fallback_ext: &str, note: impl Into<String>) -> Result<Self, String> {
        let ext = sniff_audio_ext(&bytes)
            .map(str::to_string)
            .unwrap_or_else(|| fallback_ext.to_string());
        if !PLAIN_AUDIO_EXTS.contains(&ext.as_str()) {
            return Err(format!("解密成功但无法识别输出音频格式（检测为 {ext}）"));
        }
        Ok(Self {
            bytes,
            ext,
            note: note.into(),
            ncm_meta: None,
        })
    }
}

pub fn is_encrypted_ext(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    ENCRYPTED_EXTS.contains(&lower.as_str())
}

pub fn is_encrypted_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(is_encrypted_ext)
        .unwrap_or(false)
}

pub fn is_plain_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| PLAIN_AUDIO_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub fn is_supported_input(path: &Path) -> bool {
    is_plain_audio(path) || is_encrypted_file(path)
}

/// Inspect an audio header and return its conventional extension (without dot).
pub fn sniff_audio_ext(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"fLaC") {
        return Some("flac");
    }
    if head.starts_with(b"ID3") {
        return Some("mp3");
    }
    if head.len() >= 2 && head[0] == 0xFF && (head[1] == 0xF1 || head[1] == 0xF9) {
        return Some("aac");
    }
    if head.len() >= 2 && head[0] == 0xFF && (head[1] & 0xE0) == 0xE0 {
        return Some("mp3");
    }
    if head.len() >= 8 && &head[4..8] == b"ftyp" {
        return Some("m4a");
    }
    if head.starts_with(&[0x30, 0x26, 0xB2, 0x75]) {
        return Some("wma");
    }
    if head.starts_with(b"FRM8") {
        return Some("dff");
    }
    if head.starts_with(b"RIFF") {
        return Some("wav");
    }
    if head.starts_with(b"OggS") {
        return Some("ogg");
    }
    None
}

pub fn detect_audio_ext(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut head = [0u8; 16];
    let n = std::io::Read::read(&mut file, &mut head).ok()?;
    sniff_audio_ext(&head[..n]).map(str::to_string)
}

pub fn format_header_hex(head: &[u8], limit: usize) -> String {
    if head.is_empty() {
        return "empty".to_string();
    }
    head.iter()
        .take(limit.min(head.len()))
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Decrypt one recognized container and return plain audio bytes plus the
/// sniffed real container extension. Plain audio files are rejected here.
pub fn decrypt_file(path: &Path) -> Result<DecryptedAudio, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if is_plain_audio(path) {
        return Err("明文音频无需解密".to_string());
    }
    let data = fs::read(path).map_err(|e| format!("读取文件失败: {e}"))?;
    if data.is_empty() {
        return Err("文件为空".to_string());
    }
    match ext.as_str() {
        "kgm" | "kgma" | "vpr" => decrypt_kgm(&data, path),
        "kgg" => decrypt_kgg(&data, path),
        "ncm" => decrypt_ncm(&data),
        "kwm" => decrypt_kwm(&data),
        _ if ext.starts_with("qmc") || ext == "tkm" || ext.starts_with("mflac") || ext.starts_with("mgg") || ext == "mgg" || ext.starts_with("bkc") => {
            decrypt_qmc(&data, path)
        }
        _ => Err(format!("不支持的加密格式 .{ext}")),
    }
}

// ===========================================================================
// QMC family
// ===========================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QmcKind {
    Legacy,
    QTag,
    STag,
    MusicEx,
}

#[derive(Clone, Debug)]
struct QmcInspect {
    kind: QmcKind,
    audio_len: usize,
    footer_size: usize,
    music_ex: Option<MusicExInfo>,
}

#[derive(Clone, Debug)]
struct MusicExInfo {
    media_mid: String,
    resource_filename: String,
}

const MUSICEX_MAGIC: &[u8] = b"musicex\0";
const MUSICEX_FOOTER_SIZE: usize = 0xC0;
const MUSICEX_VERSION: u32 = 1;

fn inspect_qmc(data: &[u8], path: &Path) -> Result<QmcInspect, String> {
    let n = data.len();
    if n < 4 {
        return Err("QMC 文件过小".to_string());
    }
    if n >= 16 && &data[n - 8..n] == MUSICEX_MAGIC {
        let footer_size = u32::from_le_bytes(data[n - 16..n - 12].try_into().unwrap()) as usize;
        let version = u32::from_le_bytes(data[n - 12..n - 8].try_into().unwrap());
        if footer_size != MUSICEX_FOOTER_SIZE || version != MUSICEX_VERSION {
            return Err(format!(
                "不支持的 musicex 容器（footer={footer_size}, version={version}）"
            ));
        }
        if footer_size + 16 > n {
            return Err("musicex 文件头信息不完整".to_string());
        }
        let footer = &data[n - footer_size..n];
        let media_mid = decode_fixed_utf16le(&footer[0x0C..0x48], "media_mid")?;
        let resource_filename =
            decode_fixed_utf16le(&footer[0x48..0x8C], "resource filename")?;
        if media_mid.is_empty() || resource_filename.is_empty() {
            return Err("musicex 缺少 media_mid 或资源文件名".to_string());
        }
        let lower = resource_filename.to_ascii_lowercase();
        if resource_filename.contains(['/', '\\'])
            || resource_filename == "."
            || resource_filename == ".."
            || !(lower.ends_with(".mflac") || lower.ends_with(".mgg"))
        {
            return Err("musicex 资源文件名无效".to_string());
        }
        let _ = path;
        return Ok(QmcInspect {
            kind: QmcKind::MusicEx,
            audio_len: n - footer_size,
            footer_size,
            music_ex: Some(MusicExInfo {
                media_mid,
                resource_filename,
            }),
        });
    }

    if n >= 8 {
        let marker = &data[n - 4..n];
        if marker == b"QTag" || marker == b"STag" {
            let payload = u32::from_be_bytes(data[n - 8..n - 4].try_into().unwrap()) as usize;
            let footer = payload.saturating_add(8);
            if footer < 16 || footer > 65536 || footer >= n {
                return Err("QTag/STag 尾部长度无效".to_string());
            }
            return Ok(QmcInspect {
                kind: if marker == b"QTag" {
                    QmcKind::QTag
                } else {
                    QmcKind::STag
                },
                audio_len: n - footer,
                footer_size: footer,
                music_ex: None,
            });
        }
    }

    let payload = u32::from_le_bytes(data[n - 4..n].try_into().unwrap()) as usize;
    let footer = payload.saturating_add(4);
    if payload > 0 && payload <= 65532 && footer >= 16 && footer <= 65536 && footer < n {
        Ok(QmcInspect {
            kind: QmcKind::Legacy,
            audio_len: n - footer,
            footer_size: footer,
            music_ex: None,
        })
    } else {
        Ok(QmcInspect {
            kind: QmcKind::Legacy,
            audio_len: n,
            footer_size: 0,
            music_ex: None,
        })
    }
}

fn decode_fixed_utf16le(field: &[u8], name: &str) -> Result<String, String> {
    if field.len() % 2 != 0 {
        return Err(format!("musicex {name} 字段长度错误"));
    }
    let units: Vec<u16> = field
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let Some(end) = units.iter().position(|&u| u == 0) else {
        return Err(format!("musicex {name} 未以 NUL 结尾"));
    };
    if units[end + 1..].iter().any(|&u| u != 0) {
        return Err(format!("musicex {name} 终止符后存在非零数据"));
    }
    String::from_utf16(&units[..end]).map_err(|_| format!("musicex {name} 不是有效 UTF-16"))
}

fn decrypt_qmc(data: &[u8], path: &Path) -> Result<DecryptedAudio, String> {
    let inspect = inspect_qmc(data, path)?;
    let mut audio = data[..inspect.audio_len].to_vec();
    let note: String;
    match inspect.kind {
        QmcKind::STag => {
            return Err("STag 容器不包含内嵌密钥，当前 Rust 版不支持自动取钥".to_string());
        }
        QmcKind::MusicEx => {
            let info = inspect.music_ex.as_ref().ok_or("musicex 缺少元数据")?;
            let ekey = qmckey::resolve_music_ex(&info.media_mid, &info.resource_filename)?;
            let key = derive_ekey(&ekey).map_err(|e| format!("ekey 解析失败: {e}"))?;
            let cipher = QmcCipher::from_key(&key)?;
            cipher.decrypt(&mut audio, 0);
            note = "musicex · QQ 音乐会话 ekey".to_string();
        }
        QmcKind::QTag => {
            let meta = &data[inspect.audio_len..data.len() - 8];
            let text = String::from_utf8_lossy(meta);
            let parts: Vec<&str> = text.split(',').collect();
            if parts.len() != 3 {
                return Err("QTag 元数据格式无效".to_string());
            }
            let key = derive_key(parts[0].as_bytes()).map_err(|e| format!("QTag 密钥解析失败: {e}"))?;
            let cipher = QmcCipher::from_key(&key)?;
            cipher.decrypt(&mut audio, 0);
            note = "QTag · 内嵌密钥".to_string();
        }
        QmcKind::Legacy => {
            let key = if inspect.footer_size > 0 {
                let raw = &data[inspect.audio_len..data.len() - 4];
                let mut end = raw.len();
                while end > 0 && raw[end - 1] == 0 {
                    end -= 1;
                }
                if end == 0 {
                    Vec::new()
                } else {
                    derive_key(&raw[..end]).map_err(|e| format!("内嵌密钥解析失败: {e}"))?
                }
            } else {
                Vec::new()
            };
            let cipher = QmcCipher::from_key(&key)?;
            cipher.decrypt(&mut audio, 0);
            note = if key.is_empty() {
                "QMC 静态密钥".to_string()
            } else {
                "QMC 内嵌密钥".to_string()
            };
        }
    }
    // Reject obviously wrong keys early instead of writing garbage.
    if sniff_audio_ext(&audio).is_none() {
        return Err(format!(
            "QMC 解密结果不是已知音频格式（头部: {}）",
            format_header_hex(&audio[..audio.len().min(16)], 16)
        ));
    }
    let out = DecryptedAudio::new(audio, "mp3", note)?;
    Ok(out)
}

const STATIC_CIPHER_BOX: [u8; 256] = [
    0x77, 0x48, 0x32, 0x73, 0xDE, 0xF2, 0xC0, 0xC8, 0x95, 0xEC, 0x30, 0xB2, 0x51, 0xC3, 0xE1, 0xA0,
    0x9E, 0xE6, 0x9D, 0xCF, 0xFA, 0x7F, 0x14, 0xD1, 0xCE, 0xB8, 0xDC, 0xC3, 0x4A, 0x67, 0x93, 0xD6,
    0x28, 0xC2, 0x91, 0x70, 0xCA, 0x8D, 0xA2, 0xA4, 0xF0, 0x08, 0x61, 0x90, 0x7E, 0x6F, 0xA2, 0xE0,
    0xEB, 0xAE, 0x3E, 0xB6, 0x67, 0xC7, 0x92, 0xF4, 0x91, 0xB5, 0xF6, 0x6C, 0x5E, 0x84, 0x40, 0xF7,
    0xF3, 0x1B, 0x02, 0x7F, 0xD5, 0xAB, 0x41, 0x89, 0x28, 0xF4, 0x25, 0xCC, 0x52, 0x11, 0xAD, 0x43,
    0x68, 0xA6, 0x41, 0x8B, 0x84, 0xB5, 0xFF, 0x2C, 0x92, 0x4A, 0x26, 0xD8, 0x47, 0x6A, 0x7C, 0x95,
    0x61, 0xCC, 0xE6, 0xCB, 0xBB, 0x3F, 0x47, 0x58, 0x89, 0x75, 0xC3, 0x75, 0xA1, 0xD9, 0xAF, 0xCC,
    0x08, 0x73, 0x17, 0xDC, 0xAA, 0x9A, 0xA2, 0x16, 0x41, 0xD8, 0xA2, 0x06, 0xC6, 0x8B, 0xFC, 0x66,
    0x34, 0x9F, 0xCF, 0x18, 0x23, 0xA0, 0x0A, 0x74, 0xE7, 0x2B, 0x27, 0x70, 0x92, 0xE9, 0xAF, 0x37,
    0xE6, 0x8C, 0xA7, 0xBC, 0x62, 0x65, 0x9C, 0xC2, 0x08, 0xC9, 0x88, 0xB3, 0xF3, 0x43, 0xAC, 0x74,
    0x2C, 0x0F, 0xD4, 0xAF, 0xA1, 0xC3, 0x01, 0x64, 0x95, 0x4E, 0x48, 0x9F, 0xF4, 0x35, 0x78, 0x95,
    0x7A, 0x39, 0xD6, 0x6A, 0xA0, 0x6D, 0x40, 0xE8, 0x4F, 0xA8, 0xEF, 0x11, 0x1D, 0xF3, 0x1B, 0x3F,
    0x3F, 0x07, 0xDD, 0x6F, 0x5B, 0x19, 0x30, 0x19, 0xFB, 0xEF, 0x0E, 0x37, 0xF0, 0x0E, 0xCD, 0x16,
    0x49, 0xFE, 0x53, 0x47, 0x13, 0x1A, 0xBD, 0xA4, 0xF1, 0x40, 0x19, 0x60, 0x0E, 0xED, 0x68, 0x09,
    0x06, 0x5F, 0x4D, 0xCF, 0x3D, 0x1A, 0xFE, 0x20, 0x77, 0xE4, 0xD9, 0xDA, 0xF9, 0xA4, 0x2B, 0x76,
    0x1C, 0x71, 0xDB, 0x00, 0xBC, 0xFD, 0x0C, 0x6C, 0xA5, 0x47, 0xF7, 0xF6, 0x00, 0x79, 0x4A, 0x11,
];

enum QmcCipher {
    Static,
    Map { masks: Vec<u8> },
    Rc4 { key: Vec<u8>, boxed: Vec<u8>, hash: u32 },
}

impl QmcCipher {
    fn from_key(key: &[u8]) -> Result<Self, String> {
        if key.is_empty() {
            Ok(Self::Static)
        } else if key.len() <= 300 {
            let size = key.len();
            let mut masks = vec![0u8; 0x8000];
            for (offset, mask) in masks.iter_mut().enumerate() {
                let idx = (offset.wrapping_mul(offset).wrapping_add(71214)) % size;
                let v = key[idx];
                let r = ((idx as u8 & 0x7) + 4) % 8;
                *mask = (v << r) | (v >> r);
            }
            Ok(Self::Map { masks })
        } else {
            let n = key.len();
            let mut boxed: Vec<u8> = (0..n).map(|i| i as u8).collect();
            let mut j = 0usize;
            for i in 0..n {
                j = (j + boxed[i] as usize + key[i % n] as usize) % n;
                boxed.swap(i, j);
            }
            let mut hash: u32 = 1;
            for &v in key {
                if v == 0 {
                    continue;
                }
                let next = hash.wrapping_mul(v as u32);
                if next == 0 || next <= hash {
                    break;
                }
                hash = next;
            }
            Ok(Self::Rc4 {
                key: key.to_vec(),
                boxed,
                hash,
            })
        }
    }

    fn decrypt(&self, buf: &mut [u8], offset: usize) {
        match self {
            Self::Static => {
                for (i, b) in buf.iter_mut().enumerate() {
                    let mut off = offset + i;
                    if off > 0x7FFF {
                        off %= 0x7FFF;
                    }
                    let idx = (off.wrapping_mul(off).wrapping_add(27)) & 0xFF;
                    *b ^= STATIC_CIPHER_BOX[idx];
                }
            }
            Self::Map { masks } => {
                for (i, b) in buf.iter_mut().enumerate() {
                    let mut off = offset + i;
                    if off > 0x7FFF {
                        off %= 0x7FFF;
                    }
                    *b ^= masks[off];
                }
            }
            Self::Rc4 { key, boxed, hash } => decrypt_rc4(buf, offset, key, boxed, *hash),
        }
    }
}

fn rc4_segment_skip(key: &[u8], hash: u32, id: usize) -> usize {
    let n = key.len();
    let seed = key[id % n] as i32;
    if seed == 0 {
        // Guard against float division by zero. Real QQ keys do not use a
        // zero seed at positions that matter; upstream's zero-seed behaviour
        // is platform-dependent.
        return 0;
    }
    let idx = (hash as f64 / ((id + 1) as f64 * seed as f64) * 100.0) as i64;
    (idx % n as i64) as usize
}

fn decrypt_rc4(buf: &mut [u8], offset: usize, key: &[u8], ksa: &[u8], hash: u32) {
    let n = key.len();
    let mut off = offset;
    let mut processed = 0usize;
    let total = buf.len();

    if off < 128 {
        let block = total.min(128 - off);
        for i in 0..block {
            buf[i] ^= key[rc4_segment_skip(key, hash, off + i)];
        }
        off += block;
        processed += block;
        if processed == total {
            return;
        }
    }

    let mut work = vec![0u8; n];
    while processed < total {
        let seg_off = off;
        let until_boundary = 5120 - (seg_off % 5120);
        let block = (total - processed).min(until_boundary.max(1));
        let chunk = &mut buf[processed..processed + block];
        work.copy_from_slice(ksa);
        let mut j = 0usize;
        let mut k = 0usize;
        let skip = (seg_off % 5120) + rc4_segment_skip(key, hash, seg_off / 5120);
        let mut idx: isize = -(skip as isize);
        while idx < chunk.len() as isize {
            j = (j + 1) % n;
            k = (work[j] as usize + k) % n;
            work.swap(j, k);
            if idx >= 0 {
                chunk[idx as usize] ^= work[(work[j] as usize + work[k] as usize) % n];
            }
            idx += 1;
        }
        off += block;
        processed += block;
    }
}

fn tea_decrypt_block(block: &[u8; 8], key: &[u8; 16]) -> [u8; 8] {
    let k = [
        u32::from_be_bytes(key[0..4].try_into().unwrap()),
        u32::from_be_bytes(key[4..8].try_into().unwrap()),
        u32::from_be_bytes(key[8..12].try_into().unwrap()),
        u32::from_be_bytes(key[12..16].try_into().unwrap()),
    ];
    let mut v0 = u32::from_be_bytes(block[0..4].try_into().unwrap());
    let mut v1 = u32::from_be_bytes(block[4..8].try_into().unwrap());
    let delta: u32 = 0x9E37_79B9;
    // Go's NewCipherWithRounds(key, 32) performs 32 Feistel rounds, i.e. 16
    // outer cycles. x/crypto/tea uses big-endian words.
    let mut sum = delta.wrapping_mul(16);
    for _ in 0..16 {
        v1 = v1.wrapping_sub(
            (v0.wrapping_shl(4).wrapping_add(k[2]))
                ^ (v0.wrapping_add(sum))
                ^ (v0.wrapping_shr(5).wrapping_add(k[3])),
        );
        v0 = v0.wrapping_sub(
            (v1.wrapping_shl(4).wrapping_add(k[0]))
                ^ (v1.wrapping_add(sum))
                ^ (v1.wrapping_shr(5).wrapping_add(k[1])),
        );
        sum = sum.wrapping_sub(delta);
    }
    let mut out = [0u8; 8];
    out[..4].copy_from_slice(&v0.to_be_bytes());
    out[4..].copy_from_slice(&v1.to_be_bytes());
    out
}

fn simple_make_key(salt: u8, length: usize) -> Vec<u8> {
    (0..length)
        .map(|i| (((salt as f64) + i as f64 * 0.1).tan().abs() * 100.0) as u8)
        .collect()
}

fn decrypt_tencent_tea(input: &[u8], key: &[u8; 16]) -> Result<Vec<u8>, String> {
    if input.len() % 8 != 0 {
        return Err("密文长度不是 8 的倍数".to_string());
    }
    if input.len() < 16 {
        return Err("密文过短".to_string());
    }
    let mut dest = tea_decrypt_block(&input[..8].try_into().unwrap(), key);
    let pad_len = (dest[0] & 0x7) as usize;
    let out_len_i = input.len() as isize - 1 - pad_len as isize - 2 - 7;
    if out_len_i < 0 {
        return Err("TEA 填充长度无效".to_string());
    }
    let out_len = out_len_i as usize;
    let mut out = vec![0u8; out_len];
    let mut iv_prev = [0u8; 8];
    let mut iv_cur = input[..8].to_vec();
    let mut in_pos = 8usize;
    let mut dest_idx = 1 + pad_len;
    let crypt_block = |dest: &mut [u8; 8], iv_prev: &mut [u8; 8], iv_cur: &mut Vec<u8>, in_pos: &mut usize| -> Result<(), String> {
        if *in_pos + 8 > input.len() {
            return Err("TEA 密文截断".to_string());
        }
        iv_prev.copy_from_slice(iv_cur);
        *iv_cur = input[*in_pos..*in_pos + 8].to_vec();
        for i in 0..8 {
            dest[i] ^= input[*in_pos + i];
        }
        *dest = tea_decrypt_block(dest, key);
        *in_pos += 8;
        Ok(())
    };
    let mut salt_done = 0usize;
    while salt_done < 2 {
        if dest_idx < 8 {
            dest_idx += 1;
            salt_done += 1;
        } else if dest_idx == 8 {
            crypt_block(&mut dest, &mut iv_prev, &mut iv_cur, &mut in_pos)?;
            dest_idx = 0;
        }
    }
    let mut out_pos = 0usize;
    while out_pos < out_len {
        if dest_idx < 8 {
            out[out_pos] = dest[dest_idx] ^ iv_prev[dest_idx];
            dest_idx += 1;
            out_pos += 1;
        } else if dest_idx == 8 {
            crypt_block(&mut dest, &mut iv_prev, &mut iv_cur, &mut in_pos)?;
            dest_idx = 0;
        }
    }
    for _ in 0..7 {
        if dest_idx >= 8 {
            crypt_block(&mut dest, &mut iv_prev, &mut iv_cur, &mut in_pos)?;
            dest_idx = 0;
        }
        if dest[dest_idx] != iv_prev[dest_idx] {
            return Err("TEA 零校验失败".to_string());
        }
        dest_idx += 1;
    }
    Ok(out)
}

fn derive_key_v1(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() < 16 {
        return Err("密钥长度不足".to_string());
    }
    let simple = simple_make_key(106, 8);
    let mut tea_key = [0u8; 16];
    for i in 0..8 {
        tea_key[i << 1] = simple[i];
        tea_key[i << 1 | 1] = raw[i];
    }
    let decrypted = decrypt_tencent_tea(&raw[8..], &tea_key)?;
    let mut out = raw[..8].to_vec();
    out.extend_from_slice(&decrypted);
    Ok(out)
}

fn derive_key_v2(raw: &[u8]) -> Result<Vec<u8>, String> {
    const V2_KEY1: [u8; 16] = [
        0x33, 0x38, 0x36, 0x5A, 0x4A, 0x59, 0x21, 0x40, 0x23, 0x2A, 0x24, 0x25, 0x5E, 0x26, 0x29,
        0x28,
    ];
    const V2_KEY2: [u8; 16] = [
        0x2A, 0x2A, 0x23, 0x21, 0x28, 0x23, 0x24, 0x25, 0x26, 0x5E, 0x61, 0x31, 0x63, 0x5A, 0x2C,
        0x54,
    ];
    let first = decrypt_tencent_tea(raw, &V2_KEY1)?;
    let second = decrypt_tencent_tea(&first, &V2_KEY2)?;
    base64::engine::general_purpose::STANDARD
        .decode(second)
        .map_err(|e| format!("V2 密钥 base64 解码失败: {e}"))
}

fn derive_key(raw_key: &[u8]) -> Result<Vec<u8>, String> {
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(raw_key)
        .map_err(|e| format!("密钥 base64 解码失败: {e}"))?;
    const PREFIX: &[u8] = b"QQMusic EncV2,Key:";
    let unwrapped = if let Some(rest) = decoded.strip_prefix(PREFIX) {
        derive_key_v2(rest)?
    } else {
        decoded
    };
    derive_key_v1(&unwrapped)
}

fn derive_ekey(ekey: &str) -> Result<Vec<u8>, String> {
    let key = derive_key(ekey.trim().as_bytes())?;
    if key.is_empty() {
        return Err("ekey 解析结果为空".to_string());
    }
    Ok(key)
}

// ===========================================================================
// KGM / KGMA / VPR (crypto v3) and KGG (crypto v5 with ekey database)
// ===========================================================================

const KGM_HEADER: [u8; 16] = [
    0x7C, 0xD5, 0x32, 0xEB, 0x86, 0x02, 0x7F, 0x4B, 0xA8, 0xAF, 0xA6, 0x8E, 0x0F, 0xFF,
    0x99, 0x14,
];
const VPR_HEADER: [u8; 16] = [
    0x05, 0x28, 0xBC, 0x96, 0xE9, 0xE4, 0x5A, 0x43, 0x91, 0xAA, 0xBD, 0xD0, 0x7A, 0xF5,
    0x36, 0x31,
];

fn kugou_md5(input: &[u8]) -> [u8; 16] {
    let digest = Md5::digest(input);
    let mut out = [0u8; 16];
    for i in (0..16).step_by(2) {
        out[i] = digest[14 - i];
        out[i + 1] = digest[14 - i + 1];
    }
    out
}

fn kgm_slot_key(slot: u32) -> Option<[u8; 4]> {
    match slot {
        1 => Some([0x6C, 0x2C, 0x2F, 0x27]),
        _ => None,
    }
}

fn decrypt_kgm(data: &[u8], path: &Path) -> Result<DecryptedAudio, String> {
    if data.len() < 0x3C {
        return Err("KGM 文件头不完整".to_string());
    }
    let header = &data[..16];
    if header != KGM_HEADER && header != VPR_HEADER {
        return Err("KGM/KGMA/VPR magic 不匹配".to_string());
    }
    let audio_offset = u32::from_le_bytes(data[0x10..0x14].try_into().unwrap()) as usize;
    let version = u32::from_le_bytes(data[0x14..0x18].try_into().unwrap());
    let slot = u32::from_le_bytes(data[0x18..0x1C].try_into().unwrap());
    if audio_offset < 0x3C || audio_offset >= data.len() {
        return Err("KGM 音频偏移无效".to_string());
    }
    let mut audio = data[audio_offset..].to_vec();
    match version {
        3 => {
            let slot_key = kgm_slot_key(slot).ok_or_else(|| format!("KGM v3 未知密钥槽 {slot}"))?;
            let slot_box = kugou_md5(&slot_key);
            let mut file_box = kugou_md5(&data[0x2C..0x3C]).to_vec();
            file_box.push(0x6B);
            for (i, b) in audio.iter_mut().enumerate() {
                let pos = i as u32;
                *b ^= file_box[i % 17];
                *b ^= *b << 4;
                *b ^= slot_box[i % 16];
                *b ^= (pos as u8) ^ ((pos >> 8) as u8) ^ ((pos >> 16) as u8) ^ ((pos >> 24) as u8);
            }
            DecryptedAudio::new(audio, "mp3", "KGM v3 · 原生解密")
        }
        5 => {
            if data.len() < 0x48 {
                return Err("KGM v5 文件头不完整".to_string());
            }
            let hash_len = u32::from_le_bytes(data[0x44..0x48].try_into().unwrap()) as usize;
            if hash_len == 0 || hash_len > 256 || 0x48 + hash_len > data.len() {
                return Err("KGM v5 audio hash 长度无效".to_string());
            }
            let audio_hash = String::from_utf8_lossy(&data[0x48..0x48 + hash_len]).to_string();
            let ekey = lookup_kgg_ekey(&audio_hash, path)?;
            let key = derive_ekey(&ekey).map_err(|e| format!("KGM v5 ekey 解析失败: {e}"))?;
            QmcCipher::from_key(&key)?.decrypt(&mut audio, 0);
            DecryptedAudio::new(audio, "mp3", "KGM v5 · ekey 原生解密")
        }
        other => Err(format!("不支持的 KGM 加密版本 {other}")),
    }
}

fn decrypt_kgg(data: &[u8], path: &Path) -> Result<DecryptedAudio, String> {
    if data.len() < 0x48 {
        return Err("KGG 文件头不完整".to_string());
    }
    if &data[..16] != KGM_HEADER && &data[..16] != VPR_HEADER {
        return Err("KGG magic 不匹配".to_string());
    }
    let audio_offset = u32::from_le_bytes(data[0x10..0x14].try_into().unwrap()) as usize;
    let version = u32::from_le_bytes(data[0x14..0x18].try_into().unwrap());
    if version != 5 {
        return Err(format!("不支持的 KGG 加密版本 {version}"));
    }
    let hash_len = u32::from_le_bytes(data[0x44..0x48].try_into().unwrap()) as usize;
    if hash_len == 0 || hash_len > 256 || 0x48 + hash_len > data.len() {
        return Err("KGG audio hash 长度无效".to_string());
    }
    if audio_offset >= data.len() || audio_offset < 0x48 + hash_len {
        return Err("KGG 音频偏移无效".to_string());
    }
    let audio_hash = String::from_utf8_lossy(&data[0x48..0x48 + hash_len]).to_string();
    let ekey = lookup_kgg_ekey(&audio_hash, path)?;
    let key = derive_ekey(&ekey).map_err(|e| format!("KGG ekey 解析失败: {e}"))?;
    let mut audio = data[audio_offset..].to_vec();
    QmcCipher::from_key(&key)?.decrypt(&mut audio, 0);
    DecryptedAudio::new(audio, "mp3", "KGG · KGMusicV3.db/kgg.key 原生解密")
}

fn lookup_kgg_ekey(audio_hash: &str, source: &Path) -> Result<String, String> {
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let mut key_files = Vec::new();
    if let Ok(p) = std::env::var("KUGO_KGG_KEY_FILE") {
        key_files.push(PathBuf::from(p));
    }
    for dir in [parent, &cwd, &exe_dir] {
        key_files.push(dir.join("kgg.key"));
        key_files.push(dir.join("tools").join("kgg.key"));
    }
    for file in key_files {
        if let Some(map) = read_kgg_key_file(&file)
            && let Some(v) = map.get(audio_hash)
        {
            return Ok(v.clone());
        }
    }

    let mut db_files = Vec::new();
    if let Ok(p) = std::env::var("KUGO_KGG_DB") {
        db_files.push(PathBuf::from(p));
    }
    if let Ok(p) = std::env::var("KGG_DB_PATH") {
        db_files.push(PathBuf::from(p));
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        db_files.push(Path::new(&appdata).join("KuGou8").join("KGMusicV3.db"));
        db_files.push(Path::new(&appdata).join("KuGou").join("KGMusicV3.db"));
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        db_files.push(Path::new(&local).join("KuGou8").join("KGMusicV3.db"));
        db_files.push(Path::new(&local).join("KuGou").join("KGMusicV3.db"));
    }
    for dir in [parent, &cwd, &exe_dir] {
        db_files.push(dir.join("KGMusicV3.db"));
        db_files.push(dir.join("tools").join("KGMusicV3.db"));
        db_files.push(dir.join("..").join("KGMusicV3.db"));
    }
    let mut last_error: Option<String> = None;
    for db in db_files {
        if !db.is_file() {
            continue;
        }
        match load_db_cached(&db) {
            Ok(map) => {
                if let Some(v) = map.get(audio_hash) {
                    return Ok(v.clone());
                } else {
                    last_error = Some(format!("密钥库 {} 中没有该 audio hash", db.display()));
                }
            }
            Err(err) => last_error = Some(format!("读取密钥库 {} 失败: {err}", db.display())),
        }
    }
    match last_error {
        Some(err) => Err(format!("KGG/KGM v5 缺少密钥: {err}")),
        None => Err("KGG/KGM v5 缺少密钥：未找到 kgg.key 或 KGMusicV3.db".to_string()),
    }
}

fn read_kgg_key_file(path: &Path) -> Option<HashMap<String, String>> {
    let data = fs::read_to_string(path).ok()?;
    let mut out = HashMap::new();
    for line in data.lines() {
        if let Some((k, v)) = line.split_once('$') {
            let k = k.trim();
            let v = v.trim();
            if !k.is_empty() && !v.is_empty() {
                out.insert(k.to_string(), v.to_string());
            }
        }
    }
    Some(out)
}

type DbCache = Mutex<HashMap<PathBuf, (u64, u64, Arc<HashMap<String, String>>)>>;
static DB_CACHE: OnceLock<DbCache> = OnceLock::new();

fn load_db_cached(path: &Path) -> Result<Arc<HashMap<String, String>>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let cache = DB_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = cache.lock().map_err(|_| "密钥库缓存已损坏".to_string())?;
        if let Some((s, m, map)) = guard.get(path)
            && *s == size
            && *m == mtime
        {
            return Ok(map.clone());
        }
    }
    let raw = fs::read(path).map_err(|e| format!("读取失败: {e}"))?;
    let decrypted = decrypt_kgg_database(raw)?;
    let map = Arc::new(extract_db_key_map(&decrypted)?);
    let mut guard = cache.lock().map_err(|_| "密钥库缓存已损坏".to_string())?;
    guard.insert(path.to_path_buf(), (size, mtime, map.clone()));
    Ok(map)
}

fn parse_hex16(raw: &str) -> Option<[u8; 16]> {
    let trimmed = raw.trim();
    if trimmed.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn next_page_iv(seed: u32) -> u32 {
    let left = seed.wrapping_mul(0x9EF4);
    let right = seed
        .wrapping_div(0xCE26)
        .wrapping_mul(0x7FFF_FF07);
    let value = left.wrapping_sub(right);
    if value & 0x8000_0000 == 0 {
        value
    } else {
        value.wrapping_add(0x7FFF_FF07)
    }
}

fn derive_page_key(seed: u32, master: [u8; 16]) -> [u8; 16] {
    let mut buf = [0u8; 24];
    buf[..16].copy_from_slice(&master);
    buf[16..20].copy_from_slice(&seed.to_le_bytes());
    buf[20..24].copy_from_slice(&0x546C_4173u32.to_le_bytes());
    Md5::digest(buf).into()
}

fn derive_page_iv(seed: u32) -> [u8; 16] {
    let mut iv = [0u8; 16];
    let mut s = seed.wrapping_add(1);
    for i in (0..16).step_by(4) {
        s = next_page_iv(s);
        iv[i..i + 4].copy_from_slice(&s.to_le_bytes());
    }
    Md5::digest(iv).into()
}

fn aes_cbc_decrypt_inplace(buf: &mut [u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<(), String> {
    if buf.len() % 16 != 0 {
        return Err("AES-CBC 密文未按块对齐".to_string());
    }
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    for chunk in buf.chunks_exact_mut(16) {
        let mut ciphertext = [0u8; 16];
        ciphertext.copy_from_slice(chunk);
        let block = GenericArray::from_mut_slice(chunk);
        cipher.decrypt_block(block);
        for i in 0..16 {
            chunk[i] ^= prev[i];
        }
        prev = ciphertext;
    }
    Ok(())
}

fn decrypt_db_page(page: &mut [u8], page_no: u32, master: [u8; 16]) -> Result<(), String> {
    let key = derive_page_key(page_no, master);
    let iv = derive_page_iv(page_no);
    aes_cbc_decrypt_inplace(page, &key, &iv)
}

fn decrypt_kgg_database(mut buffer: Vec<u8>) -> Result<Vec<u8>, String> {
    const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";
    const PAGE: usize = 0x400;
    if buffer.starts_with(SQLITE_HEADER) {
        return Ok(buffer);
    }
    if buffer.is_empty() || buffer.len() % PAGE != 0 {
        return Err(format!("数据库大小无效: {}", buffer.len()));
    }
    let last_page = buffer.len() / PAGE;
    let mut candidates: Vec<[u8; 16]> = Vec::new();
    if let Ok(raw) = std::env::var("KGG_DB_MASTER_KEY")
        && let Some(k) = parse_hex16(&raw)
    {
        candidates.push(k);
    }
    candidates.push([
        0x1D, 0x61, 0x31, 0x45, 0xB2, 0x47, 0xBF, 0x7F, 0x3D, 0x18, 0x96, 0x72, 0x14, 0x4F,
        0xE4, 0xBF,
    ]);
    let mut chosen: Option<[u8; 16]> = None;
    let mut last_err = String::new();
    for master in candidates {
        let mut trial = buffer[..PAGE].to_vec();
        match decrypt_page_one(&mut trial, master) {
            Ok(()) => {
                buffer[..PAGE].copy_from_slice(&trial);
                chosen = Some(master);
                break;
            }
            Err(err) => last_err = err,
        }
    }
    let master = chosen.ok_or_else(|| format!("数据库首页校验失败: {last_err}"))?;
    for page_no in 2..=last_page {
        let start = (page_no - 1) * PAGE;
        decrypt_db_page(&mut buffer[start..start + PAGE], page_no as u32, master)
            .map_err(|e| format!("解密第 {page_no} 页失败: {e}"))?;
    }
    Ok(buffer)
}

fn decrypt_page_one(page: &mut [u8], master: [u8; 16]) -> Result<(), String> {
    if page.len() < 0x400 {
        return Err("首页过短".to_string());
    }
    let o10 = u32::from_le_bytes(page[0x10..0x14].try_into().unwrap());
    let o14 = u32::from_le_bytes(page[0x14..0x18].try_into().unwrap());
    let v6 = ((o10 & 0xFF) << 8) | ((o10 & 0xFF00) << 16);
    let ok = o14 == 0x2020_4000
        && v6.wrapping_sub(0x200) <= 0xFE00
        && (v6.wrapping_sub(1) & v6) == 0;
    if !ok {
        return Err("首页头部无效".to_string());
    }
    let expected: [u8; 8] = page[0x10..0x18].try_into().unwrap();
    let hdr: [u8; 16] = page[..16].try_into().unwrap();
    page[0x10..0x18].copy_from_slice(&hdr[8..16]);
    decrypt_db_page(&mut page[0x10..], 1, master)?;
    if page[0x10..0x18] != expected {
        return Err("首页完整性校验失败".to_string());
    }
    page[..16].copy_from_slice(b"SQLite format 3\0");
    Ok(())
}

unsafe extern "C" {
    fn sqlite3_malloc(n: std::os::raw::c_int) -> *mut std::os::raw::c_void;
}

fn extract_db_key_map(decrypted: &[u8]) -> Result<HashMap<String, String>, String> {
    let len = decrypted.len();
    if len > i32::MAX as usize {
        return Err("数据库过大".to_string());
    }
    let raw = unsafe { sqlite3_malloc(len as i32) } as *mut u8;
    if raw.is_null() {
        return Err("SQLite 内存分配失败".to_string());
    }
    unsafe {
        std::ptr::copy_nonoverlapping(decrypted.as_ptr(), raw, len);
    }
    let data = unsafe { OwnedData::from_raw_nonnull(NonNull::new_unchecked(raw), len) };
    let mut conn = Connection::open_in_memory().map_err(|e| format!("打开内存数据库失败: {e}"))?;
    conn.deserialize(DatabaseName::Main, data, true)
        .map_err(|e| format!("加载解密数据库失败: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT EncryptionKeyId, EncryptionKey FROM ShareFileItems \
             WHERE EncryptionKeyId IS NOT NULL AND EncryptionKeyId != '' \
               AND EncryptionKey IS NOT NULL AND EncryptionKey != ''",
        )
        .map_err(|e| format!("查询 ShareFileItems 失败: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("查询 ShareFileItems 失败: {e}"))?;
    let mut out = HashMap::new();
    for (id, key) in rows.flatten() {
        out.insert(id, key);
    }
    Ok(out)
}

// ===========================================================================
// NetEase NCM
// ===========================================================================

const NCM_MAGIC: &[u8; 8] = b"CTENFDAM";
const NCM_KEY_CORE: [u8; 16] = [
    0x68, 0x7a, 0x48, 0x52, 0x41, 0x6d, 0x73, 0x6f, 0x35, 0x6b, 0x49, 0x6e, 0x62, 0x61,
    0x78, 0x57,
];
const NCM_KEY_META: [u8; 16] = [
    0x23, 0x31, 0x34, 0x6c, 0x6a, 0x6b, 0x5f, 0x21, 0x5c, 0x5d, 0x26, 0x30, 0x55, 0x3c,
    0x27, 0x28,
];

fn aes_ecb_decrypt(data: &[u8], key: &[u8; 16]) -> Result<Vec<u8>, String> {
    if data.len() % 16 != 0 {
        return Err("AES-ECB 密文未按块对齐".to_string());
    }
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut out = data.to_vec();
    for chunk in out.chunks_exact_mut(16) {
        cipher.decrypt_block(GenericArray::from_mut_slice(chunk));
    }
    Ok(out)
}

fn pkcs7_unpad(data: &[u8]) -> Result<Vec<u8>, String> {
    let Some(&pad) = data.last() else {
        return Err("空数据".to_string());
    };
    let pad = pad as usize;
    if pad == 0 || pad > 16 || pad > data.len() || data[data.len() - pad..].iter().any(|&b| b as usize != pad) {
        return Err("PKCS#7 填充无效".to_string());
    }
    Ok(data[..data.len() - pad].to_vec())
}

#[derive(Deserialize)]
struct NcmMusicMeta {
    #[serde(default)]
    format: String,
    #[serde(default, rename = "musicName")]
    music_name: String,
    #[serde(default)]
    artist: serde_json::Value,
    #[serde(default)]
    album: String,
    #[serde(default, rename = "albumPic")]
    album_pic: String,
}

fn ncm_artists(value: &serde_json::Value) -> Vec<String> {
    match value {
        serde_json::Value::String(s) if !s.is_empty() => vec![s.clone()],
        serde_json::Value::Array(outer) => {
            let mut out = Vec::new();
            for item in outer {
                match item {
                    serde_json::Value::Array(inner) => {
                        for name in inner {
                            if let Some(s) = name.as_str() {
                                out.push(s.to_string());
                            }
                        }
                    }
                    serde_json::Value::String(s) => out.push(s.clone()),
                    _ => {}
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

fn decrypt_ncm(data: &[u8]) -> Result<DecryptedAudio, String> {
    if data.len() < 10 || &data[..8] != NCM_MAGIC {
        return Err("NCM magic 不匹配".to_string());
    }
    let mut pos = 10usize;
    let read_u32 = |pos: &mut usize| -> Result<usize, String> {
        if *pos + 4 > data.len() {
            return Err("NCM 文件截断".to_string());
        }
        let v = u32::from_le_bytes(data[*pos..*pos + 4].try_into().unwrap()) as usize;
        *pos += 4;
        Ok(v)
    };
    let key_len = read_u32(&mut pos)?;
    if key_len == 0 || key_len > 64 * 1024 * 1024 || pos + key_len > data.len() {
        return Err("NCM 密钥长度无效".to_string());
    }
    let mut key_raw = data[pos..pos + key_len].to_vec();
    pos += key_len;
    for b in &mut key_raw {
        *b ^= 0x64;
    }
    let key_plain = pkcs7_unpad(&aes_ecb_decrypt(&key_raw, &NCM_KEY_CORE)?)?;
    if key_plain.len() <= 17 {
        return Err("NCM 密钥数据无效".to_string());
    }
    let key = key_plain[17..].to_vec();
    if key.is_empty() {
        return Err("NCM 音频密钥为空".to_string());
    }

    let meta_len = read_u32(&mut pos)?;
    let mut ncm_meta: Option<NcmMeta> = None;
    let mut meta_format = String::new();
    if meta_len > 0 {
        if meta_len > 8 * 1024 * 1024 || pos + meta_len > data.len() {
            return Err("NCM 元数据长度无效".to_string());
        }
        let wrapped = &data[pos..pos + meta_len];
        pos += meta_len;
        if wrapped.len() <= 22 {
            return Err("NCM 元数据过短".to_string());
        }
        let mut encoded = wrapped[22..].to_vec();
        for b in &mut encoded {
            *b ^= 0x63;
        }
        let b64 = base64::engine::general_purpose::STANDARD
            .decode(&encoded)
            .map_err(|e| format!("NCM 元数据 base64 失败: {e}"))?;
        let decrypted_meta = pkcs7_unpad(&aes_ecb_decrypt(&b64, &NCM_KEY_META)?)?;
        let colon = decrypted_meta
            .iter()
            .position(|&b| b == b':')
            .ok_or("NCM 元数据缺少类型分隔符")?;
        let meta_type = String::from_utf8_lossy(&decrypted_meta[..colon]).to_string();
        let payload = &decrypted_meta[colon + 1..];
        if meta_type == "music" {
            if let Ok(parsed) = serde_json::from_slice::<NcmMusicMeta>(payload) {
                meta_format = parsed.format.to_ascii_lowercase();
                ncm_meta = Some(NcmMeta {
                    title: parsed.music_name,
                    artists: ncm_artists(&parsed.artist),
                    album: parsed.album,
                    format: meta_format.clone(),
                    cover_url: parsed.album_pic,
                });
            }
        } else if meta_type == "dj" {
            if let Ok(value) = serde_json::from_slice::<serde_json::Value>(payload) {
                let main = value.get("mainMusic").cloned().unwrap_or_default();
                let music: NcmMusicMeta =
                    serde_json::from_value(main).unwrap_or(NcmMusicMeta {
                        format: String::new(),
                        music_name: String::new(),
                        artist: serde_json::Value::Null,
                        album: String::new(),
                        album_pic: String::new(),
                    });
                let program_name = value
                    .get("programName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let dj_name = value
                    .get("djName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let brand = value
                    .get("brand")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                meta_format = music.format.to_ascii_lowercase();
                ncm_meta = Some(NcmMeta {
                    title: if program_name.is_empty() {
                        music.music_name.clone()
                    } else {
                        program_name
                    },
                    artists: if dj_name.is_empty() {
                        ncm_artists(&music.artist)
                    } else {
                        vec![dj_name]
                    },
                    album: if brand.is_empty() { music.album.clone() } else { brand },
                    format: meta_format.clone(),
                    cover_url: if music.album_pic.starts_with("http") {
                        music.album_pic.clone()
                    } else {
                        value
                            .get("djAvatarUrl")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string()
                    },
                });
            }
        }
    }

    // After metadata there are 5 bytes (CRC32 + framing gap) before the cover frame.
    if pos + 5 > data.len() {
        return Err("NCM 封面头不完整".to_string());
    }
    pos += 5;
    let frame_start = pos;
    let frame_len = read_u32(&mut pos)?;
    let cover_len = read_u32(&mut pos)?;
    if cover_len > 64 * 1024 * 1024 || pos + cover_len > data.len() {
        return Err("NCM 封面数据长度无效".to_string());
    }
    pos += cover_len;
    let audio_start = frame_start.checked_add(frame_len).and_then(|v| v.checked_add(4));
    let audio_start = match audio_start {
        Some(v) if v >= pos && v <= data.len() => v,
        Some(_) => pos,
        None => return Err("NCM 音频偏移溢出".to_string()),
    };
    if audio_start >= data.len() {
        return Err("NCM 中没有音频数据".to_string());
    }
    let mut audio = data[audio_start..].to_vec();
    let boxed = build_ncm_box(&key);
    for (i, b) in audio.iter_mut().enumerate() {
        *b ^= boxed[i & 0xFF];
    }
    let fallback = if meta_format.is_empty() { "mp3" } else { meta_format.as_str() };
    let mut out = DecryptedAudio::new(audio, fallback, "NCM · 原生解密")?;
    out.ncm_meta = ncm_meta;
    Ok(out)
}

fn build_ncm_box(key: &[u8]) -> [u8; 256] {
    let mut boxed = [0u8; 256];
    for (i, b) in boxed.iter_mut().enumerate() {
        *b = i as u8;
    }
    let mut j: u8 = 0;
    for i in 0..256 {
        j = boxed[i].wrapping_add(j).wrapping_add(key[i % key.len()]);
        boxed.swap(i, j as usize);
    }
    let mut out = [0u8; 256];
    for (i, b) in out.iter_mut().enumerate() {
        let ii = (i as u8).wrapping_add(1);
        let si = boxed[ii as usize];
        let sj = boxed[ii.wrapping_add(si) as usize];
        *b = boxed[si.wrapping_add(sj) as usize];
    }
    out
}

// ===========================================================================
// Kuwo KWM
// ===========================================================================

const KWM_KEY_PREDEFINED: &[u8; 32] = b"MoOtOiTvINGwd2E6n0E1i7L5t2IoOoNk";

fn decrypt_kwm(data: &[u8]) -> Result<DecryptedAudio, String> {
    const KWM_MAGIC1: &[u8; 16] = b"yeelion-kuwo-tme";
    const KWM_MAGIC2: &[u8; 16] = b"yeelion-kuwo\0\0\0\0";
    if data.len() < 0x400 {
        return Err("KWM 文件头不完整".to_string());
    }
    if &data[..16] != KWM_MAGIC1 && &data[..16] != KWM_MAGIC2 {
        return Err("KWM magic 不匹配".to_string());
    }
    let key_int = u64::from_le_bytes(data[0x18..0x20].try_into().unwrap());
    let key_raw = key_int.to_string();
    let key_bytes = key_raw.as_bytes();
    let mut trimmed = vec![0u8; 32];
    for i in 0..32 {
        trimmed[i] = if key_bytes.is_empty() { 0 } else { key_bytes[i % key_bytes.len()] };
    }
    let mut mask = [0u8; 32];
    for i in 0..32 {
        mask[i] = KWM_KEY_PREDEFINED[i] ^ trimmed[i];
    }
    let mut audio = data[0x400..].to_vec();
    for (i, b) in audio.iter_mut().enumerate() {
        *b ^= mask[i & 0x1F];
    }
    DecryptedAudio::new(audio, "mp3", "KWM · 原生解密")
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockEncrypt;

    fn fixture_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("qmc")
    }

    fn read_fixture(name: &str) -> Vec<u8> {
        fs::read(fixture_dir().join(name)).unwrap_or_else(|e| panic!("missing fixture {name}: {e}"))
    }

    #[test]
    fn static_qmc_fixture_matches_upstream() {
        let raw = read_fixture("qmc0_static_raw.bin");
        let target = read_fixture("qmc0_static_target.bin");
        let mut buf = raw;
        QmcCipher::from_key(&[]).unwrap().decrypt(&mut buf, 0);
        assert_eq!(buf, target);
    }

    #[test]
    fn map_qmc_fixture_matches_upstream_for_all_fixtures() {
        for prefix in ["mflac_map", "mgg_map"] {
            let raw = read_fixture(&format!("{prefix}_raw.bin"));
            let key_raw = read_fixture(&format!("{prefix}_key_raw.bin"));
            let target = read_fixture(&format!("{prefix}_target.bin"));
            let key_text = String::from_utf8(key_raw).unwrap();
            let key = derive_ekey(key_text.trim()).unwrap();
            let mut buf = raw;
            QmcCipher::from_key(&key).unwrap().decrypt(&mut buf, 0);
            assert_eq!(buf, target, "{prefix}");
        }
    }

    #[test]
    fn rc4_qmc_fixture_matches_upstream_and_key_is_valid() {
        for prefix in ["mflac_rc4", "mflac0_rc4"] {
            let raw = read_fixture(&format!("{prefix}_raw.bin"));
            let key_raw = read_fixture(&format!("{prefix}_key_raw.bin"));
            let target = read_fixture(&format!("{prefix}_target.bin"));
            let key_text = String::from_utf8(key_raw).unwrap();
            let key = derive_ekey(key_text.trim()).unwrap();
            let mut buf = raw;
            QmcCipher::from_key(&key).unwrap().decrypt(&mut buf, 0);
            assert_eq!(buf, target, "{prefix}");
        }
    }

    #[test]
    fn tea_simple_key_and_derived_key_vectors() {
        assert_eq!(simple_make_key(106, 8), vec![0x69, 0x56, 0x46, 0x38, 0x2b, 0x20, 0x15, 0x0b]);
        for prefix in ["mflac_map", "mgg_map", "mflac_rc4", "mflac0_rc4"] {
            let raw = read_fixture(&format!("{prefix}_key_raw.bin"));
            let expected = read_fixture(&format!("{prefix}_key.bin"));
            let key = derive_ekey(String::from_utf8(raw).unwrap().trim()).unwrap();
            assert_eq!(key, expected, "{prefix}");
        }
    }

    #[test]
    fn full_qmc_footer_files_decrypt_to_upstream_targets() {
        let temp = std::env::temp_dir();
        for (prefix, ext) in [
            ("qmc0_static", "qmc0"),
            ("mflac_map", "mflac"),
            ("mgg_map", "mgg"),
            ("mflac_rc4", "mflac"),
            ("mflac0_rc4", "mflac0"),
        ] {
            let mut file = read_fixture(&format!("{prefix}_raw.bin"));
            file.extend_from_slice(&read_fixture(&format!("{prefix}_suffix.bin")));
            let path = temp.join(format!("kugo-test-{}-{prefix}.{ext}", std::process::id()));
            fs::write(&path, &file).unwrap();
            let result = decrypt_file(&path).unwrap_or_else(|e| panic!("{prefix}: {e}"));
            let _ = fs::remove_file(&path);
            assert_eq!(result.bytes, read_fixture(&format!("{prefix}_target.bin")), "{prefix}");
        }
    }

    fn pkcs7_pad(data: &[u8]) -> Vec<u8> {
        let pad = 16 - (data.len() % 16);
        let mut out = data.to_vec();
        out.extend(std::iter::repeat_n(pad as u8, pad));
        out
    }

    fn aes_ecb_encrypt(data: &[u8], key: &[u8; 16]) -> Vec<u8> {
        let cipher = Aes128::new(GenericArray::from_slice(key));
        let mut out = data.to_vec();
        for chunk in out.chunks_exact_mut(16) {
            cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
        }
        out
    }

    #[test]
    fn synthetic_ncm_decrypts_audio_and_key_sections() {
        let key = b"0123456789abcdef0123456789abcdef";
        let mut key_payload = b"neteasecloudmusic".to_vec();
        key_payload.extend_from_slice(key);
        let mut encrypted_key = aes_ecb_encrypt(&pkcs7_pad(&key_payload), &NCM_KEY_CORE);
        for b in &mut encrypted_key {
            *b ^= 0x64;
        }
        let plain_audio = b"fLaCsynthetic-flac-audio-payload-for-decrypt-test".repeat(8);
        let boxed = build_ncm_box(key);
        let encrypted_audio: Vec<u8> = plain_audio
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ boxed[i & 0xFF])
            .collect();
        let mut file = Vec::new();
        file.extend_from_slice(NCM_MAGIC);
        file.extend_from_slice(&[0, 0]);
        file.extend_from_slice(&(encrypted_key.len() as u32).to_le_bytes());
        file.extend_from_slice(&encrypted_key);
        file.extend_from_slice(&0u32.to_le_bytes()); // no metadata
        file.extend_from_slice(&[0u8; 5]); // CRC32 + framing gap
        file.extend_from_slice(&4u32.to_le_bytes()); // cover frame length
        file.extend_from_slice(&0u32.to_le_bytes()); // no cover
        file.extend_from_slice(&encrypted_audio);
        let result = decrypt_ncm(&file).expect("NCM decrypt");
        assert_eq!(result.bytes, plain_audio);
        assert_eq!(result.ext, "flac");
    }

    #[test]
    fn synthetic_kgm_v3_decrypts_to_plain_audio() {
        let plain: Vec<u8> = b"fLaC-synthetic-kgm-v3-payload".repeat(40);
        let mut header = vec![0u8; 0x3C];
        header[..16].copy_from_slice(&KGM_HEADER);
        header[0x10..0x14].copy_from_slice(&0x3Cu32.to_le_bytes());
        header[0x14..0x18].copy_from_slice(&3u32.to_le_bytes());
        header[0x18..0x1C].copy_from_slice(&1u32.to_le_bytes());
        header[0x2C..0x3C].copy_from_slice(b"0123456789abcdef");
        let slot_box = kugou_md5(&[0x6C, 0x2C, 0x2F, 0x27]);
        let mut file_box = kugou_md5(b"0123456789abcdef").to_vec();
        file_box.push(0x6B);
        let mut encrypted = Vec::with_capacity(plain.len());
        for (i, p) in plain.iter().enumerate() {
            let pos = i as u32;
            let mut b = *p ^ (pos as u8) ^ ((pos >> 8) as u8) ^ ((pos >> 16) as u8) ^ ((pos >> 24) as u8);
            b ^= slot_box[i % 16];
            b ^= b << 4;
            b ^= file_box[i % 17];
            encrypted.push(b);
        }
        let mut file = header;
        file.extend_from_slice(&encrypted);
        let result = decrypt_kgm(&file, Path::new("synthetic.kgm")).expect("KGM decrypt");
        assert_eq!(result.bytes, plain);
        assert_eq!(result.ext, "flac");
    }

    #[test]
    fn synthetic_kwm_decrypts_to_plain_audio() {
        let mut header = vec![0u8; 0x400];
        header[..16].copy_from_slice(b"yeelion-kuwo-tme");
        let key_int = 0x0123_4567_89AB_CDEFu64;
        header[0x18..0x20].copy_from_slice(&key_int.to_le_bytes());
        header[0x30..0x38].copy_from_slice(b"320mp3\0\0");
        let key_str = key_int.to_string();
        let kb = key_str.as_bytes();
        let mut mask = [0u8; 32];
        for i in 0..32 {
            mask[i] = KWM_KEY_PREDEFINED[i] ^ kb[i % kb.len()];
        }
        let plain = b"ID3-synthetic-kwm-payload".repeat(30);
        let encrypted: Vec<u8> = plain.iter().enumerate().map(|(i, b)| b ^ mask[i & 31]).collect();
        let mut file = header;
        file.extend_from_slice(&encrypted);
        let result = decrypt_kwm(&file).expect("KWM decrypt");
        assert_eq!(result.bytes, plain);
        assert_eq!(result.ext, "mp3");
    }

    #[test]
    fn kgg_database_key_query_extracts_rows_from_memory_sqlite() {
        let db_path = std::env::temp_dir().join(format!("kugo-test-db-{}.sqlite", std::process::id()));
        let _ = fs::remove_file(&db_path);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE ShareFileItems (EncryptionKeyId TEXT, EncryptionKey TEXT);
                 INSERT INTO ShareFileItems VALUES ('hash-1', 'ekey-1');
                 INSERT INTO ShareFileItems VALUES ('', 'ignored');",
            )
            .unwrap();
        }
        let bytes = fs::read(&db_path).unwrap();
        let _ = fs::remove_file(&db_path);
        let map = extract_db_key_map(&bytes).expect("key map");
        assert_eq!(map.get("hash-1").map(String::as_str), Some("ekey-1"));
        assert_eq!(map.len(), 1);
    }
}
