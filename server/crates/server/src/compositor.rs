//! Composite egress for the ffmpeg runner: every tapped
//! camera as a tile of a grid on a fixed canvas, every microphone mixed,
//! encoded to H.264 + AAC.
//! - **Inputs never stall:** each stream passes through a gap-filling relay
//!   (`relay`, `gapfill`). ffmpeg's grid and mixer would otherwise wait
//!   forever on a paused camera or a muted microphone.
//! - **Parts:** the graph is fixed, so the room restarts ffmpeg when
//!   someone joins or leaves. Each run writes a crash-safe Matroska part;
//!   at the end the parts are joined into `composite.mp4`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use allez_engine::egress::{EgressHook, EgressProcess, EgressTarget, ProcessEvent, SavedFile};
use allez_engine::layout::Tile;
use tokio::sync::oneshot;

use crate::egress::Ffmpeg;
use crate::gapfill::Media;
use crate::recorder::{spawn, supervise};
use crate::relay;

/// Frames per second of the composite.
const FPS: u32 = 25;

/// The ffmpeg arguments for a composite of the `sdp`'s videos at `tiles`
/// (in order, later on top) and its `audios` microphones into the
/// Matroska `part`.
#[must_use]
pub fn composite_args(sdp: &str, part: &str, tiles: &[Tile], audios: usize, width: u16, height: u16, live: Option<u16>) -> Vec<String> {
    let videos = tiles.len();
    let mut graph = format!("color=c=black:s={width}x{height}:r={FPS}");
    // Each tile's area in dark grey under its video, so letterboxed tiles
    // keep their edges (the Studio's stage draws the same).
    if tiles.len() > 1 {
        for &(x, y, w, h) in tiles {
            let _ = write!(graph, ",drawbox=x={x}:y={y}:w={w}:h={h}:color=0x111111:t=fill");
        }
    }
    // With no camera nothing paces the canvas: hold it to real time.
    graph.push_str(if videos == 0 { ",realtime[v]" } else { "[bg]" });
    for (i, &(x, y, w, h)) in tiles.iter().enumerate() {
        // Sized and centred per frame: a part often starts before a
        // keyframe tells ffmpeg the real size, and simulcast layers and
        // rotations change it, while the graph is never rebuilt.
        let _ = write!(graph, ";[0:v:{i}]scale={w}:{h}:force_original_aspect_ratio=decrease:eval=frame,setsar=1[t{i}]");
        let from = if i == 0 { "bg".to_owned() } else { format!("o{}", i - 1) };
        let to = if i + 1 == videos { "v".to_owned() } else { format!("o{i}") };
        let _ = write!(graph, ";[{from}][t{i}]overlay=x='{x}+({w}-w)/2':y='{y}+({h}-h)/2':eval=frame:eof_action=pass:repeatlast=1[{to}]");
    }
    // Audio is stamped on arrival (wallclock), so packets jitter by
    // milliseconds: each input is resampled onto a continuous clock
    // (`async` fills gaps and trims overlaps), or the encoder gets
    // overlapping or repeated timestamps, heard as clicks.
    match audios {
        0 => graph.push_str(";anullsrc=r=48000:cl=stereo[a]"),
        1 => graph.push_str(";[0:a:0]aresample=48000:async=1000,aformat=channel_layouts=stereo[a]"),
        n => {
            for i in 0..n {
                let _ = write!(graph, ";[0:a:{i}]aresample=48000:async=1000[m{i}]");
            }
            graph.push(';');
            for i in 0..n {
                let _ = write!(graph, "[m{i}]");
            }
            let _ = write!(graph, "amix=inputs={n}:duration=longest:dropout_transition=0:normalize=0[a]");
        }
    }
    // Timestamps by arrival: with RTP time, a camera starting up (layers
    // switching in) lost 5 s of a 28 s composite; a track recording of the
    // same camera kept all of it. Inputs never stall (gap filler) and the
    // encode runs far above real time, so arrival is when ffmpeg reads.
    let mut args: Vec<String> =
        ["-hide_banner", "-loglevel", "warning", "-nostats", "-analyzeduration", "1000000", "-reinit_filter", "0", "-use_wallclock_as_timestamps", "1", "-protocol_whitelist", "file,udp,rtp", "-i", sdp].map(String::from).to_vec();
    args.extend(["-filter_complex".to_owned(), graph, "-map".to_owned(), "[v]".to_owned(), "-map".to_owned(), "[a]".to_owned()]);
    args.extend(
        [
            "-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "main", "-pix_fmt", "yuv420p", "-r", "25",
            "-force_key_frames", "expr:gte(t,n_forced*2)", "-sc_threshold", "0",
            "-b:v", "2500k", "-maxrate", "3000k", "-bufsize", "5000k",
            "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2",
        ]
        .map(String::from),
    );
    match live {
        // A composed restream: to the pusher, headers on every keyframe so
        // it can pick up after a restart.
        Some(udp) => args.extend(["-x264-params".to_owned(), "repeat-headers=1".to_owned(), "-f".to_owned(), "mpegts".to_owned(), format!("udp://127.0.0.1:{udp}?pkt_size=1316")]),
        None => args.extend(["-flush_packets", "1", "-cluster_time_limit", "200", "-f", "matroska", "-y", part].map(String::from)),
    }
    args
}

/// Composite `sdp` into the part `dir/name` on a `width`×`height` canvas.
pub fn start(ffmpeg: &Path, dir: PathBuf, sdp: &str, target: &EgressTarget, events: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
    let EgressTarget::Composite { name, width, height, tiles, live } = target else { return Err("composite: not a composite target".into()) };
    let (name, width, height, live) = (name.as_str(), *width, *height, *live);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let (streams, sdp) = relay::plan(sdp).ok_or("composite: the SDP has no stream")?;
    let videos = streams.iter().filter(|s| s.media == Some(Media::Vp8)).count();
    let audios = streams.iter().filter(|s| s.media == Some(Media::Opus)).count();
    if videos + audios != streams.len() {
        return Err("composite: only VP8 and Opus can be filled".into());
    }
    if tiles.len() != videos {
        return Err(format!("composite: {videos} videos but {} tiles", tiles.len()));
    }
    let events: Arc<EgressHook> = Arc::new(events);
    let (relays, arrivals) = relay::start(&streams, true, &events)?;
    let stem = name.strip_suffix(".mkv").unwrap_or(name).to_owned();
    let (sdp_file, log_file) = (format!("{stem}.sdp"), format!("{stem}.log"));
    std::fs::write(dir.join(&sdp_file), sdp).map_err(|e| format!("write sdp: {e}"))?;
    let child = spawn(ffmpeg, &dir, &composite_args(&sdp_file, name, tiles, audios, width, height, live), &log_file)?;
    let (stop, stopped) = oneshot::channel::<bool>();
    let (ffmpeg, name) = (ffmpeg.to_owned(), name.to_owned());
    tokio::spawn(async move {
        supervise(child, stopped, &dir.join(&log_file), &name, &events).await;
        drop(relays);
        let part = dir.join(&name);
        let bytes = tokio::fs::metadata(&part).await.map_or(0, |m| m.len());
        // The part's own length: the relay's span includes ffmpeg's start
        // and whatever a kill cut off, and the join needs the real offsets.
        let saved = match arrivals.media_ms() {
            Some(ran) if bytes > 0 => measured(&ffmpeg, &part, ran).await,
            _ => None,
        };
        if saved.is_none() {
            let _ = tokio::fs::remove_file(&part).await;
        }
        tracing::info!(file = %name, ?saved, "composite part saved");
        events(ProcessEvent::Saved(saved));
    });
    Ok(Box::new(Ffmpeg { stop: Some(stop) }))
}

/// A part may measure this much more than it ran: a frame, and rounding.
const OVER_MS: u64 = 200;

/// The finished `part` as it is on disk, no longer than the `ran` ms its
/// inputs flowed. ffmpeg stopped before it saw a camera's first frame (a
/// microphone came right after the camera) first writes black and silence
/// as fast as it can: 24 s in a part that ran for 0.6 s.
async fn measured(ffmpeg: &Path, part: &Path, ran: u64) -> Option<SavedFile> {
    let mut duration_ms = length(ffmpeg, part).await?;
    if duration_ms > ran + OVER_MS {
        if cut(ffmpeg, part, ran).await {
            tracing::info!(part = %part.display(), written = duration_ms, ran, "composite part cut to how long it ran");
            duration_ms = length(ffmpeg, part).await?;
        } else {
            tracing::warn!(part = %part.display(), written = duration_ms, ran, "composite part is too long, and cutting it failed");
        }
    }
    let bytes = tokio::fs::metadata(part).await.map_or(0, |m| m.len());
    Some(SavedFile { bytes, duration_ms })
}

/// Keep the first `ms` of `file` (copied, not encoded again).
async fn cut(ffmpeg: &Path, file: &Path, ms: u64) -> bool {
    // Not `.mkv`: `salvage` takes those for parts.
    let short = file.with_extension("cut");
    let done = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
        .arg(file)
        .args(["-map", "0", "-c", "copy", "-t", &format!("{ms}ms"), "-f", "matroska"])
        .arg(&short)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success())
        && tokio::fs::rename(&short, file).await.is_ok();
    if !done {
        let _ = tokio::fs::remove_file(&short).await;
    }
    done
}

/// How long a media file plays (ms): ffmpeg reads it through (copy, no
/// decode) and reports the time it reached.
pub async fn length(ffmpeg: &Path, file: &Path) -> Option<u64> {
    let out = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-stats", "-i"])
        .arg(file)
        .args(["-map", "0", "-c", "copy", "-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .ok()?;
    stats_time(&String::from_utf8_lossy(&out.stderr))
}

/// The last `time=HH:MM:SS.cc` of ffmpeg's stats, in ms.
fn stats_time(stats: &str) -> Option<u64> {
    let at = stats.rfind("time=")? + 5;
    let mut parts = stats[at..].split_whitespace().next()?.split(':');
    let (h, m, s): (u64, u64, f64) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (s * 1000.0).round() as u64;
    Some((h * 3600 + m * 60) * 1000 + ms)
}

/// Join `parts` (in order) into `dir/name`, then report it `Saved` (with
/// `duration_ms`, the parts' sum). On failure the parts are kept and
/// `Saved(None)` is reported.
pub fn join(ffmpeg: &Path, dir: PathBuf, parts: Vec<String>, name: String, duration_ms: u64, events: EgressHook) {
    let ffmpeg = ffmpeg.to_owned();
    tokio::spawn(async move { events(ProcessEvent::Saved(joined(&ffmpeg, &dir, &parts, &name, duration_ms).await)) });
}

/// `parts` as one file, and the parts gone; `None` (and they stay) if that failed.
pub async fn joined(ffmpeg: &Path, dir: &Path, parts: &[String], name: &str, duration_ms: u64) -> Option<SavedFile> {
    let list = parts.iter().fold(String::new(), |mut list, p| {
        let _ = writeln!(list, "file '{p}'");
        list
    });
    let list_file = dir.join(format!("{name}.parts.txt"));
    let mut joined = tokio::fs::write(&list_file, list).await.is_ok();
    if joined {
        joined = tokio::process::Command::new(ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-f", "concat", "-safe", "0", "-i"])
            .arg(&list_file)
            .args(["-c", "copy", "-movflags", "+faststart"])
            .arg(dir.join(name))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
    }
    let _ = tokio::fs::remove_file(&list_file).await;
    if !joined {
        tracing::warn!(file = %name, ?parts, "composite: joining the parts failed; they are kept");
        return None;
    }
    for p in parts {
        let _ = tokio::fs::remove_file(dir.join(p)).await;
    }
    let bytes = tokio::fs::metadata(dir.join(name)).await.map_or(0, |m| m.len());
    Some(SavedFile { bytes, duration_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_length_from_ffmpeg_stats() {
        assert_eq!(stats_time("frame=  10 time=00:00:01.50 bitrate=N/A\rframe=  99 time=00:01:02.04 bitrate=N/A speed=99x"), Some(62_040));
        assert_eq!(stats_time("no stats"), None);
    }

    #[tokio::test]
    async fn a_part_is_never_longer_than_it_ran() {
        let dir = std::env::temp_dir().join(format!("allez-part-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ffmpeg, part) = (Path::new("ffmpeg"), dir.join("composite-1.mkv"));
        let made = std::process::Command::new(ffmpeg)
            .args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=black:s=320x180:r=25:d=20", "-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo:d=20"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-c:a", "aac", "-f", "matroska"])
            .arg(&part)
            .status()
            .unwrap();
        assert!(made.success());
        let bytes = std::fs::metadata(&part).unwrap().len();
        // As long as it ran, give or take: left as it is.
        let whole = measured(ffmpeg, &part, 19_900).await.unwrap();
        assert_eq!(whole.bytes, bytes);
        assert!((19_900..=20_100).contains(&whole.duration_ms), "{whole:?}");
        // Ran for 0.6 s: only that is kept, and it still joins.
        let short = measured(ffmpeg, &part, 600).await.unwrap();
        assert!((560..=660).contains(&short.duration_ms) && short.bytes < bytes, "{short:?}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left over");
        std::fs::copy(&part, dir.join("composite-2.mkv")).unwrap();
        joined(ffmpeg, &dir, &["composite-1.mkv".into(), "composite-2.mkv".into()], "composite.mp4", 1_200).await.unwrap();
        let both = length(ffmpeg, &dir.join("composite.mp4")).await.unwrap();
        assert!((1_100..=1_350).contains(&both), "{both}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tiles_cameras_and_mixes_microphones() {
        let grid = allez_engine::layout::grid;
        let two = composite_args("c.sdp", "composite-1.mkv", &grid(2, 1280, 720), 2, 1280, 720, None).join(" ");
        assert!(two.contains("[0:v:1]scale=610:342:force_original_aspect_ratio=decrease:eval=frame,setsar=1[t1]"), "{two}");
        assert!(two.contains("[bg][t0]overlay=x='20+(610-w)/2':y='188+(342-h)/2':eval=frame:eof_action=pass:repeatlast=1[o0]"));
        assert!(two.contains("[o0][t1]overlay=x='650+(610-w)/2':y='188+(342-h)/2':eval=frame:eof_action=pass:repeatlast=1[v]"));
        assert!(two.contains("color=c=black:s=1280x720:r=25,drawbox=x=20:y=188:w=610:h=342:color=0x111111:t=fill,drawbox=x=650"), "{two}");
        assert!(two.contains(";[0:a:0]aresample=48000:async=1000[m0];[0:a:1]aresample=48000:async=1000[m1];[m0][m1]amix=inputs=2:duration=longest:dropout_transition=0:normalize=0[a]"), "{two}");
        assert!(two.ends_with("-cluster_time_limit 200 -f matroska -y composite-1.mkv"));
        assert!(two.contains("-use_wallclock_as_timestamps 1 -protocol_whitelist file,udp,rtp -i c.sdp"));
        let voices = composite_args("c.sdp", "p.mkv", &[], 1, 1280, 720, None).join(" ");
        assert!(voices.contains("r=25,realtime[v]") && voices.contains("[0:a:0]aresample=48000:async=1000,aformat"), "{voices}");
        let silent = composite_args("c.sdp", "p.mkv", &grid(1, 1280, 720), 0, 1280, 720, None).join(" ");
        assert!(silent.contains("anullsrc=r=48000:cl=stereo[a]") && silent.contains("[bg][t0]overlay=x='0+(1280-w)/2':y='0+(720-h)/2':eval=frame:eof_action=pass:repeatlast=1[v]"));
        let live = composite_args("c.sdp", "live-1", &grid(1, 1280, 720), 1, 1280, 720, Some(51000)).join(" ");
        assert!(live.ends_with("-x264-params repeat-headers=1 -f mpegts udp://127.0.0.1:51000?pkt_size=1316") && !live.contains("matroska"), "{live}");
    }
}
