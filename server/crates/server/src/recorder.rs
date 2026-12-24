//! Track recordings for the ffmpeg runner.
//! - **A file per track:** one ffmpeg copies the track's RTP (codecs kept)
//!   into Matroska, written as it goes (short clusters, flushed per
//!   packet), so a crash or a kill loses at most the last 0.2 s. When it
//!   ends, however it ends, the part is remuxed into the final `WebM` (with
//!   its duration and cues).
//! - **Media time 0:** the track's RTP passes through a relay here on its
//!   way to ffmpeg; the first packet's arrival is the file's time 0 (the
//!   file starts with that packet), the last one's gives its length.
//!   (ffmpeg's own progress ran 0.1–0.7 s ahead of real time.)
//! - **The store:** `recording.json` (replaced whole) and `data.jsonl`
//!   (appended), written in order by one task per recording.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use allez_engine::egress::{EgressHook, EgressProcess, EgressStore, ProcessEvent, SavedFile};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot, watch};

use crate::egress::{interrupt, last_words, Ffmpeg, FINISH_GRACE};
use crate::relay;

/// Data lines queued before the store drops them.
const DATA_QUEUE: usize = 8192;

/// The ffmpeg arguments for recording `sdp` into the Matroska `part`.
pub fn file_args(sdp: &str, part: &str) -> Vec<String> {
    [
        "-hide_banner", "-loglevel", "warning", "-nostats",
        "-protocol_whitelist", "file,udp,rtp", "-i", sdp,
        "-map", "0", "-c", "copy",
        // Written as it goes: each packet flushed, a cluster at most every 0.2 s.
        "-flush_packets", "1", "-cluster_time_limit", "200",
        "-f", "matroska", "-y", part,
    ]
    .map(String::from)
    .to_vec()
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The names a recording file `name` (`x.webm`) uses while it records.
fn stem(name: &str) -> &str {
    name.strip_suffix(".webm").unwrap_or(name)
}

/// Record one track into `dir/name`.
pub fn start(ffmpeg: &Path, dir: PathBuf, name: &str, sdp: &str, events: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let (streams, sdp) = relay::plan(sdp).ok_or("recording: the SDP has no stream")?;
    let events: Arc<EgressHook> = Arc::new(events);
    let (relays, arrivals) = relay::start(&streams, false, &events)?;
    let stem = stem(name).to_owned();
    let (sdp_file, log_file, part) = (format!("{stem}.sdp"), format!("{stem}.log"), format!("{stem}.part.mkv"));
    std::fs::write(dir.join(&sdp_file), sdp).map_err(|e| format!("write sdp: {e}"))?;
    let child = spawn(ffmpeg, &dir, &file_args(&sdp_file, &part), &log_file)?;
    let (stop, stopped) = oneshot::channel::<bool>();
    let (ffmpeg, name) = (ffmpeg.to_owned(), name.to_owned());
    tokio::spawn(async move {
        supervise(child, stopped, &dir.join(&log_file), &name, &events).await;
        drop(relays);
        let saved = finalize(&ffmpeg, &dir, &part, &name, arrivals.media_ms()).await;
        tracing::info!(file = %name, ?saved, "recording file saved");
        events(ProcessEvent::Saved(saved));
    });
    Ok(Box::new(Ffmpeg { stop: Some(stop) }))
}

/// Start ffmpeg in `dir` with `args`, logging to `log`.
pub fn spawn(ffmpeg: &Path, dir: &Path, args: &[String], log: &str) -> Result<tokio::process::Child, String> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(log)).map_err(|e| format!("open log: {e}"))?;
    let child = Command::new(ffmpeg)
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log))
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("start ffmpeg: {e}"))?;
    crate::leftovers::note(dir, child.id(), ffmpeg, args);
    Ok(child)
}

/// Wait for ffmpeg to end: by itself (reported as `Exited`), finished
/// (`true`: SIGINT, then a kill after the grace) or dropped (killed).
pub async fn supervise(mut child: tokio::process::Child, stopped: oneshot::Receiver<bool>, log: &Path, name: &str, events: &EgressHook) {
    let exited = tokio::select! {
        status = child.wait() => Some(status.ok().and_then(|s| s.code())),
        finish = stopped => {
            let finished = finish == Ok(true) && interrupt(&child).await && tokio::time::timeout(FINISH_GRACE, child.wait()).await.is_ok();
            if !finished {
                let _ = child.kill().await;
            }
            None
        }
    };
    if let Some(code) = exited {
        let detail = last_words(log, None);
        tracing::warn!(file = %name, ?code, last = %detail, "egress ffmpeg exited");
        events(ProcessEvent::Exited { code, detail });
    }
}

/// The part into the final `WebM`, given how long media came for (`None`:
/// none came, so there is no file).
pub async fn finalize(ffmpeg: &Path, dir: &Path, part: &str, name: &str, media: Option<u64>) -> Option<SavedFile> {
    let (part, out) = (dir.join(part), dir.join(name));
    let Some(duration_ms) = media.filter(|_| part.exists()) else {
        let _ = tokio::fs::remove_file(&part).await;
        return None;
    };
    let remuxed = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(&part)
        .args(["-map", "0", "-c", "copy"])
        .arg(&out)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success());
    if remuxed {
        let _ = tokio::fs::remove_file(&part).await;
    } else {
        // WebM is Matroska: the part plays as it is, without seeking.
        tracing::warn!(file = %name, "recording: remux failed; keeping the part as written");
        let _ = tokio::fs::rename(&part, &out).await;
    }
    let bytes = tokio::fs::metadata(&out).await.map_or(0, |m| m.len());
    Some(SavedFile { bytes, duration_ms })
}

/// A recording's `recording.json` and `data.jsonl`.
#[derive(Debug)]
pub struct FileStore {
    data: mpsc::Sender<String>,
    manifest: watch::Sender<String>,
}

impl EgressStore for FileStore {
    fn data(&self, line: String) -> bool {
        self.data.try_send(line).is_ok()
    }

    fn manifest(&self, json: String) {
        self.manifest.send_replace(json);
    }
}

/// The store for a recording in `dir`. Its task ends (all written) once
/// the store is dropped.
pub fn store(dir: PathBuf) -> Result<FileStore, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let (data, mut lines) = mpsc::channel::<String>(DATA_QUEUE);
    let (manifest, mut snapshots) = watch::channel(String::new());
    tokio::spawn(async move {
        let mut out: Option<tokio::io::BufWriter<tokio::fs::File>> = None;
        let (mut data_open, mut manifest_open) = (true, true);
        while data_open || manifest_open {
            tokio::select! {
                line = lines.recv(), if data_open => match line {
                    Some(line) => {
                        if out.is_none() {
                            match tokio::fs::OpenOptions::new().create(true).append(true).open(dir.join("data.jsonl")).await {
                                Ok(f) => out = Some(tokio::io::BufWriter::new(f)),
                                Err(e) => tracing::warn!(error = %e, "recording: open data.jsonl"),
                            }
                        }
                        if let Some(w) = out.as_mut() {
                            let _ = w.write_all(line.as_bytes()).await;
                            let _ = w.write_all(b"\n").await;
                            if lines.is_empty() {
                                let _ = w.flush().await;
                            }
                        }
                    }
                    None => data_open = false,
                },
                changed = snapshots.changed(), if manifest_open => match changed {
                    Ok(()) => {
                        let json = snapshots.borrow_and_update().clone();
                        write_manifest(&dir, &json).await;
                    }
                    Err(_) => manifest_open = false,
                },
            }
        }
        if let Some(mut w) = out {
            let _ = w.flush().await;
        }
    });
    Ok(FileStore { data, manifest })
}

/// Replace `recording.json` whole (write, then rename).
async fn write_manifest(dir: &Path, json: &str) {
    let tmp = dir.join("recording.json.tmp");
    if tokio::fs::write(&tmp, json).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, dir.join("recording.json")).await;
    }
}

/// A file the recordings route may serve.
pub fn downloadable(name: &str) -> bool {
    let safe = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) && !name.starts_with('.');
    safe && !name.contains(".part.") && Path::new(name).extension().is_some_and(|e| e == "webm" || e == "mp4" || e == "jsonl" || e == "json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_by_copy_into_crash_safe_matroska() {
        let args = file_args("camera-t1.sdp", "camera-t1.part.mkv").join(" ");
        assert!(args.contains("-i camera-t1.sdp -map 0 -c copy"));
        assert!(args.contains("-flush_packets 1 -cluster_time_limit 200") && args.ends_with("-f matroska -y camera-t1.part.mkv"));
        assert_eq!(stem("camera-t1-2.webm"), "camera-t1-2");
    }

    #[test]
    fn only_finished_recordings_are_downloadable() {
        for ok in ["camera-abc.webm", "microphone-abc-2.webm", "composite.mp4", "data.jsonl", "recording.json"] {
            assert!(downloadable(ok), "{ok}");
        }
        for bad in ["camera-abc.part.mkv", "camera-abc.sdp", "camera-abc.log", "../x.webm", ".webm", "a/b.json", "recording.json.tmp", "index.m3u8", "composite-1.mkv"] {
            assert!(!downloadable(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn store_writes_lines_in_order_and_the_last_manifest() {
        let dir = std::env::temp_dir().join(format!("allez-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = store(dir.clone()).unwrap();
        for n in 0..3 {
            assert!(store.data(format!("{{\"n\":{n}}}")));
        }
        store.manifest("{\"status\":\"active\"}".into());
        store.manifest("{\"status\":\"complete\"}".into());
        drop(store);
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            if std::fs::read_to_string(dir.join("recording.json")).is_ok_and(|m| m.contains("complete")) && std::fs::read_to_string(dir.join("data.jsonl")).is_ok_and(|d| d.lines().count() == 3) {
                break;
            }
        }
        assert_eq!(std::fs::read_to_string(dir.join("data.jsonl")).unwrap(), "{\"n\":0}\n{\"n\":1}\n{\"n\":2}\n");
        assert_eq!(std::fs::read_to_string(dir.join("recording.json")).unwrap(), "{\"status\":\"complete\"}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
