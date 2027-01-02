//! Unified conversion pipeline: decrypt encrypted containers (pure Rust),
//! transcode with FFmpeg, then optionally complete QQ Music tags and cover art.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::decrypt::{self, NcmMeta};
use crate::meta::{self, BatchEvent, ItemState, TrackMeta};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OutputFormat {
    Copy,
    Mp3,
    Flac,
    Wav,
}

impl OutputFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Copy => "",
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Wav => "wav",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Copy => "保持原格式 (Copy)",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::Wav => "WAV",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Copy => "Copy",
            Self::Mp3 => "MP3",
            Self::Flac => "FLAC",
            Self::Wav => "WAV",
        }
    }

    #[allow(dead_code)]
    pub fn next(self) -> Self {
        match self {
            Self::Copy => Self::Mp3,
            Self::Mp3 => Self::Flac,
            Self::Flac => Self::Wav,
            Self::Wav => Self::Copy,
        }
    }

    pub fn from_arg(arg: &str) -> Option<Self> {
        match arg.trim().to_ascii_lowercase().as_str() {
            "copy" | "original" | "keep" => Some(Self::Copy),
            "mp3" => Some(Self::Mp3),
            "flac" => Some(Self::Flac),
            "wav" => Some(Self::Wav),
            _ => None,
        }
    }
}

pub const MP3_QUALITIES: [i32; 4] = [0, 2, 5, 7];

pub fn normalize_mp3_quality(q: i32) -> i32 {
    if MP3_QUALITIES.contains(&q) { q } else { 2 }
}

pub fn mp3_quality_label(q: i32) -> &'static str {
    match normalize_mp3_quality(q) {
        0 => "V0 最高",
        2 => "V2 标准",
        5 => "V5 较小",
        _ => "V7 最小",
    }
}

#[derive(Clone, Debug)]
pub struct ConvertOptions {
    /// `None` means "same directory as each source file".
    pub output_dir: Option<PathBuf>,
    pub format: OutputFormat,
    pub mp3_quality: i32,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            output_dir: None,
            format: OutputFormat::Copy,
            mp3_quality: 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct RunOptions {
    pub output_dir: Option<PathBuf>,
    pub format: OutputFormat,
    pub mp3_quality: i32,
    pub metadata: bool,
    pub write_cover: bool,
    pub dry_run: bool,
}

impl RunOptions {
    fn audio(&self) -> ConvertOptions {
        ConvertOptions {
            output_dir: self.output_dir.clone(),
            format: self.format,
            mp3_quality: normalize_mp3_quality(self.mp3_quality),
        }
    }
}

pub struct AudioResult {
    pub output: PathBuf,
    pub changed: bool,
    #[allow(dead_code)]
    pub ncm_meta: Option<NcmMeta>,
    pub message: String,
}

struct TempPath(PathBuf);

impl TempPath {
    fn new(dir: &Path, ext: &str, bytes: &[u8]) -> Result<Self, String> {
        fs::create_dir_all(dir).map_err(|e| format!("创建临时目录失败: {e}"))?;
        let path = unique_path(dir, "", ext);
        fs::write(&path, bytes).map_err(|e| format!("写入临时音频失败: {e}"))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

static UNIQUE_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_path(dir: &Path, prefix: &str, ext: &str) -> PathBuf {
    let n = UNIQUE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let suffix = if ext.is_empty() { String::new() } else { format!(".{ext}") };
    dir.join(format!(".kugo-{prefix}{pid}-{n}{suffix}"))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca.to_string_lossy().to_lowercase() == cb.to_string_lossy().to_lowercase()
}

fn replace_file(temp: &Path, dest: &Path) -> Result<(), String> {
    if dest.exists() {
        fs::remove_file(dest).map_err(|e| format!("无法替换目标文件 {}: {e}", dest.display()))?;
    }
    fs::rename(temp, dest).map_err(|e| format!("保存输出文件失败 {}: {e}", dest.display()))
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = dest.parent().ok_or("输出路径没有父目录")?;
    fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
    let tmp = unique_path(parent, "write-", "tmp");
    fs::write(&tmp, bytes).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("写入输出文件失败: {e}")
    })?;
    replace_file(&tmp, dest).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn copy_atomic(source: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest.parent().ok_or("输出路径没有父目录")?;
    fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
    let tmp = unique_path(parent, "copy-", "tmp");
    fs::copy(source, &tmp).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("复制音频失败: {e}")
    })?;
    replace_file(&tmp, dest).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn select_output_path(
    source: &Path,
    out_dir: &Path,
    target_ext: &str,
    source_ext: &str,
    encrypted: bool,
    format: OutputFormat,
    explicit_out_dir: bool,
) -> (PathBuf, bool) {
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("audio");
    let src_parent = source.parent().unwrap_or_else(|| Path::new("."));
    let out_same_dir = same_path(out_dir, src_parent);
    let same_ext = source_ext.eq_ignore_ascii_case(target_ext);
    // Already in the requested format and writing back to the same file: no
    // transcode/copy is required, only metadata may still be written in place.
    let in_place = !encrypted
        && same_ext
        && (format == OutputFormat::Copy || !explicit_out_dir || out_same_dir);
    if in_place {
        return (source.to_path_buf(), true);
    }
    let mut dest = out_dir.join(format!("{stem}.{target_ext}"));
    if !encrypted && same_path(&dest, source) {
        dest = out_dir.join(format!("{stem} (转换).{target_ext}"));
    }
    (dest, false)
}

/// Find a usable FFmpeg: explicit env override, next to the executable, the
/// verified runtime cache left by the previous Kugo app, project vendor dir,
/// then PATH.
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("KUGO_FFMPEG") {
        let trimmed = raw.trim().trim_matches('"');
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let cwd = std::env::current_dir().ok();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = &exe_dir {
        candidates.push(dir.join("ffmpeg.exe"));
        candidates.push(dir.join("vendor").join("ffmpeg.exe"));
        candidates.push(dir.join("resources").join("ffmpeg.exe"));
    }
    if let Some(dir) = &cwd {
        candidates.push(dir.join("vendor").join("ffmpeg.exe"));
        candidates.push(dir.join("tools").join("ffmpeg.exe"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        for root in [
            local.join("Kugo Music Converter").join("runtime"),
            local.join("Programs").join("Kugo Music Converter"),
            local.join("Programs").join("Kugo Music Converter").join("resources"),
        ] {
            candidates.push(root.join("ffmpeg.exe"));
            if root.is_dir() {
                for entry in walkdir::WalkDir::new(&root)
                    .max_depth(3)
                    .into_iter()
                    .filter_map(Result::ok)
                {
                    if entry.file_type().is_file()
                        && entry.file_name().to_string_lossy().eq_ignore_ascii_case("ffmpeg.exe")
                    {
                        candidates.push(entry.into_path());
                    }
                }
            }
        }
    }
    for candidate in &candidates {
        if candidate.is_file() {
            return Some(candidate.clone());
        }
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for name in ["ffmpeg.exe", "ffmpeg"] {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn ffmpeg_args(
    input: &Path,
    output: &Path,
    format: OutputFormat,
    mp3_quality: i32,
    tolerant: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-threads".into(),
        "1".into(),
    ];
    if tolerant {
        args.extend(["-err_detect".into(), "ignore_err".into(), "-fflags".into(), "+discardcorrupt+genpts".into()]);
    }
    args.extend(["-i".into(), input.to_string_lossy().to_string()]);
    args.extend(["-map".into(), "0:a:0".into(), "-map_metadata".into(), "0".into(), "-vn".into()]);
    match format {
        OutputFormat::Wav => args.extend(["-c:a".into(), "pcm_s16le".into()]),
        OutputFormat::Flac => args.extend(["-c:a".into(), "flac".into()]),
        OutputFormat::Mp3 | OutputFormat::Copy => args.extend([
            "-c:a".into(),
            "libmp3lame".into(),
            "-q:a".into(),
            normalize_mp3_quality(mp3_quality).to_string(),
        ]),
    }
    args.push(output.to_string_lossy().to_string());
    args
}

fn run_ffmpeg_once(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    format: OutputFormat,
    mp3_quality: i32,
    tolerant: bool,
) -> Result<(), String> {
    let args = ffmpeg_args(input, output, format, mp3_quality, tolerant);
    let mut command = Command::new(ffmpeg);
    command
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let result = command.output().map_err(|e| {
        format!(
            "无法启动 FFmpeg（{}）：{e}。请设置 KUGO_FFMPEG 或在程序目录放置 ffmpeg.exe",
            ffmpeg.display()
        )
    })?;
    if result.status.success() {
        if output.is_file() && fs::metadata(output).map(|m| m.len() > 0).unwrap_or(false) {
            return Ok(());
        }
        return Err("FFmpeg 执行完成但输出文件缺失或为空".to_string());
    }
    let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
    let msg = if stderr.is_empty() {
        format!("FFmpeg 退出码 {:?}", result.status.code())
    } else {
        stderr.chars().take(1200).collect::<String>()
    };
    Err(format!("FFmpeg 转码失败: {msg}"))
}

fn transcode_to_file(
    ffmpeg: &Path,
    input: &Path,
    dest: &Path,
    format: OutputFormat,
    mp3_quality: i32,
) -> Result<(), String> {
    let parent = dest.parent().ok_or("输出路径没有父目录")?;
    fs::create_dir_all(parent).map_err(|e| format!("创建输出目录失败: {e}"))?;
    let tmp = unique_path(parent, "ffmpeg-", format.ext());
    let first = run_ffmpeg_once(ffmpeg, input, &tmp, format, mp3_quality, false);
    let retry_needed = match &first {
        Err(err) => {
            let lower = err.to_ascii_lowercase();
            lower.contains("crc mismatch") || lower.contains("header processing failed")
        }
        Ok(()) => false,
    };
    if retry_needed {
        let _ = fs::remove_file(&tmp);
        if let Err(err) = run_ffmpeg_once(ffmpeg, input, &tmp, format, mp3_quality, true) {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }
    } else if let Err(err) = first {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    replace_file(&tmp, dest).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn target_ext_for(format: OutputFormat) -> Option<&'static str> {
    match format {
        OutputFormat::Copy => None,
        other => Some(other.ext()),
    }
}

fn plan_or_convert_encrypted(
    source: &Path,
    options: &ConvertOptions,
    dry_run: bool,
) -> Result<AudioResult, String> {
    let decrypted = decrypt::decrypt_file(source)?;
    let out_dir = options.output_dir.clone().unwrap_or_else(|| {
        source.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
    });
    let target_ext = target_ext_for(options.format).unwrap_or(&decrypted.ext);
    let (dest, _) = select_output_path(
        source,
        &out_dir,
        target_ext,
        &decrypted.ext,
        true,
        options.format,
        options.output_dir.is_some(),
    );
    if dry_run {
        return Ok(AudioResult {
            output: dest,
            changed: true,
            ncm_meta: decrypted.ncm_meta,
            message: format!("{} · 将解密/转换", decrypted.note),
        });
    }
    fs::create_dir_all(&out_dir).map_err(|e| format!("创建输出目录失败: {e}"))?;
    let same_as_decrypted = options.format == OutputFormat::Copy
        || decrypted.ext.eq_ignore_ascii_case(target_ext);
    if same_as_decrypted {
        write_atomic(&dest, &decrypted.bytes)?;
        return Ok(AudioResult {
            output: dest,
            changed: true,
            ncm_meta: decrypted.ncm_meta,
            message: if options.format == OutputFormat::Copy {
                format!("{} · 已输出原始音频", decrypted.note)
            } else {
                format!("{} · 格式已是 {}，未重新编码", decrypted.note, target_ext.to_uppercase())
            },
        });
    }
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        "未找到 FFmpeg，无法转码。请设置 KUGO_FFMPEG，或在程序目录放置 ffmpeg.exe".to_string()
    })?;
    let temp_dir = std::env::temp_dir().join("kugo-music-converter");
    let temp = TempPath::new(&temp_dir, &decrypted.ext, &decrypted.bytes)?;
    transcode_to_file(&ffmpeg, temp.path(), &dest, options.format, options.mp3_quality)?;
    Ok(AudioResult {
        output: dest,
        changed: true,
        ncm_meta: decrypted.ncm_meta,
        message: format!("{} · 已转码为 {}", decrypted.note, options.format.short_label()),
    })
}

/// Decrypt, transcode or copy one input. For dry runs nothing is written.
pub fn convert_audio(
    source: &Path,
    options: &ConvertOptions,
    dry_run: bool,
) -> Result<AudioResult, String> {
    if decrypt::is_encrypted_file(source) {
        return plan_or_convert_encrypted(source, options, dry_run);
    }
    if !decrypt::is_plain_audio(source) {
        return Err("不支持的输入格式".to_string());
    }
    let source_ext = decrypt::detect_audio_ext(source).unwrap_or_else(|| {
        source
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp3")
            .to_ascii_lowercase()
    });
    let out_dir = options.output_dir.clone().unwrap_or_else(|| {
        source.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
    });
    let target_ext = target_ext_for(options.format).unwrap_or(&source_ext);
    let (dest, in_place) = select_output_path(
        source,
        &out_dir,
        target_ext,
        &source_ext,
        false,
        options.format,
        options.output_dir.is_some(),
    );
    if dry_run {
        return Ok(AudioResult {
            output: dest,
            changed: !in_place,
            ncm_meta: None,
            message: if in_place {
                "已是目标格式，无需转换".to_string()
            } else {
                format!("将输出为 {}", target_ext.to_uppercase())
            },
        });
    }
    if in_place {
        return Ok(AudioResult {
            output: source.to_path_buf(),
            changed: false,
            ncm_meta: None,
            message: "已是目标格式，未重新编码".to_string(),
        });
    }
    fs::create_dir_all(&out_dir).map_err(|e| format!("创建输出目录失败: {e}"))?;
    if source_ext.eq_ignore_ascii_case(target_ext) {
        copy_atomic(source, &dest)?;
        return Ok(AudioResult {
            output: dest,
            changed: true,
            ncm_meta: None,
            message: format!("已复制为 {}", target_ext.to_uppercase()),
        });
    }
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        "未找到 FFmpeg，无法转码。请设置 KUGO_FFMPEG，或在程序目录放置 ffmpeg.exe".to_string()
    })?;
    transcode_to_file(&ffmpeg, source, &dest, options.format, options.mp3_quality)?;
    Ok(AudioResult {
        output: dest,
        changed: true,
        ncm_meta: None,
        message: format!("已转码为 {}", options.format.short_label()),
    })
}

fn cover_and_write_tags(client: &meta::HttpClient, path: &Path, meta: &TrackMeta, write_cover: bool) -> Result<String, String> {
    let cover = if write_cover {
        meta::fetch_cover(client, meta)
    } else {
        None
    };
    match meta::write_tags(path, meta, cover.as_deref()) {
        Ok(()) => Ok(if cover.is_some() {
            "已写入标签与封面".to_string()
        } else if write_cover {
            "已写入标签（封面未获取到）".to_string()
        } else {
            "已写入标签".to_string()
        }),
        Err(err) if cover.is_some() => meta::write_tags(path, meta, None)
            .map(|_| format!("已写入标签（封面未内嵌: {err}）"))
            .map_err(|text_err| format!("{err}; 仅写文本标签也失败: {text_err}")),
        Err(err) => Err(err),
    }
}

/// Unified batch used by both the GUI and the headless CLI. Emits the original
/// QQMeta Studio item states so the existing GPUI queue can render progress.
pub fn run_batch(
    tasks: Vec<(usize, PathBuf)>,
    options: RunOptions,
    mut emit: impl FnMut(BatchEvent),
    stop: Arc<AtomicBool>,
) {
    let client = meta::HttpClient::new();
    let mut stopped = false;
    for (index, path) in tasks {
        if stop.load(Ordering::Relaxed) {
            stopped = true;
            break;
        }
        emit(BatchEvent::Item {
            index,
            state: ItemState::Searching,
            message: if options.metadata {
                "正在搜索 QQ 音乐…".to_string()
            } else {
                "正在准备音频…".to_string()
            },
            meta: None,
        });

        let mut found_meta: Option<TrackMeta> = None;
        let mut metadata_problem: Option<String> = None;
        if options.metadata {
            match meta::resolve_meta(&client, &path) {
                Ok(meta::ResolveResult::Found { meta, note }) => {
                    found_meta = Some(meta);
                    if !note.is_empty() {
                        // Note is intentionally not persisted; the UI shows the track instead.
                    }
                }
                Ok(meta::ResolveResult::NoMatch(reason)) => metadata_problem = Some(reason),
                Err(err) => metadata_problem = Some(format!("元数据查询失败: {err}")),
            }
        }

        emit(BatchEvent::Item {
            index,
            state: ItemState::Writing,
            message: if options.dry_run {
                "正在预览转换…".to_string()
            } else {
                "正在解密/转换音频…".to_string()
            },
            meta: found_meta.clone(),
        });

        let audio_options = options.audio();
        let audio = match convert_audio(&path, &audio_options, options.dry_run) {
            Ok(result) => result,
            Err(err) => {
                emit(BatchEvent::Item {
                    index,
                    state: ItemState::Failed,
                    message: err,
                    meta: found_meta,
                });
                continue;
            }
        };

        if options.dry_run {
            if options.metadata {
                if let Some(meta) = found_meta {
                    emit(BatchEvent::Item {
                        index,
                        state: ItemState::Done,
                        message: format!(
                            "预览：将输出 {} · 匹配 {} / {}（未写入）",
                            audio.output.display(),
                            meta.title,
                            meta.artist_text()
                        ),
                        meta: Some(meta),
                    });
                } else {
                    emit(BatchEvent::Item {
                        index,
                        state: ItemState::Skipped,
                        message: format!(
                            "预览：{} · 元数据未匹配: {}",
                            audio.output.display(),
                            metadata_problem.unwrap_or_else(|| "无匹配".to_string())
                        ),
                        meta: None,
                    });
                }
            } else {
                emit(BatchEvent::Item {
                    index,
                    state: ItemState::Done,
                    message: format!("预览：将输出 {} · {}", audio.output.display(), audio.message),
                    meta: None,
                });
            }
            continue;
        }

        let mut notes: Vec<String> = vec![audio.message.clone()];
        let mut state = ItemState::Done;
        if let Some(meta) = found_meta.as_ref() {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
            }
            emit(BatchEvent::Item {
                index,
                state: ItemState::Writing,
                message: format!("正在写入标签与封面… → {}", audio.output.display()),
                meta: Some(meta.clone()),
            });
            match cover_and_write_tags(&client, &audio.output, meta, options.write_cover) {
                Ok(note) => notes.push(note),
                Err(err) => {
                    notes.push(format!("写标签失败: {err}"));
                    if !audio.changed {
                        state = ItemState::Failed;
                    }
                }
            }
        } else if options.metadata {
            notes.push(format!(
                "元数据未补全: {}",
                metadata_problem.unwrap_or_else(|| "无匹配".to_string())
            ));
            if !audio.changed {
                state = ItemState::Skipped;
            }
        } else if !audio.changed {
            notes.push("原文件保持不变".to_string());
        }

        emit(BatchEvent::Item {
            index,
            state,
            message: notes.join(" · "),
            meta: found_meta,
        });
    }

    emit(BatchEvent::Finished { stopped });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_cycles_and_parses() {
        let mut f = OutputFormat::Copy;
        for expected in [OutputFormat::Mp3, OutputFormat::Flac, OutputFormat::Wav, OutputFormat::Copy] {
            f = f.next();
            assert_eq!(f, expected);
        }
        assert_eq!(OutputFormat::from_arg("FLAC"), Some(OutputFormat::Flac));
        assert_eq!(OutputFormat::from_arg("keep"), Some(OutputFormat::Copy));
        assert_eq!(OutputFormat::from_arg("ogg"), None);
    }

    #[test]
    fn ffmpeg_arguments_select_codecs() {
        let input = Path::new("in.flac");
        let output = Path::new("out.mp3");
        let args = ffmpeg_args(input, output, OutputFormat::Mp3, 2, false);
        assert!(args.windows(2).any(|w| w == ["-c:a", "libmp3lame"]));
        assert!(args.windows(2).any(|w| w == ["-q:a", "2"]));
        let wav = ffmpeg_args(input, Path::new("out.wav"), OutputFormat::Wav, 2, true);
        assert!(wav.windows(2).any(|w| w == ["-c:a", "pcm_s16le"]));
        assert!(wav.windows(2).any(|w| w == ["-err_detect", "ignore_err"]));
    }

    #[test]
    fn quality_normalization_accepts_only_supported_vbr_levels() {
        assert_eq!(normalize_mp3_quality(0), 0);
        assert_eq!(normalize_mp3_quality(5), 5);
        assert_eq!(normalize_mp3_quality(3), 2);
        assert_eq!(mp3_quality_label(7), "V7 最小");
    }
}
