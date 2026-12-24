//! Recordings a server left unfinished: it was stopped or died, or a file
//! took longer than its room waits. Parts are written so that they can be
//! read whatever happens, so what was recorded is still there; this
//! makes the final files of it.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use allez_protocol as wire;

use crate::{compositor, recorder};

/// What `recording.json` says about one that was cut off.
pub const CUT_OFF: &str = "the media server stopped while this was being recorded";

/// The parts in a recording's folder that aren't in a final file yet.
pub fn parts(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut parts: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "mkv")).collect();
    // `composite-10` comes after `composite-9`.
    parts.sort_by_key(|p| (p.to_string_lossy().len(), p.clone()));
    parts
}

/// When anything in the folder last changed.
pub fn changed(dir: &Path) -> SystemTime {
    let Ok(entries) = std::fs::read_dir(dir) else { return UNIX_EPOCH };
    entries.filter_map(|e| e.ok()?.metadata().ok()?.modified().ok()).max().unwrap_or(UNIX_EPOCH)
}

/// Finish what's unfinished in `dir`, and say so in `egress`.
pub async fn finish(ffmpeg: &Path, dir: &Path, egress: &mut wire::Egress) {
    let left = parts(dir);
    let last = changed(dir);
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for part in left.iter().map(|p| name(p)).filter(|p| p.ends_with(".part.mkv")) {
        let file = part.replace(".part.mkv", ".webm");
        let length = compositor::length(ffmpeg, &dir.join(&part)).await;
        let saved = recorder::finalize(ffmpeg, dir, &part, &file, length).await;
        note(egress, &file, wire::EgressFileKind::Track, saved);
    }
    let composite: Vec<String> = left.iter().map(|p| name(p)).filter(|p| p.starts_with("composite-")).collect();
    if !composite.is_empty() {
        let mut whole = Vec::new();
        let mut duration_ms = 0;
        for part in composite {
            // One the server had only just begun may hold nothing.
            match compositor::length(ffmpeg, &dir.join(&part)).await {
                Some(length) => {
                    duration_ms += length;
                    whole.push(part);
                }
                None => {
                    let _ = tokio::fs::remove_file(dir.join(&part)).await;
                }
            }
        }
        let saved = if whole.is_empty() { None } else { compositor::joined(ffmpeg, dir, &whole, "composite.mp4", duration_ms).await };
        note(egress, "composite.mp4", wire::EgressFileKind::Mp4, saved);
    }
    if !matches!(egress.status, wire::EgressStatus::Complete | wire::EgressStatus::Failed) {
        egress.status = wire::EgressStatus::Complete;
        egress.error.get_or_insert_with(|| CUT_OFF.into());
        let at = last.duration_since(UNIX_EPOCH).ok().and_then(|d| i64::try_from(d.as_millis()).ok()).unwrap_or(egress.started_at);
        egress.ended_at = Some(at);
    }
}

/// `file` came out as `saved`; `None`: there was nothing in it.
fn note(egress: &mut wire::Egress, file: &str, kind: wire::EgressFileKind, saved: Option<allez_engine::egress::SavedFile>) {
    let files = egress.files.get_or_insert_with(Vec::new);
    let at = files.iter().position(|f| name_of(f) == file);
    let Some(saved) = saved else {
        if let Some(at) = at {
            files.remove(at);
        }
        return;
    };
    let at = at.unwrap_or_else(|| {
        files.push(wire::EgressFile { url: file.into(), kind, track_id: None, user_id: None, source: None, started_at: None, ended_at: None, duration_ms: None, bytes: None });
        files.len() - 1
    });
    files[at].duration_ms = i64::try_from(saved.duration_ms).ok();
    files[at].bytes = i64::try_from(saved.bytes).ok();
}

/// A file's name: the end of its download address.
pub fn name_of(file: &wire::EgressFile) -> &str {
    file.url.rsplit('/').next().unwrap_or_default()
}
