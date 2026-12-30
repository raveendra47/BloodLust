//! Web video and audio extraction via `yt-dlp` with bundled `ffmpeg` merging.

use std::collections::{BTreeMap, VecDeque};
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use bloodlust_link::protocol::{MediaFormat, MediaInfo, Request, TroubleKind};
use serde::Deserialize;

use crate::lock;
use crate::trouble::{Result, trouble};

/// Prefix emitted by `--progress-template` so progress lines are distinguished cleanly.
const PROGRESS_PREFIX: &str = "BLOODLUST_PROG|";
/// Maximum stderr lines retained for diagnostics.
const MAX_ERR_LINES: usize = 20;
/// Maximum bytes accepted from `yt-dlp --dump-single-json`.
const MAX_PROBE_BYTES: usize = 32 * 1024 * 1024;
/// Standard quality tiers shown in the interactive picker when available.
const HEIGHT_TIERS: &[u32] = &[2160, 1440, 1080, 720, 480, 360];

/// Located external helper binaries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tools {
    pub(crate) yt_dlp: Option<PathBuf>,
    pub(crate) ffmpeg: Option<PathBuf>,
    pub(crate) ffprobe: Option<PathBuf>,
}

/// Specification for running a `yt-dlp` + `ffmpeg` download into a claimed `.part` path.
#[derive(Clone, Debug)]
pub(crate) struct MediaJob {
    pub(crate) request: Request,
    pub(crate) part_path: PathBuf,
    pub(crate) selector: String,
    pub(crate) ext: String,
    pub(crate) audio_only: bool,
    /// Per-download speed limit in bytes per second, or `0` for unlimited.
    pub(crate) limit: u64,
}

/// Live progress reported while `yt-dlp` downloads and `ffmpeg` merges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MediaProgress {
    pub(crate) done: u64,
    pub(crate) total: Option<u64>,
}

/// Handle used by `veins` to cancel an active `yt-dlp` process immediately.
#[derive(Clone, Default)]
pub(crate) struct MediaStop {
    halted: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
}

impl MediaStop {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn halt(&self) {
        self.halted.store(true, Ordering::SeqCst);
        if let Some(child) = lock(&self.child).as_mut() {
            let _ = child.kill();
        }
    }

    pub(crate) fn is_halted(&self) -> bool {
        self.halted.load(Ordering::SeqCst)
    }
}

impl Tools {
    /// Finds `yt-dlp`, `ffmpeg`, and `ffprobe`, preferring bundled binaries beside the executable.
    pub(crate) fn locate(data_dir: Option<&Path>) -> Self {
        let roots = search_roots(data_dir);
        Self {
            yt_dlp: find_binary("yt-dlp", &roots),
            ffmpeg: find_binary("ffmpeg", &roots),
            ffprobe: find_binary("ffprobe", &roots),
        }
    }

    /// Directory containing bundled/local `ffmpeg`, passed to `yt-dlp --ffmpeg-location`.
    pub(crate) fn ffmpeg_dir(&self) -> Option<&Path> {
        self.ffmpeg.as_deref().and_then(Path::parent)
    }
}

/// Resolves a media page URL with `yt-dlp --dump-single-json --no-playlist`.
///
/// Returns `Ok(None)` when `yt-dlp` is not installed or does not recognize the page as a supported
/// media URL so the caller can fall back to BloodLust's regular HTML-page fault.
pub(crate) fn probe(request: &Request, data_dir: Option<&Path>) -> Result<Option<MediaInfo>> {
    if !is_http_url(&request.url) {
        return Ok(None);
    }
    let tools = Tools::locate(data_dir);
    let Some(yt_dlp) = tools.yt_dlp.as_deref() else {
        return Ok(None);
    };

    let mut command = Command::new(yt_dlp);
    no_console(&mut command);
    command
        .arg("--dump-single-json")
        .arg("--no-playlist")
        .arg("--no-warnings")
        .arg("--no-color")
        .arg("--skip-download")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(dir) = tools.ffmpeg_dir() {
        command.arg("--ffmpeg-location").arg(dir);
    }
    apply_request(&mut command, request);
    command.arg("--").arg(&request.url);

    let mut child = command.spawn().map_err(|err| {
        trouble(
            TroubleKind::Unable,
            format!("failed to start yt-dlp: {err}"),
        )
    })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| trouble(TroubleKind::Unable, "yt-dlp stdout unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| trouble(TroubleKind::Unable, "yt-dlp stderr unavailable"))?;

    let err_reader = thread::spawn(move || read_tail_lines(BufReader::new(stderr)));
    let raw_json = match read_bounded(stdout, MAX_PROBE_BYTES) {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = err_reader.join();
            return Err(err);
        }
    };
    let status = child
        .wait()
        .map_err(|err| trouble(TroubleKind::Unable, format!("yt-dlp wait failed: {err}")))?;
    let err_lines = err_reader.join().unwrap_or_default();

    if !status.success() {
        let joined = err_lines.join(" | ");
        if is_unsupported_error(&joined) {
            return Ok(None);
        }
        return Err(trouble(
            TroubleKind::Unable,
            if joined.is_empty() {
                format!("yt-dlp exited with {status}")
            } else {
                joined
            },
        ));
    }

    let parsed: RawInfo = serde_json::from_slice(&raw_json).map_err(|err| {
        trouble(
            TroubleKind::Unable,
            format!("invalid yt-dlp metadata: {err}"),
        )
    })?;

    let formats = build_formats(&parsed, tools.ffmpeg.is_some());
    if formats.is_empty() {
        return Ok(None);
    }

    let title = sanitize_title(parsed.title.as_deref().unwrap_or("video"));
    Ok(Some(MediaInfo { title, formats }))
}

/// Downloads and merges the selected format into `job.part_path`, returning the final byte length.
pub(crate) fn download(
    job: &MediaJob,
    data_dir: Option<&Path>,
    stop: &MediaStop,
    mut on_progress: impl FnMut(MediaProgress),
) -> Result<u64> {
    if !is_http_url(&job.request.url) {
        return Err(trouble(TroubleKind::Address, "unsupported media URL"));
    }
    let tools = Tools::locate(data_dir);
    let yt_dlp = tools.yt_dlp.as_deref().ok_or_else(|| {
        trouble(
            TroubleKind::Unable,
            "yt-dlp was not found beside BloodLust or in PATH",
        )
    })?;

    if stop.is_halted() {
        return Err(trouble(TroubleKind::Cut, "halted"));
    }

    let stage_dir = staging_dir(&job.part_path);
    fs::create_dir_all(&stage_dir).map_err(|err| {
        trouble(
            TroubleKind::Disk,
            format!("cannot create staging dir: {err}"),
        )
    })?;

    let output_template = stage_dir.join("media.%(ext)s");
    let mut command = Command::new(yt_dlp);
    no_console(&mut command);
    command
        .arg("--no-playlist")
        .arg("--no-warnings")
        .arg("--no-color")
        .arg("--no-mtime")
        .arg("--newline")
        .arg("--continue")
        .arg("--progress")
        .arg("--progress-template")
        .arg(format!(
            "download:{PROGRESS_PREFIX}%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s"
        ))
        .arg("-f")
        .arg(if job.selector.is_empty() {
            "bestvideo+bestaudio/best"
        } else {
            &job.selector
        })
        .arg("-o")
        .arg(&output_template)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(dir) = tools.ffmpeg_dir() {
        command.arg("--ffmpeg-location").arg(dir);
    }

    if job.audio_only {
        command
            .arg("--extract-audio")
            .arg("--audio-format")
            .arg(if job.ext.is_empty() { "mp3" } else { &job.ext });
    } else if !job.ext.is_empty() {
        command.arg("--merge-output-format").arg(&job.ext);
    }

    if job.limit > 0 {
        command.arg("--limit-rate").arg(job.limit.to_string());
    }

    apply_request(&mut command, &job.request);
    command.arg("--").arg(&job.request.url);

    let mut child = command.spawn().map_err(|err| {
        trouble(
            TroubleKind::Unable,
            format!("failed to start yt-dlp: {err}"),
        )
    })?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| trouble(TroubleKind::Unable, "yt-dlp stdout unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| trouble(TroubleKind::Unable, "yt-dlp stderr unavailable"))?;

    {
        let mut slot = lock(&stop.child);
        if stop.is_halted() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(trouble(TroubleKind::Cut, "halted"));
        }
        *slot = Some(child);
    }

    let err_reader = thread::spawn(move || read_tail_lines(BufReader::new(stderr)));

    let mut committed: u64 = 0;
    let mut current_stream: u64 = 0;
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    while reader.read_line(&mut line).unwrap_or(0) > 0 {
        if stop.is_halted() {
            break;
        }
        if let Some((downloaded, total)) = parse_progress_line(line.trim()) {
            if downloaded < current_stream {
                committed = committed.saturating_add(current_stream);
            }
            current_stream = downloaded;
            let done = committed.saturating_add(current_stream);
            let combined_total = total.map(|whole| committed.saturating_add(whole).max(done));
            on_progress(MediaProgress {
                done,
                total: combined_total,
            });
        }
        line.clear();
    }

    let child_opt = lock(&stop.child).take();
    let status = match child_opt {
        Some(mut child) => {
            if stop.is_halted() {
                let _ = child.kill();
            }
            child
                .wait()
                .map_err(|err| trouble(TroubleKind::Unable, format!("yt-dlp wait failed: {err}")))?
        }
        None => return Err(trouble(TroubleKind::Cut, "halted")),
    };
    let err_lines = err_reader.join().unwrap_or_default();

    if stop.is_halted() {
        return Err(trouble(TroubleKind::Cut, "halted"));
    }

    if !status.success() {
        let joined = err_lines.join(" | ");
        return Err(trouble(
            TroubleKind::Unable,
            if joined.is_empty() {
                format!("yt-dlp exited with {status}")
            } else {
                joined
            },
        ));
    }

    let produced = find_produced_file(&stage_dir, &job.ext).ok_or_else(|| {
        trouble(
            TroubleKind::Disk,
            "yt-dlp finished but produced no output media file",
        )
    })?;

    let final_len = fs::metadata(&produced)
        .map_err(|err| trouble(TroubleKind::Disk, format!("cannot stat output file: {err}")))?
        .len();

    move_file_replace(&produced, &job.part_path)?;
    let _ = fs::remove_dir_all(&stage_dir);

    on_progress(MediaProgress {
        done: final_len,
        total: Some(final_len),
    });
    Ok(final_len)
}

fn staging_dir(part_path: &Path) -> PathBuf {
    let mut name = part_path.as_os_str().to_os_string();
    name.push(".media");
    PathBuf::from(name)
}

fn find_produced_file(stage_dir: &Path, preferred_ext: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(stage_dir).ok()?;
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "part" | "ytdl" | "temp") {
            continue;
        }
        candidates.push((path, ext));
    }
    if !preferred_ext.is_empty()
        && let Some((path, _)) = candidates.iter().find(|(path, ext)| {
            path.file_stem() == Some(OsStr::new("media")) && ext.eq_ignore_ascii_case(preferred_ext)
        })
    {
        return Some(path.clone());
    }
    if let Some((path, _)) = candidates
        .iter()
        .find(|(path, _)| path.file_stem() == Some(OsStr::new("media")))
    {
        return Some(path.clone());
    }
    candidates
        .into_iter()
        .max_by_key(|(path, _)| fs::metadata(path).map_or(0, |meta| meta.len()))
        .map(|(path, _)| path)
}

fn move_file_replace(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        let _ = fs::remove_file(to);
    }
    if fs::rename(from, to).is_err() {
        fs::copy(from, to)
            .map_err(|err| trouble(TroubleKind::Disk, format!("cannot place media: {err}")))?;
        let _ = fs::remove_file(from);
    }
    Ok(())
}

fn apply_request(command: &mut Command, request: &Request) {
    if !request.user_agent.is_empty() {
        command.arg("--user-agent").arg(&request.user_agent);
    }
    if !request.referrer.is_empty() {
        command.arg("--referer").arg(&request.referrer);
    }
    for header in &request.headers {
        if header.name.contains(['\r', '\n']) || header.value.contains(['\r', '\n']) {
            continue;
        }
        command
            .arg("--add-header")
            .arg(format!("{}:{}", header.name, header.value));
    }
    if !request.user.is_empty() {
        command.arg("--username").arg(&request.user);
        if !request.password.is_empty() {
            command.arg("--password").arg(&request.password);
        }
    }
}

fn search_roots(data_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        roots.push(dir.to_path_buf());
        roots.push(dir.join("bin"));
    }
    if let Some(dir) = data_dir {
        roots.push(dir.join("tools"));
        roots.push(dir.to_path_buf());
    }
    roots
}

fn find_binary(name: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let file_name = format!("{name}{}", env::consts::EXE_SUFFIX);
    for root in roots {
        let candidate = root.join(&file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(&file_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn is_http_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn is_unsupported_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("unsupported url") || lower.contains("no video formats found")
}

fn read_bounded(mut reader: impl Read, limit: usize) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 16 * 1024];
    loop {
        let n = reader
            .read(&mut chunk)
            .map_err(|err| trouble(TroubleKind::Unable, format!("read failed: {err}")))?;
        if n == 0 {
            return Ok(buf);
        }
        let Some(slice) = chunk.get(..n) else {
            return Ok(buf);
        };
        if buf.len().saturating_add(slice.len()) > limit {
            return Err(trouble(
                TroubleKind::Large,
                "yt-dlp metadata exceeded limit",
            ));
        }
        buf.extend_from_slice(slice);
    }
}

fn read_tail_lines(reader: impl BufRead) -> Vec<String> {
    let mut lines = VecDeque::with_capacity(MAX_ERR_LINES);
    for line in reader.lines().map_while(std::result::Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if lines.len() == MAX_ERR_LINES {
            lines.pop_front();
        }
        lines.push_back(trimmed.to_owned());
    }
    lines.into()
}

fn parse_progress_line(line: &str) -> Option<(u64, Option<u64>)> {
    let rest = line.strip_prefix(PROGRESS_PREFIX)?;
    let mut parts = rest.split('|');
    let downloaded = parts.next()?.trim().parse::<u64>().ok()?;
    let total = parts
        .next()
        .and_then(|value| value.trim().parse::<u64>().ok());
    let estimate = parts
        .next()
        .and_then(|value| value.trim().parse::<u64>().ok());
    Some((downloaded, total.or(estimate)))
}

fn sanitize_title(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(['.', ' ']);
    if trimmed.is_empty() {
        "video".to_owned()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[derive(Debug, Deserialize)]
struct RawInfo {
    title: Option<String>,
    ext: Option<String>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    #[serde(default)]
    formats: Vec<RawFormat>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    height: Option<u32>,
    vcodec: Option<String>,
    acodec: Option<String>,
    filesize: Option<u64>,
    filesize_approx: Option<u64>,
    tbr: Option<f64>,
}

impl RawFormat {
    fn has_video(&self) -> bool {
        self.vcodec
            .as_deref()
            .is_some_and(|codec| !codec.is_empty() && codec != "none")
            || self.height.is_some()
    }

    fn has_audio(&self) -> bool {
        self.acodec
            .as_deref()
            .is_some_and(|codec| !codec.is_empty() && codec != "none")
    }

    fn estimated_size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }
}

fn build_formats(info: &RawInfo, has_ffmpeg: bool) -> Vec<MediaFormat> {
    let mut best_audio_size: Option<u64> = None;
    let mut best_audio_tbr = 0.0_f64;
    let mut heights: BTreeMap<u32, Option<u64>> = BTreeMap::new();
    let mut any_video = false;

    for format in &info.formats {
        if format.has_audio() && !format.has_video() {
            let tbr = format.tbr.unwrap_or(0.0);
            if tbr >= best_audio_tbr {
                best_audio_tbr = tbr;
                best_audio_size = format.estimated_size();
            }
        }
        if format.has_video() {
            any_video = true;
            if let Some(height) = format.height
                && (has_ffmpeg || format.has_audio())
            {
                let size = format.estimated_size();
                heights
                    .entry(height)
                    .and_modify(|existing| {
                        if size > *existing {
                            *existing = size;
                        }
                    })
                    .or_insert(size);
            }
        }
    }

    let mut out = Vec::new();
    if !any_video && !info.formats.is_empty() {
        let size = best_audio_size.or(info.filesize).or(info.filesize_approx);
        if has_ffmpeg {
            for (label, ext) in [
                ("Audio (M4A)", "m4a"),
                ("Audio (MP3)", "mp3"),
                ("Audio (Opus)", "opus"),
            ] {
                out.push(MediaFormat {
                    label: label.to_owned(),
                    selector: "bestaudio/best".to_owned(),
                    ext: ext.to_owned(),
                    size,
                    audio_only: true,
                });
            }
        } else {
            out.push(MediaFormat {
                label: "Best audio".to_owned(),
                selector: "bestaudio/best".to_owned(),
                ext: info.ext.clone().unwrap_or_else(|| "m4a".to_owned()),
                size,
                audio_only: false,
            });
        }
        return out;
    }

    let best_ext = if has_ffmpeg {
        "mp4".to_owned()
    } else {
        info.ext.clone().unwrap_or_else(|| "mp4".to_owned())
    };
    let top_size = heights
        .values()
        .next_back()
        .copied()
        .flatten()
        .map(|video| video.saturating_add(best_audio_size.unwrap_or(0)))
        .or(info.filesize)
        .or(info.filesize_approx);

    out.push(MediaFormat {
        label: if has_ffmpeg {
            "Best quality (MP4)".to_owned()
        } else {
            "Best single-file quality".to_owned()
        },
        selector: if has_ffmpeg {
            "bestvideo+bestaudio/best".to_owned()
        } else {
            "best[ext=mp4]/best".to_owned()
        },
        ext: best_ext,
        size: top_size,
        audio_only: false,
    });

    if has_ffmpeg {
        for &tier in HEIGHT_TIERS {
            if let Some(video_size) = heights.get(&tier).copied() {
                let total =
                    video_size.map(|video| video.saturating_add(best_audio_size.unwrap_or(0)));
                out.push(MediaFormat {
                    label: format!("{tier}p MP4"),
                    selector: format!("bestvideo[height<={tier}]+bestaudio/best[height<={tier}]"),
                    ext: "mp4".to_owned(),
                    size: total,
                    audio_only: false,
                });
            }
        }
        out.push(MediaFormat {
            label: "Best quality (MKV)".to_owned(),
            selector: "bestvideo+bestaudio/best".to_owned(),
            ext: "mkv".to_owned(),
            size: top_size,
            audio_only: false,
        });
        for (label, ext) in [
            ("Audio only (M4A)", "m4a"),
            ("Audio only (MP3)", "mp3"),
            ("Audio only (Opus)", "opus"),
        ] {
            out.push(MediaFormat {
                label: label.to_owned(),
                selector: "bestaudio/best".to_owned(),
                ext: ext.to_owned(),
                size: best_audio_size,
                audio_only: true,
            });
        }
    } else {
        for &tier in HEIGHT_TIERS {
            if let Some(size) = heights.get(&tier).copied() {
                out.push(MediaFormat {
                    label: format!("{tier}p"),
                    selector: format!("best[height<={tier}]"),
                    ext: "mp4".to_owned(),
                    size,
                    audio_only: false,
                });
            }
        }
    }

    out
}

#[cfg(windows)]
fn no_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_console(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_yt_dlp_progress_lines() {
        assert_eq!(
            parse_progress_line("BLOODLUST_PROG|1048576|4194304|NA"),
            Some((1_048_576, Some(4_194_304)))
        );
        assert_eq!(
            parse_progress_line("BLOODLUST_PROG|512|NA|2048"),
            Some((512, Some(2048)))
        );
        assert_eq!(parse_progress_line("[download] 10.0%"), None);
    }

    #[test]
    fn sanitizes_windows_unsafe_titles() {
        assert_eq!(
            sanitize_title("Episode 01: A/B? <Test>* \"Final\"..."),
            "Episode 01 A B Test Final"
        );
        assert_eq!(sanitize_title("   ...   "), "video");
    }

    #[test]
    fn curates_formats_with_bundled_ffmpeg() {
        let info = RawInfo {
            title: Some("Sample".to_owned()),
            ext: Some("mp4".to_owned()),
            filesize: None,
            filesize_approx: None,
            formats: vec![
                RawFormat {
                    height: Some(1080),
                    vcodec: Some("avc1".to_owned()),
                    acodec: Some("none".to_owned()),
                    filesize: Some(10_000_000),
                    filesize_approx: None,
                    tbr: Some(3000.0),
                },
                RawFormat {
                    height: Some(720),
                    vcodec: Some("avc1".to_owned()),
                    acodec: Some("none".to_owned()),
                    filesize: Some(5_000_000),
                    filesize_approx: None,
                    tbr: Some(1500.0),
                },
                RawFormat {
                    height: None,
                    vcodec: Some("none".to_owned()),
                    acodec: Some("mp4a".to_owned()),
                    filesize: Some(1_000_000),
                    filesize_approx: None,
                    tbr: Some(128.0),
                },
            ],
        };
        let formats = build_formats(&info, true);
        let labels: Vec<&str> = formats.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "Best quality (MP4)",
                "1080p MP4",
                "720p MP4",
                "Best quality (MKV)",
                "Audio only (M4A)",
                "Audio only (MP3)",
                "Audio only (Opus)",
            ]
        );
        assert_eq!(formats.get(1).and_then(|f| f.size), Some(11_000_000));
    }
}
