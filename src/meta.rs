//! Metadata engine: filename parsing, QQ Music search/detail, cover download and
//! lossless tag writing. No UI code lives here.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use serde_json::{Value, json};

pub const DETAIL_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
pub const SMARTBOX_URL: &str = "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg";
pub const SEARCH_URLS: [&str; 2] = [
    "https://c.y.qq.com/soso/fcgi-bin/search_for_qq_cp",
    "https://c.y.qq.com/soso/fcgi-bin/client_search_cp",
];
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36";
const REFERER: &str = "https://y.qq.com/";

#[allow(dead_code)]
pub const AUDIO_EXTS: [&str; 5] = ["mp3", "flac", "ogg", "m4a", "wav"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackMeta {
    pub song_mid: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_mid: String,
    pub singer_mid: String,
    pub track: u32,
    pub disc: u32,
    pub year: String,
    pub genre: String,
}

impl TrackMeta {
    pub fn artist_text(&self) -> String {
        self.artists.join(" / ")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemState {
    Pending,
    Searching,
    Writing,
    Done,
    Skipped,
    Failed,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct BatchOptions {
    pub write_cover: bool,
    pub dry_run: bool,
}

pub enum BatchEvent {
    Item {
        index: usize,
        state: ItemState,
        message: String,
        meta: Option<TrackMeta>,
    },
    Finished {
        stopped: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchItem {
    pub mid: String,
    pub title: String,
    pub artists: Vec<String>,
}

pub enum ResolveResult {
    Found { meta: TrackMeta, note: String },
    NoMatch(String),
}

#[allow(dead_code)]
pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

pub fn strip_quality_suffix(stem: &str) -> String {
    let trimmed = stem.trim();
    let lower = trimmed.to_lowercase();
    for suffix in ["_320k", "_flac", "_ogg", "_aac", "_sq", "_hq", "_l", "_m", "_h"] {
        if lower.ends_with(suffix) && trimmed.len() > suffix.len() {
            return trimmed[..trimmed.len() - suffix.len()].trim().to_string();
        }
    }
    trimmed.to_string()
}

/// Generate (artist, title) guesses: supports `artist - title` and `title-artist`.
pub fn stem_candidates(stem: &str) -> Vec<(String, String)> {
    let name = strip_quality_suffix(stem);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut add = |artist: &str, title: &str| {
        let key = (artist.trim().to_string(), title.trim().to_string());
        if (!key.0.is_empty() || !key.1.is_empty()) && seen.insert(key.clone()) {
            out.push(key);
        }
    };
    for sep in [" - ", " – ", " — ", "-", "－", "—", "–"] {
        if let Some((left, right)) = name.split_once(sep) {
            add(left, right);
            add(right, left);
        }
    }
    add("", &name);
    out
}

fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub fn similar(a: &str, b: &str) -> f64 {
    let na = normalize(a);
    let nb = normalize(b);
    let ca: Vec<char> = na.chars().collect();
    let cb: Vec<char> = nb.chars().collect();
    let max = ca.len().max(cb.len());
    if max == 0 {
        return 0.0;
    }
    1.0 - (levenshtein(&ca, &cb) as f64 / max as f64)
}

/// Strip a trailing parenthetical translation note, e.g.
/// `蜘蛛糸モノポリー (蜘蛛丝Monopoly)` or `SAKURA (樱花)`. These annotations are
/// not part of the QQ Music title. Version notes such as `(Live)` and
/// parentheticals after an all-CJK title are left untouched.
fn strip_translation_suffix(text: &str) -> Option<String> {
    let trimmed = text.trim_end();
    let open = trimmed.rfind(|c| c == '(' || c == '（')?;
    let close = trimmed[open..].find(|c| c == ')' || c == '）')? + open;
    if close + 1 != trimmed.len() || close <= open + 1 {
        return None;
    }
    let inner = &trimmed[open + 1..close];
    let rest = trimmed[..open].trim();
    if rest.is_empty() {
        return None;
    }
    let inner_has_cjk = inner.chars().any(|c| !c.is_ascii() && c.is_alphanumeric());
    let inner_has_latin = inner.chars().any(|c| c.is_ascii_alphabetic());
    let base_has_latin = rest.chars().any(|c| c.is_ascii_alphabetic());
    if inner_has_cjk && (inner_has_latin || base_has_latin) {
        return Some(rest.to_string());
    }
    None
}

fn title_similar(item_title: &str, wanted: &str) -> f64 {
    let base = similar(item_title, wanted);
    if base >= 0.80 {
        return base;
    }
    match strip_translation_suffix(wanted) {
        Some(stripped) => base.max(similar(item_title, &stripped)),
        None => base,
    }
}

fn clean_artist_for_query(artist: &str) -> String {
    let joined = artist.replace(" _ ", " ");
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_smartbox(v: &Value) -> Vec<SearchItem> {
    let Some(items) = v
        .get("data")
        .and_then(|d| d.get("song"))
        .and_then(|s| s.get("itemlist"))
        .and_then(|l| l.as_array())
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let mid = item.get("mid").and_then(|m| m.as_str())?.trim().to_string();
            if mid.is_empty() {
                return None;
            }
            let title = item.get("name").and_then(|n| n.as_str()).unwrap_or("").trim().to_string();
            let singer = item.get("singer").and_then(|s| s.as_str()).unwrap_or("");
            let artists = singer
                .split(['/', '、'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            Some(SearchItem { mid, title, artists })
        })
        .collect()
}

pub fn parse_search_list(v: &Value) -> Vec<SearchItem> {
    let Some(items) = v
        .get("data")
        .and_then(|d| d.get("song"))
        .and_then(|s| s.get("list"))
        .and_then(|l| l.as_array())
    else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let mid = item.get("songmid").and_then(|m| m.as_str())?.trim().to_string();
            if mid.is_empty() {
                return None;
            }
            let title = item.get("songname").and_then(|n| n.as_str()).unwrap_or("").trim().to_string();
            let artists = item
                .get("singer")
                .and_then(|s| s.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            Some(SearchItem { mid, title, artists })
        })
        .collect()
}

pub fn parse_detail(v: &Value, fallback_mid: &str) -> Option<TrackMeta> {
    let req = v.get("req")?;
    if req.get("code").and_then(|c| c.as_i64()).unwrap_or(-1) != 0 {
        return None;
    }
    let data = req.get("data")?;
    let ti = data.get("track_info")?;
    let title = ti.get("name").and_then(|n| n.as_str()).unwrap_or("").trim().to_string();
    let mid = ti
        .get("mid")
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or(fallback_mid)
        .to_string();
    if title.is_empty() || mid.is_empty() {
        return None;
    }
    let singers = ti.get("singer").and_then(|s| s.as_array());
    let artists: Vec<String> = singers
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.get("name").and_then(|n| n.as_str()))
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let singer_mid = singers
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("mid"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let album_obj = ti.get("album");
    let album = album_obj
        .and_then(|a| a.get("name"))
        .and_then(|n| n.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let album_mid = album_obj
        .and_then(|a| a.get("mid"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let track = ti.get("index_album").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as u32;
    let disc = ti.get("index_cd").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as u32;
    let genre = data
        .pointer("/info/genre/content/0/value")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut public = album_obj
        .and_then(|a| a.get("time_public"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if public.is_empty() {
        public = data
            .pointer("/info/pub_time/content/0/value")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
    }
    let year4: String = public.chars().take(4).collect();
    let year = if year4.len() == 4 && year4.chars().all(|c| c.is_ascii_digit()) {
        year4
    } else {
        String::new()
    };
    Some(TrackMeta {
        song_mid: mid,
        title,
        artists,
        album,
        album_mid,
        singer_mid,
        track,
        disc,
        year,
        genre,
    })
}

pub fn pick_search_result(items: &[SearchItem], artist: &str, title: &str) -> Option<SearchItem> {
    let artist = artist.trim();
    let title = title.trim();
    let mut best: Option<SearchItem> = None;
    let mut best_score = 0.0;
    for item in items {
        if item.mid.is_empty() {
            continue;
        }
        let title_score = title_similar(&item.title, title);
        if title_score < 0.80 {
            continue;
        }
        let artist_score = if artist.is_empty() {
            0.0
        } else {
            let score = item
                .artists
                .iter()
                .map(|a| similar(a, artist))
                .fold(0.0f64, f64::max);
            if score < 0.55 {
                continue;
            }
            score
        };
        let score = if artist.is_empty() {
            title_score
        } else {
            title_score * 0.75 + artist_score * 0.25
        };
        if score > best_score && score >= 0.78 {
            best_score = score;
            best = Some(item.clone());
        }
    }
    best
}

fn normalize_proxy(raw: &str) -> String {
    let s = raw.trim();
    if s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    }
}

#[cfg(windows)]
fn detect_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                return Some(normalize_proxy(&v));
            }
        }
    }
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    let server = server.trim();
    if server.is_empty() {
        return None;
    }
    let mut chosen: Option<String> = None;
    for part in server.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            if k.trim().eq_ignore_ascii_case("https") || k.trim().eq_ignore_ascii_case("http") {
                chosen = Some(v.trim().to_string());
                if k.trim().eq_ignore_ascii_case("https") {
                    break;
                }
            }
        } else if chosen.is_none() {
            chosen = Some(part.trim().to_string());
        }
    }
    chosen.filter(|s| !s.is_empty()).map(|s| normalize_proxy(&s))
}

#[cfg(not(windows))]
fn detect_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(v) = std::env::var(key) {
            if !v.trim().is_empty() {
                return Some(normalize_proxy(&v));
            }
        }
    }
    None
}

pub struct HttpClient {
    proxied: Option<reqwest::blocking::Client>,
    direct: reqwest::blocking::Client,
}

impl HttpClient {
    pub fn new() -> Self {
        let direct = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(12))
            .no_proxy()
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        let proxied = detect_proxy().and_then(|proxy| {
            let p = reqwest::Proxy::all(&proxy).ok()?;
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(12))
                .proxy(p)
                .no_proxy()
                .build()
                .ok()
        });
        Self { proxied, direct }
    }

    pub(crate) fn send(&self, method: &str, url: &str, payload: Option<&Value>) -> Result<reqwest::blocking::Response, String> {
        let mut clients: Vec<&reqwest::blocking::Client> = Vec::new();
        if let Some(p) = &self.proxied {
            clients.push(p);
        }
        clients.push(&self.direct);
        let mut last_err = String::from("未知网络错误");
        for client in clients {
            let mut req = if method == "POST" {
                client.post(url).header("Content-Type", "application/json")
            } else {
                client.get(url)
            };
            req = req.header("User-Agent", UA).header("Referer", REFERER);
            if let Some(p) = payload {
                req = req.json(p);
            }
            match req.send() {
                Ok(resp) if resp.status().is_success() => return Ok(resp),
                Ok(resp) => last_err = format!("HTTP {}", resp.status().as_u16()),
                Err(e) => {
                    last_err = if e.is_timeout() {
                        "请求超时".to_string()
                    } else {
                        format!("网络错误: {e}")
                    }
                }
            }
        }
        Err(last_err)
    }

    fn get_json(&self, url: &str) -> Result<Value, String> {
        let resp = self.send("GET", url, None)?;
        resp.json::<Value>().map_err(|e| format!("响应解析失败: {e}"))
    }

    pub(crate) fn post_json(&self, url: &str, payload: &Value) -> Result<Value, String> {
        let resp = self.send("POST", url, Some(payload))?;
        resp.json::<Value>().map_err(|e| format!("响应解析失败: {e}"))
    }

    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let resp = self.send("GET", url, None)?;
        let bytes = resp.bytes().map_err(|e| format!("读取封面失败: {e}"))?;
        Ok(bytes.to_vec())
    }
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

pub fn search_songs(client: &HttpClient, query: &str, limit: usize) -> Result<Vec<SearchItem>, String> {
    let q = urlencoding::encode(query);
    let mut errors: Vec<String> = Vec::new();
    let mut empty_seen = false;

    match client.get_json(&format!("{SMARTBOX_URL}?key={q}&format=json")) {
        Ok(v) => {
            let items = parse_smartbox(&v);
            if !items.is_empty() {
                return Ok(items);
            }
            empty_seen = true;
        }
        Err(e) => errors.push(format!("smartbox: {e}")),
    }
    for base in SEARCH_URLS {
        let url = format!("{base}?w={q}&format=json&n={limit}&p=1");
        match client.get_json(&url) {
            Ok(v) => {
                let items = parse_search_list(&v);
                if !items.is_empty() {
                    return Ok(items);
                }
                empty_seen = true;
            }
            Err(e) => errors.push(format!("{base}: {e}")),
        }
    }
    if !errors.is_empty() && !empty_seen {
        Err(format!("QQ 音乐搜索接口均不可用: {}", errors.join(" | ")))
    } else {
        Ok(Vec::new())
    }
}

pub fn fetch_detail(client: &HttpClient, song_mid: &str) -> Result<Option<TrackMeta>, String> {
    let payload = json!({
        "comm": {"ct": "24", "cv": "0"},
        "req": {
            "module": "music.pf_song_detail_svr",
            "method": "get_song_detail_yqq",
            "param": {"song_mid": song_mid}
        }
    });
    let v = client.post_json(DETAIL_URL, &payload)?;
    Ok(parse_detail(&v, song_mid))
}

pub fn cover_urls(meta: &TrackMeta) -> Vec<String> {
    let mut urls = Vec::new();
    if !meta.album_mid.is_empty() {
        urls.push(format!(
            "https://y.gtimg.cn/music/photo_new/T002R500x500M000{}.jpg",
            meta.album_mid
        ));
    }
    if !meta.singer_mid.is_empty() {
        urls.push(format!(
            "https://y.gtimg.cn/music/photo_new/T001R500x500M000{}.jpg",
            meta.singer_mid
        ));
    }
    urls
}

pub fn fetch_cover(client: &HttpClient, meta: &TrackMeta) -> Option<Vec<u8>> {
    for url in cover_urls(meta) {
        if let Ok(data) = client.get_bytes(&url) {
            let jpeg = data.len() >= 3 && data[0] == 0xFF && data[1] == 0xD8 && data[2] == 0xFF;
            let png = data.len() >= 8 && &data[..8] == b"\x89PNG\r\n\x1a\n";
            if data.len() >= 1024 && (jpeg || png) {
                return Some(data);
            }
        }
    }
    None
}

pub fn resolve_meta(client: &HttpClient, path: &Path) -> Result<ResolveResult, String> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    let mut last_query = String::new();
    for (artist, title) in stem_candidates(&stem) {
        let clean_artist = clean_artist_for_query(&artist);
        let clean_title = strip_translation_suffix(&title).unwrap_or_else(|| title.clone());
        let mut queries: Vec<String> = Vec::new();
        let mut seen_queries: HashSet<String> = HashSet::new();
        let mut push_query = |q: String| {
            if !q.trim().is_empty() && seen_queries.insert(q.clone()) {
                queries.push(q);
            }
        };
        if artist.trim().is_empty() {
            push_query(title.clone());
            push_query(clean_title.clone());
        } else {
            push_query(format!("{} {}", artist.trim(), title.trim()));
            push_query(format!("{} {}", clean_artist, title.trim()));
            push_query(format!("{} {}", artist.trim(), clean_title));
            push_query(format!("{} {}", clean_artist, clean_title));
        }
        for query in queries {
            last_query = query.clone();
            let items = search_songs(client, &query, 8)?;
            let Some(hit) = pick_search_result(&items, &artist, &title) else {
                continue;
            };
            match fetch_detail(client, &hit.mid)? {
                Some(meta) => {
                    return Ok(ResolveResult::Found {
                        meta,
                        note: format!("songmid={}", hit.mid),
                    });
                }
                None => continue,
            }
        }
    }
    Ok(ResolveResult::NoMatch(format!("无可靠匹配结果: {last_query:?}")))
}

pub fn write_tags(path: &Path, meta: &TrackMeta, cover: Option<&[u8]>) -> Result<(), String> {
    let mut tagged = Probe::open(path)
        .map_err(|e| format!("打开文件失败: {e}"))?
        .guess_file_type()
        .map_err(|e| format!("无法识别音频格式: {e}"))?
        .read()
        .map_err(|e| format!("读取音频标签失败: {e}"))?;

    if tagged.primary_tag().is_none() {
        let tag_type = tagged.primary_tag_type();
        tagged.insert_tag(Tag::new(tag_type));
    }
    let tag = tagged.primary_tag_mut().ok_or_else(|| "无法创建标签".to_string())?;
    tag.set_title(meta.title.clone());
    tag.set_artist(meta.artist_text());
    tag.set_album(meta.album.clone());
    tag.set_genre(meta.genre.clone());
    if meta.track > 0 {
        tag.set_track(meta.track);
    } else {
        tag.remove_track();
    }
    if meta.disc > 0 {
        tag.set_disk(meta.disc);
    } else {
        tag.remove_disk();
    }
    if let Ok(year) = meta.year.parse::<u32>() {
        tag.set_year(year);
    } else {
        tag.remove_year();
    }
    tag.insert_text(ItemKey::AlbumArtist, meta.artist_text());

    if let Some(cover) = cover {
        tag.remove_picture_type(PictureType::CoverFront);
        let mime = if cover.len() >= 8 && &cover[..8] == b"\x89PNG\r\n\x1a\n" {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        tag.push_picture(Picture::new_unchecked(
            PictureType::CoverFront,
            Some(mime),
            Some("Cover (front)".to_string()),
            cover.to_vec(),
        ));
    }

    tag.save_to_path(path, WriteOptions::default())
        .map_err(|e| format!("写入标签失败: {e}"))
}

#[allow(dead_code)]
pub fn run_batch(
    tasks: Vec<(usize, PathBuf)>,
    options: BatchOptions,
    mut emit: impl FnMut(BatchEvent),
    stop: std::sync::Arc<AtomicBool>,
) {
    let client = HttpClient::new();
    let mut stopped = false;

    for (index, path) in tasks {
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        emit(BatchEvent::Item {
            index,
            state: ItemState::Searching,
            message: "正在搜索 QQ 音乐…".to_string(),
            meta: None,
        });
        match resolve_meta(&client, &path) {
            Ok(ResolveResult::Found { meta, note }) => {
                if options.dry_run {
                    emit(BatchEvent::Item {
                        index,
                        state: ItemState::Done,
                        message: format!("预览匹配成功（未写入） · {note}"),
                        meta: Some(meta),
                    });
                    continue;
                }
                emit(BatchEvent::Item {
                    index,
                    state: ItemState::Writing,
                    message: "正在写入标签与封面…".to_string(),
                    meta: Some(meta.clone()),
                });
                let cover = if options.write_cover {
                    fetch_cover(&client, &meta)
                } else {
                    None
                };
                let first = write_tags(&path, &meta, cover.as_deref());
                let result = match first {
                    Ok(()) => Ok(if cover.is_some() {
                        "已写入标签与封面".to_string()
                    } else {
                        "已写入标签".to_string()
                    }),
                    Err(err) if cover.is_some() => {
                        // OGG / WAV may refuse embedded pictures; fall back to text tags.
                        write_tags(&path, &meta, None).map(|_| format!("已写入标签（封面未内嵌: {err}）"))
                    }
                    Err(err) => Err(err),
                };
                match result {
                    Ok(message) => {
                        emit(BatchEvent::Item {
                            index,
                            state: ItemState::Done,
                            message,
                            meta: Some(meta),
                        });
                    }
                    Err(err) => {
                        emit(BatchEvent::Item {
                            index,
                            state: ItemState::Failed,
                            message: err,
                            meta: Some(meta),
                        });
                    }
                }
            }
            Ok(ResolveResult::NoMatch(reason)) => {
                emit(BatchEvent::Item {
                    index,
                    state: ItemState::Skipped,
                    message: reason,
                    meta: None,
                });
            }
            Err(err) => {
                emit(BatchEvent::Item {
                    index,
                    state: ItemState::Failed,
                    message: err,
                    meta: None,
                });
            }
        }
    }

    emit(BatchEvent::Finished { stopped });
}

/// Headless helper used for verification: resolve and tag one file.
pub fn apply_file_cli(path: &Path, write_cover: bool, dry_run: bool) -> Result<String, String> {
    let client = HttpClient::new();
    match resolve_meta(&client, path)? {
        ResolveResult::NoMatch(reason) => Err(reason),
        ResolveResult::Found { meta, note } => {
            if dry_run {
                return Ok(format!(
                    "{} / {} / {} ({note})",
                    meta.title,
                    meta.artist_text(),
                    meta.album
                ));
            }
            let cover = if write_cover {
                fetch_cover(&client, &meta)
            } else {
                None
            };
            write_tags(path, &meta, cover.as_deref())?;
            Ok(format!(
                "{} / {} / {} ({}, 封面: {})",
                meta.title,
                meta.artist_text(),
                meta.album,
                note,
                if cover.is_some() { "已写入" } else { "无" }
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_candidates_support_title_artist_and_quality_suffix() {
        let candidates = stem_candidates("日不落-蔡依林_L");
        assert!(candidates.contains(&("蔡依林".to_string(), "日不落".to_string())));
        assert!(candidates.contains(&("日不落".to_string(), "蔡依林".to_string())));
        let spaced = stem_candidates("陈奕迅 - 十年_L");
        assert_eq!(spaced[0], ("陈奕迅".to_string(), "十年".to_string()));
    }

    #[test]
    fn similarity_handles_punctuation_and_separators() {
        assert!(similar("日不落", "日不落") > 0.99);
        assert!(similar("sasakure_UK _ 初音未来", "sasakure.UK、初音未来") > 0.9);
        assert!(similar("十年", "明年今日") < 0.3);
    }

    #[test]
    fn parses_smartbox_and_picks_title_first_candidate() {
        let v = json!({
            "data": {"song": {"itemlist": [
                {"mid": "003oOVln0os6Jo", "name": "日不落", "singer": "蔡依林"},
                {"mid": "other", "name": "日不落 (Live)", "singer": "其他歌手"}
            ]}}
        });
        let items = parse_smartbox(&v);
        assert_eq!(items.len(), 2);
        let hit = pick_search_result(&items, "蔡依林", "日不落").expect("match");
        assert_eq!(hit.mid, "003oOVln0os6Jo");
    }

    #[test]
    fn parses_detail_into_track_meta() {
        let v = json!({
            "req": {"code": 0, "data": {
                "track_info": {
                    "name": "Test Song", "mid": "000testsongmid",
                    "index_album": 4, "index_cd": 0,
                    "singer": [{"name": "Test Artist", "mid": "000testsinger0"}],
                    "album": {"name": "Test Album", "mid": "000testalbum00", "time_public": "2024-01-02"}
                },
                "info": {"genre": {"content": [{"value": "Pop"}]}}
            }}
        });
        let meta = parse_detail(&v, "fallback").expect("detail");
        assert_eq!(meta.title, "Test Song");
        assert_eq!(meta.artists, vec!["Test Artist".to_string()]);
        assert_eq!(meta.album, "Test Album");
        assert_eq!(meta.album_mid, "000testalbum00");
        assert_eq!(meta.year, "2024");
        assert_eq!(meta.genre, "Pop");
        assert_eq!(meta.track, 4);
    }

    #[test]
    fn rejects_unrelated_artist() {
        let items = vec![SearchItem {
            mid: "x".into(),
            title: "日不落".into(),
            artists: vec!["其他歌手".into()],
        }];
        assert!(pick_search_result(&items, "蔡依林", "日不落").is_none());
    }

    #[test]
    fn handles_translation_suffix_and_clean_artist_query() {
        assert_eq!(
            strip_translation_suffix("蜘蛛糸モノポリー (蜘蛛丝Monopoly)").as_deref(),
            Some("蜘蛛糸モノポリー")
        );
        assert_eq!(strip_translation_suffix("十年 (Live)"), None);
        assert_eq!(
            strip_translation_suffix("SAKURA (樱花)").as_deref(),
            Some("SAKURA")
        );
        assert_eq!(strip_translation_suffix("起风了 (买辣椒也用券)"), None);
        assert_eq!(
            clean_artist_for_query("sasakure_UK _ 初音未来"),
            "sasakure_UK 初音未来"
        );
        let items = vec![SearchItem {
            mid: "0005sIJW42XIkT".into(),
            title: "蜘蛛糸モノポリー".into(),
            artists: vec!["sasakure.UK".into(), "初音未来".into()],
        }];
        let hit = pick_search_result(
            &items,
            "sasakure_UK _ 初音未来",
            "蜘蛛糸モノポリー (蜘蛛丝Monopoly)",
        )
        .expect("translation suffix should match");
        assert_eq!(hit.mid, "0005sIJW42XIkT");
        let sakura_items = vec![
            SearchItem {
                mid: "003TbVFX2NXTmt".into(),
                title: "SAKURA -2016 Live Track (Atsugi) -".into(),
                artists: vec!["生物股长".into()],
            },
            SearchItem {
                mid: "000zY8zp16QdrY".into(),
                title: "SAKURA".into(),
                artists: vec!["生物股长".into()],
            },
        ];
        let sakura = pick_search_result(&sakura_items, "生物股长", "SAKURA (樱花)")
            .expect("pure CJK translation suffix should match");
        assert_eq!(sakura.mid, "000zY8zp16QdrY");
    }

    fn write_silent_wav(path: &Path) {
        let sample_rate = 8000u32;
        let data_len = 16u32; // 8 samples of 16-bit mono
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&vec![0u8; data_len as usize]);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn writes_tags_and_cover_to_wav() {
        let dir = std::env::temp_dir().join("qqmeta_gpui_test");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("silent.wav");
        write_silent_wav(&path);
        let meta = TrackMeta {
            title: "Test Song".into(),
            artists: vec!["Test Artist".into()],
            album: "Test Album".into(),
            year: "2024".into(),
            track: 4,
            ..Default::default()
        };
        let cover = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4];
        write_tags(&path, &meta, Some(&cover)).expect("write tags");
        let tagged = lofty::read_from_path(&path).expect("read back");
        let tag = tagged.primary_tag().expect("tag");
        assert_eq!(tag.title().as_deref(), Some("Test Song"));
        assert_eq!(tag.artist().as_deref(), Some("Test Artist"));
        assert_eq!(tag.album().as_deref(), Some("Test Album"));
        assert_eq!(tag.pictures().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
