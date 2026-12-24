//! The ffmpeg egress runner: one child process per output,
//! reading the room's tapped RTP (SDP on loopback) and writing live HLS to
//! `<dir>/<egress_id>/` or pushing RTMP; track recordings are in
//! `recorder`. Dropping a process kills ffmpeg; an ffmpeg that exits by
//! itself is reported so the room can restart it.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::buckets::Buckets;
use allez_engine::egress::{redact, EgressHook, EgressJob, EgressProcess, EgressRunner, EgressStore, EgressTarget, ProcessEvent};
use tokio::process::Command;
use tokio::sync::oneshot;

/// Runs ffmpeg for egress outputs.
#[derive(Debug, Clone)]
pub struct FfmpegRunner {
    ffmpeg: PathBuf,
    dir: PathBuf,
    /// Where finished recordings go; without it they stay in `dir`.
    pub buckets: crate::buckets::Buckets,
    /// HLS outputs' real times and data.
    pub playlists: crate::hls::Playlists,
}

impl FfmpegRunner {
    /// `ALLEZ_FFMPEG` (default `ffmpeg` on `PATH`) writing under `dir`.
    /// `None` (egress off) when ffmpeg can't be run.
    pub fn find(dir: PathBuf) -> Option<Self> {
        let ffmpeg = std::env::var_os("ALLEZ_FFMPEG").map_or_else(|| PathBuf::from("ffmpeg"), PathBuf::from);
        let ok = std::process::Command::new(&ffmpeg).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if !ok {
            tracing::warn!(ffmpeg = %ffmpeg.display(), "egress off: ffmpeg not found (set ALLEZ_FFMPEG)");
            return None;
        }
        crate::leftovers::end(&dir);
        tracing::info!(ffmpeg = %ffmpeg.display(), dir = %dir.display(), "egress on");
        Some(Self { ffmpeg, dir, buckets: Buckets::default(), playlists: crate::hls::Playlists::default() })
    }

    #[cfg(test)]
    pub fn new(ffmpeg: PathBuf, dir: PathBuf) -> Self {
        Self { ffmpeg, dir, buckets: Buckets::default(), playlists: crate::hls::Playlists::default() }
    }

    /// Where every output's folder is.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn ffmpeg(&self) -> &Path {
        &self.ffmpeg
    }

    /// Where `egress_id`'s files are.
    pub fn output_dir(&self, egress_id: &str) -> PathBuf {
        self.dir.join(egress_id)
    }
}

/// An egress folder's owner file: downloads check it.
pub const OWNER_FILE: &str = ".owner.json";

/// Create `dir` and record whose it is: `{"project", "room"}`.
fn own(dir: &std::path::Path, job: &EgressJob) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let owner = serde_json::json!({ "project": job.project, "room": job.room_id });
    std::fs::write(dir.join(OWNER_FILE), owner.to_string()).map_err(|e| format!("write owner: {e}"))
}

/// Whether `project`'s room `room` owns the egress folder `dir`. A folder
/// from before owners were recorded belongs to the default project.
pub fn owned_by(dir: &std::path::Path, project: &str, room: &str) -> bool {
    match std::fs::read(dir.join(OWNER_FILE)) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes).is_ok_and(|o| o["project"] == project && o["room"] == room),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => project == allez_domain::ProjectId::DEFAULT,
        Err(_) => false,
    }
}

/// The ffmpeg arguments for `job`, run in its output directory: decode
/// the tapped RTP, encode H.264 + AAC, then write live HLS or push FLV
/// over RTMP.
pub fn ffmpeg_args(job: &EgressJob) -> Vec<String> {
    let rtmp = matches!(job.target, EgressTarget::Rtmp(_));
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-protocol_whitelist", "file,udp,rtp", "-i", "input.sdp"].map(String::from).to_vec();
    // RTMP ingests expect audio: silence when the host has no microphone.
    let silence = rtmp && !job.audio;
    if silence {
        args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"].map(String::from));
    }
    args.extend(["-map", "0:v:0"].map(String::from));
    if job.audio {
        args.extend(["-map", "0:a:0"].map(String::from));
    } else if silence {
        args.extend(["-map", "1:a:0", "-shortest"].map(String::from));
    }
    // A fixed 1280×720 canvas: the source may switch sizes (simulcast,
    // rotation) and the encoder can't.
    args.extend(
        [
            "-vf", "scale=w=1280:h=720:force_original_aspect_ratio=decrease:force_divisible_by=2,pad=1280:720:(ow-iw)/2:(oh-ih)/2",
            "-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "main", "-pix_fmt", "yuv420p",
            // A keyframe every 2 s of time, not frames: phone cameras
            // vary their frame rate; HLS segments cut on keyframes and
            // RTMP ingests want a steady GOP.
            "-force_key_frames", "expr:gte(t,n_forced*2)", "-sc_threshold", "0",
            "-b:v", "2500k", "-maxrate", "3000k", "-bufsize", "5000k",
        ]
        .map(String::from),
    );
    if job.audio || silence {
        args.extend(["-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2"].map(String::from));
    } else {
        args.push("-an".into());
    }
    match &job.target {
        EgressTarget::Hls => {
            let flags = if job.restart == 0 { "delete_segments+independent_segments" } else { "delete_segments+independent_segments+append_list+discont_start" };
            args.extend(["-f", "hls", "-hls_time", "2", "-hls_list_size", "6", "-hls_flags", flags, "-hls_segment_filename", "seg_%05d.ts", "index.m3u8"].map(String::from));
        }
        EgressTarget::Rtmp(url) => args.extend(["-f".into(), "flv".into(), "-flvflags".into(), "no_duration_filesize".into(), url.clone()]),
        // Run by `recorder`, `compositor` and `push`, never through here.
        EgressTarget::File(_) | EgressTarget::Composite { .. } | EgressTarget::Push { .. } => {}
    }
    args
}

/// The last non-empty line of an ffmpeg log, the stream key redacted.
pub fn last_words(log: &Path, target: Option<&EgressTarget>) -> String {
    let log = std::fs::read_to_string(log).unwrap_or_default();
    let line = log.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_owned();
    match target {
        Some(EgressTarget::Rtmp(url) | EgressTarget::Push { url, .. }) => line.replace(url.as_str(), &redact(url)),
        _ => line,
    }
}

/// A running ffmpeg; dropping it kills it.
#[derive(Debug)]
pub struct Ffmpeg {
    /// `true`: finish; dropped: kill.
    pub stop: Option<oneshot::Sender<bool>>,
}

impl EgressProcess for Ffmpeg {
    /// SIGINT: ffmpeg stops reading (even while waiting for input),
    /// writes its last segment and ends the playlist.
    fn finish(mut self: Box<Self>) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(true);
        }
    }
}

/// How long a finishing ffmpeg gets before it is killed.
pub const FINISH_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

impl EgressRunner for FfmpegRunner {
    fn may_record(&self, project: &str) -> Result<(), String> {
        if self.buckets.missing(project) {
            return Err("this project has no bucket for its recordings: connect one in its settings, then start again".into());
        }
        Ok(())
    }

    fn start(&self, job: &EgressJob, events: EgressHook) -> Result<Box<dyn EgressProcess>, String> {
        let dir = self.output_dir(&job.egress_id);
        match &job.target {
            EgressTarget::File(name) => {
                own(&dir, job)?;
                return crate::recorder::start(&self.ffmpeg, dir, name, &job.sdp, events);
            }
            EgressTarget::Composite { .. } => {
                own(&dir, job)?;
                return crate::compositor::start(&self.ffmpeg, dir, &job.sdp, &job.target, events);
            }
            EgressTarget::Hls | EgressTarget::Rtmp(_) | EgressTarget::Push { .. } => {}
        }
        // A pusher shares its composite's directory: never clear it.
        let push = if let EgressTarget::Push { port, url } = &job.target { Some(crate::push::args(*port, url)) } else { None };
        if job.restart == 0 && push.is_none() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        own(&dir, job)?;
        // HLS goes through a relay, which times it (`hls`).
        let mut sdp = std::borrow::Cow::from(&job.sdp);
        let mut relays = None;
        if job.target == EgressTarget::Hls {
            let (streams, moved) = crate::relay::plan(&job.sdp).ok_or("hls: the SDP has no stream")?;
            let (held, arrivals) = crate::relay::start(&streams, false, &std::sync::Arc::new(Box::new(|_| {}) as EgressHook))?;
            self.playlists.run(&job.egress_id, job.audio, arrivals, crate::recorder::now_ms());
            sdp = moved.into();
            relays = Some(held);
        }
        if push.is_none() {
            std::fs::write(dir.join("input.sdp"), &*sdp).map_err(|e| format!("write sdp: {e}"))?;
        }
        let log_name = if push.is_some() { "push.log" } else { "ffmpeg.log" };
        let mut child = crate::recorder::spawn(&self.ffmpeg, &dir, &push.unwrap_or_else(|| ffmpeg_args(job)), log_name)?;
        let (stop, stopped) = oneshot::channel::<bool>();
        let id = job.egress_id.clone();
        let target = job.target.clone();
        tokio::spawn(async move {
            // For as long as ffmpeg runs.
            let _relays = relays;
            tokio::select! {
                status = child.wait() => {
                    let code = status.ok().and_then(|s| s.code());
                    let words = last_words(&dir.join(log_name), Some(&target));
                    tracing::warn!(egress = %id, ?code, last = %words, "ffmpeg exited");
                    events(ProcessEvent::Exited { code, detail: words });
                }
                // `true`: finish gracefully; dropped (`Err`): kill at once.
                finish = stopped => {
                    if finish == Ok(true) && interrupt(&child).await && tokio::time::timeout(FINISH_GRACE, child.wait()).await.is_ok() {
                        return;
                    }
                    let _ = child.kill().await;
                }
            }
        });
        Ok(Box::new(Ffmpeg { stop: Some(stop) }))
    }

    fn hls_sample(&self, egress_id: &str, ts: u64, topic: &str, user_id: &str, json: String) {
        self.playlists.sample(egress_id, ts, topic, user_id, json);
    }

    fn playback_url(&self, egress_id: &str) -> Option<String> {
        Some(format!("/hls/{egress_id}/index.m3u8"))
    }

    fn store(&self, egress_id: &str) -> Result<Box<dyn EgressStore>, String> {
        Ok(Box::new(crate::recorder::store(self.output_dir(egress_id))?))
    }

    fn join(&self, egress_id: &str, parts: Vec<String>, name: String, duration_ms: u64, events: EgressHook) {
        crate::compositor::join(&self.ffmpeg, self.output_dir(egress_id), parts, name, duration_ms, events);
    }
}

/// Ask ffmpeg to finish (SIGINT, through `kill`: no unsafe code here).
pub async fn interrupt(child: &tokio::process::Child) -> bool {
    let Some(pid) = child.id() else { return false };
    #[cfg(unix)]
    {
        Command::new("kill").args(["-INT", &pid.to_string()]).status().await.is_ok_and(|s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

/// A file name the HLS route may serve: the playlist or a segment.
pub fn servable(name: &str) -> bool {
    let safe = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) && !name.starts_with('.');
    safe && (Path::new(name).extension().is_some_and(|e| e == "m3u8" || e == "ts"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(audio: bool, restart: u32, target: EgressTarget) -> EgressJob {
        EgressJob { egress_id: "eg_x".into(), project: "default".into(), room_id: "r".into(), sdp: String::new(), target, video: true, audio, restart }
    }

    #[test]
    fn hls_maps_audio_only_when_present_and_continues_on_restart() {
        let first = ffmpeg_args(&job(false, 0, EgressTarget::Hls)).join(" ");
        assert!(first.contains("-map 0:v:0 -vf") && first.contains("-an") && !first.contains("0:a:0") && !first.contains("anullsrc"));
        assert!(first.contains("-hls_flags delete_segments+independent_segments -hls_segment_filename"));
        let again = ffmpeg_args(&job(true, 2, EgressTarget::Hls)).join(" ");
        assert!(again.contains("-map 0:a:0") && again.contains("-c:a aac") && again.contains("append_list+discont_start"));
    }

    #[test]
    fn rtmp_pushes_flv_with_silence_when_there_is_no_microphone() {
        let url = "rtmp://live.example/app/secret-key";
        let silent = ffmpeg_args(&job(false, 0, EgressTarget::Rtmp(url.into()))).join(" ");
        assert!(silent.contains("-f lavfi -i anullsrc") && silent.contains("-map 1:a:0") && silent.contains("-c:a aac"));
        assert!(silent.ends_with(&format!("-f flv -flvflags no_duration_filesize {url}")));
        let with_mic = ffmpeg_args(&job(true, 0, EgressTarget::Rtmp(url.into()))).join(" ");
        assert!(with_mic.contains("-map 0:a:0") && !with_mic.contains("anullsrc"));
        assert_eq!(format!("{:?}", EgressTarget::Rtmp(url.into())), "Rtmp(rtmp://live.example/app/<key>)", "no key in logs");
    }

    #[test]
    fn only_playlists_and_segments_are_served() {
        for ok in ["index.m3u8", "seg_00001.ts"] {
            assert!(servable(ok), "{ok}");
        }
        for bad in ["input.sdp", "ffmpeg.log", "../index.m3u8", ".m3u8", "a/b.ts", ""] {
            assert!(!servable(bad), "{bad}");
        }
    }
}
