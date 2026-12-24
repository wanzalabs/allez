//! Relays between taps and ffmpeg.
//!
//! Each stream of a job passes through here: the tap sends to port P
//! (RTCP P+1), the relay forwards to ffmpeg on P+2 (RTCP P+3), inside the
//! job's 4-port block. The relay notes when media first and last went
//! through (a file's media time 0 and length) and, for a composite, fills
//! gaps so ffmpeg never waits on a quiet input (`gapfill`).

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use allez_engine::egress::{EgressHook, ProcessEvent};

use crate::gapfill::{GapFill, Media};

/// How often filler is considered.
const TICK: Duration = Duration::from_millis(10);

/// One stream of a job's SDP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stream {
    /// Where the tap sends RTP (RTCP one above).
    pub port: u16,
    /// What it carries, if the gap filler knows it.
    pub media: Option<Media>,
    /// Its payload type.
    pub payload_type: u8,
    /// Its RTP clock rate.
    pub clock_rate: u32,
    /// A screen share (`a=content:slides`): still screens are repeated,
    /// never blacked out.
    pub slides: bool,
}

/// The streams of `sdp`, and the same SDP with each moved two ports up
/// (where ffmpeg listens behind the relay).
pub fn plan(sdp: &str) -> Option<(Vec<Stream>, String)> {
    let mut streams = Vec::new();
    let mut out = String::with_capacity(sdp.len());
    for line in sdp.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("m=") {
            let mut parts: Vec<&str> = rest.split(' ').collect();
            let port: u16 = parts.get(1)?.parse().ok()?;
            let payload_type: u8 = parts.get(3)?.trim().parse().ok()?;
            let moved = port.checked_add(2)?.to_string();
            parts[1] = &moved;
            out.push_str("m=");
            out.push_str(&parts.join(" "));
            streams.push(Stream { port, media: None, payload_type, clock_rate: 90_000, slides: false });
            continue;
        }
        if line.trim() == "a=content:slides" {
            if let Some(stream) = streams.last_mut() {
                stream.slides = true;
            }
        }
        if let (Some(stream), Some(map)) = (streams.last_mut(), line.trim().strip_prefix("a=rtpmap:")) {
            // `a=rtpmap:<pt> <codec>/<clock>[/<channels>]`
            let mut codec = map.split(' ').nth(1).unwrap_or("").split('/');
            let name = codec.next().unwrap_or("").to_ascii_lowercase();
            stream.media = match name.as_str() {
                "vp8" => Some(Media::Vp8),
                "opus" => Some(Media::Opus),
                _ => None,
            };
            stream.clock_rate = codec.next().and_then(|c| c.parse().ok()).unwrap_or(stream.clock_rate);
        }
        out.push_str(line);
    }
    (!streams.is_empty()).then_some((streams, out))
}

/// When media first and last went through to ffmpeg, over all streams
/// (Unix ms; 0: none yet).
#[derive(Debug, Default)]
pub struct Arrivals {
    first: AtomicU64,
    last: AtomicU64,
    drift: std::sync::Mutex<Drift>,
}

/// How long the least delayed packet is looked for.
const DRIFT_WINDOW_MS: u64 = 10_000;

/// How far a stream's own clock has moved from this server's. A sender's
/// clock runs a little fast or slow, which adds up over hours. Packets
/// only ever arrive late, so the least delayed of each window counts.
#[derive(Debug, Default)]
struct Drift {
    /// The newest RTP timestamp, unwrapped, from the first one's 0.
    at: i64,
    last: Option<u32>,
    window: u64,
    least: Option<i64>,
    /// The first window's, and the last whole one's.
    base: Option<i64>,
    now: i64,
}

impl Drift {
    fn note(&mut self, rtp: u32, clock_rate: u32, now: u64) {
        let Some(last) = self.last.replace(rtp) else {
            self.window = now;
            return;
        };
        self.at += i64::from(rtp.wrapping_sub(last).cast_signed());
        let late = now.cast_signed() - self.at * 1000 / i64::from(clock_rate.max(1));
        self.least = Some(self.least.map_or(late, |l| l.min(late)));
        if now >= self.window + DRIFT_WINDOW_MS {
            self.window = now;
            if let Some(least) = self.least.take() {
                self.now = least - *self.base.get_or_insert(least);
            }
        }
    }
}

impl Arrivals {
    /// How long media went through; `None` if none did.
    pub fn media_ms(&self) -> Option<u64> {
        let first = self.first.load(Ordering::Relaxed);
        (first > 0).then(|| self.last.load(Ordering::Relaxed).saturating_sub(first))
    }

    /// The server time of media time 0, for media that plays now: the first
    /// packet's arrival, moved by how far the sender's clock has drifted.
    pub fn started_ms(&self) -> Option<u64> {
        let first = self.first.load(Ordering::Relaxed);
        let drift = self.drift.lock().unwrap_or_else(std::sync::PoisonError::into_inner).now;
        (first > 0).then(|| first.saturating_add_signed(drift))
    }

    /// Note a packet; report the very first one as the start.
    pub fn note(&self, events: &EgressHook) {
        let now = crate::recorder::now_ms();
        if self.first.compare_exchange(0, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
            events(ProcessEvent::Started { at_ms: now });
        }
        self.last.store(now, Ordering::Relaxed);
    }
}

/// A job's relay tasks; dropping them stops them.
#[derive(Debug)]
pub struct Relays(Vec<tokio::task::JoinHandle<()>>);

impl Drop for Relays {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

fn bind(port: u16) -> Result<tokio::net::UdpSocket, String> {
    let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).map_err(|e| format!("relay port {port}: {e}"))?;
    socket.set_nonblocking(true).map_err(|e| format!("relay port {port}: {e}"))?;
    tokio::net::UdpSocket::from_std(socket).map_err(|e| format!("relay port {port}: {e}"))
}

/// Relay every stream. With `fill`, gaps are filled and the tap's RTCP is
/// absorbed (the RTP is rewritten, so its sender reports would mislead
/// ffmpeg); without, RTP and RTCP pass unchanged.
pub fn start(streams: &[Stream], fill: bool, events: &Arc<EgressHook>) -> Result<(Relays, Arc<Arrivals>), String> {
    let arrivals = Arc::new(Arrivals::default());
    let base = Instant::now();
    let mut tasks = Vec::new();
    for (n, s) in streams.iter().enumerate() {
        let filler = if fill { s.media.map(|m| GapFill::new(m, s.payload_type, s.clock_rate, 0x5100 + u32::try_from(n).unwrap_or(0), base).slides(s.slides)) } else { None };
        tasks.push(tokio::spawn(rtp(bind(s.port)?, s.port.saturating_add(2), filler, (n == 0).then_some(s.clock_rate), arrivals.clone(), events.clone())));
        let rtcp = bind(s.port.saturating_add(1))?;
        let to = (!fill).then(|| SocketAddr::from((Ipv4Addr::LOCALHOST, s.port.saturating_add(3))));
        tasks.push(tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            while let Ok(n) = rtcp.recv(&mut buf).await {
                if let Some(to) = to {
                    let _ = rtcp.send_to(&buf[..n], to).await;
                }
            }
        }));
    }
    Ok((Relays(tasks), arrivals))
}

async fn rtp(socket: tokio::net::UdpSocket, to_port: u16, mut filler: Option<GapFill>, clock: Option<u32>, arrivals: Arc<Arrivals>, events: Arc<EgressHook>) {
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, to_port));
    let mut buf = vec![0u8; 2048];
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            got = socket.recv(&mut buf) => {
                let Ok(n) = got else { break };
                let sent = match filler.as_mut() {
                    Some(f) => match f.real(&buf[..n], Instant::now()) {
                        Some(out) => socket.send_to(&out, to).await.is_ok(),
                        None => false,
                    },
                    None => socket.send_to(&buf[..n], to).await.is_ok(),
                };
                if sent {
                    arrivals.note(&events);
                    if let (Some(rate), Some(ts)) = (clock, buf[..n].get(4..8)) {
                        let ts = u32::from_be_bytes([ts[0], ts[1], ts[2], ts[3]]);
                        arrivals.drift.lock().unwrap_or_else(std::sync::PoisonError::into_inner).note(ts, rate, crate::recorder::now_ms());
                    }
                }
            }
            _ = tick.tick(), if filler.is_some() => {
                if let Some(out) = filler.as_mut().and_then(|f| f.tick(Instant::now())) {
                    if socket.send_to(&out, to).await.is_ok() {
                        arrivals.note(&events);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_every_stream_and_moves_ffmpeg_two_ports_up() {
        let sdp = "v=0\r\nc=IN IP4 127.0.0.1\r\nm=video 50004 RTP/AVP 96\r\na=rtpmap:96 VP8/90000\r\na=recvonly\r\nm=audio 50008 RTP/AVP 111\r\na=rtpmap:111 opus/48000/2\r\n";
        let (streams, moved) = plan(sdp).unwrap();
        assert_eq!(
            streams,
            [
                Stream { port: 50004, media: Some(Media::Vp8), payload_type: 96, clock_rate: 90_000, slides: false },
                Stream { port: 50008, media: Some(Media::Opus), payload_type: 111, clock_rate: 48_000, slides: false },
            ]
        );
        assert!(moved.contains("m=video 50006 RTP/AVP 96\r\n") && moved.contains("m=audio 50010 RTP/AVP 111\r\n"), "{moved}");
        assert!(!moved.contains("50004") && moved.contains("a=rtpmap:111 opus/48000/2\r\n"));
        assert!(plan("v=0\r\n").is_none());
        let screen = "v=0\r\nm=video 50004 RTP/AVP 96\r\na=rtpmap:96 VP8/90000\r\na=recvonly\r\na=content:slides\r\nm=video 50008 RTP/AVP 96\r\na=rtpmap:96 VP8/90000\r\n";
        let (streams, _) = plan(screen).unwrap();
        assert_eq!(streams.iter().map(|s| s.slides).collect::<Vec<_>>(), [true, false], "only the marked stream");
    }

    #[test]
    fn follows_a_senders_clock_through_jitter_and_wraps() {
        let mut d = Drift::default();
        // An hour at 30 fps from a clock 100 ppm fast, from just before the
        // timestamp wraps, each frame up to 40 ms late.
        for n in 0..108_000u64 {
            let sent = n * 100 / 3;
            let rtp = u32::try_from((0xffff_0000 + sent * 90 + sent * 90 / 10_000) & 0xffff_ffff).unwrap();
            d.note(rtp, 90_000, 1_000_000 + sent + (n * 7) % 41);
        }
        assert!((-362..=-355).contains(&d.now), "{}", d.now);
    }

    #[tokio::test]
    async fn forwards_and_stamps_the_first_packet() {
        // A free port for the relay, and its +2 for the receiver.
        let (out, port) = (0..50)
            .find_map(|_| {
                let port = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()?.port();
                if port % 2 == 1 {
                    return None;
                }
                Some((std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, port.checked_add(2)?)).ok()?, port))
            })
            .unwrap();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let events: Arc<EgressHook> = Arc::new(Box::new(move |e| log.lock().unwrap().push(e)));
        let stream = Stream { port, media: None, payload_type: 96, clock_rate: 90_000, slides: false };
        let (relays, arrivals) = start(&[stream], false, &events).unwrap();
        let sender = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        for n in 0..3u8 {
            sender.send_to(&[n; 12], (Ipv4Addr::LOCALHOST, port)).unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        out.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut buf = [0u8; 64];
        for n in 0..3u8 {
            let got = out.recv(&mut buf).unwrap();
            assert_eq!(&buf[..got], &[n; 12]);
        }
        assert!(arrivals.media_ms().is_some_and(|ms| ms >= 30));
        assert!(matches!(seen.lock().unwrap().as_slice(), [ProcessEvent::Started { .. }]), "reported once");
        drop(relays);
    }
}
