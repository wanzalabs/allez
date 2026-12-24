//! The second stage of a composed restream: reads the
//! composite's MPEG-TS from a local UDP port and pushes it to the RTMP
//! ingest. The composite restarts on every layout or membership change;
//! this process doesn't, so the platform keeps one connection.
//! - **Re-encoded**, not copied: a copy into FLV lacked the codec headers
//!   RTMP needs (feasibility check), and the restarted stream's timestamps
//!   start over.
//! - **Timestamps by arrival** and a constant 25 fps, so a restart's
//!   discontinuity and gap become a few repeated frames.

/// The UDP input: a large buffer, and overruns aren't fatal.
fn input(port: u16) -> String {
    format!("udp://127.0.0.1:{port}?fifo_size=1000000&overrun_nonfatal=1")
}

/// The ffmpeg arguments for a pusher from `port` to `url`.
#[must_use]
pub fn args(port: u16, url: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-nostats", "-use_wallclock_as_timestamps", "1", "-i"].map(String::from).to_vec();
    args.push(input(port));
    args.extend(
        [
            "-fps_mode", "cfr", "-r", "25",
            "-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "main", "-pix_fmt", "yuv420p",
            "-force_key_frames", "expr:gte(t,n_forced*2)", "-sc_threshold", "0",
            "-b:v", "2500k", "-maxrate", "3000k", "-bufsize", "5000k",
            "-af", "aresample=async=1000:first_pts=0", "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2",
            "-f", "flv", "-flvflags", "no_duration_filesize",
        ]
        .map(String::from),
    );
    args.push(url.to_owned());
    args
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_udp_and_pushes_flv() {
        let a = super::args(51234, "rtmp://ingest/app/key").join(" ");
        assert!(a.contains("-af aresample=async=1000:first_pts=0 "), "{a}");
        assert!(a.contains("-use_wallclock_as_timestamps 1 -i udp://127.0.0.1:51234?fifo_size=1000000&overrun_nonfatal=1"), "{a}");
        assert!(a.contains("-fps_mode cfr -r 25 -c:v libx264"));
        assert!(a.ends_with("-f flv -flvflags no_duration_filesize rtmp://ingest/app/key"));
    }
}
