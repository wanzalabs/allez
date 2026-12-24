//! A bot's downlink as a bottleneck link: every packet received
//! goes through a rate-limited link with a drop-tail queue, a fixed extra
//! delay and random loss. Done by a webrtc-rs runtime that hands its UDP
//! sockets to a shaping wrapper and delegates everything else to tokio.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::io::{self, IoSliceMut};
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tokio::time::Instant;
use webrtc::runtime::{AsyncInterval, AsyncTcpListener, AsyncTcpStream, AsyncUdpSocket, JoinHandle, RecvMeta, Runtime, TokioRuntime, Transmit};

/// The longest the link's queue may hold (drop-tail beyond it).
const MAX_QUEUE: Duration = Duration::from_millis(200);

/// One state of the link. `None` rate = unshaped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub kbps: Option<u32>,
    pub loss_percent: f64,
    pub delay: Duration,
}

impl Shape {
    pub const OFF: Self = Self { kbps: None, loss_percent: 0.0, delay: Duration::ZERO };
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kbps {
            None => write!(f, "off"),
            Some(k) => write!(f, "{k}kbps/{}%+{}ms", self.loss_percent, self.delay.as_millis()),
        }
    }
}

/// The current shape and what it dropped, shared by all of a bot's sockets.
#[derive(Debug)]
pub struct Link {
    shape: Mutex<Shape>,
    /// When the bottleneck is free to send the next packet.
    busy_until: Mutex<Instant>,
    pub dropped_queue: AtomicU64,
    pub dropped_loss: AtomicU64,
    rng: Mutex<u64>,
    per_ssrc: Mutex<std::collections::BTreeMap<u32, u64>>,
}

impl Link {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { shape: Mutex::new(Shape::OFF), busy_until: Mutex::new(Instant::now()), dropped_queue: AtomicU64::new(0), dropped_loss: AtomicU64::new(0), rng: Mutex::new(0x9e37_79b9_7f4a_7c15), per_ssrc: Mutex::default() })
    }

    /// Count an inbound RTP packet by SSRC (clear text even in SRTP);
    /// RTCP, STUN and DTLS are skipped.
    fn count_ssrc(&self, packet: &[u8]) {
        // RTP version 2; RTCP is told apart by its packet type (RFC 5761).
        if packet.len() < 12 || packet[0] >> 6 != 2 || (192..=223).contains(&packet[1]) {
            return;
        }
        let ssrc = u32::from_be_bytes([packet[8], packet[9], packet[10], packet[11]]);
        *self.per_ssrc.lock().unwrap_or_else(PoisonError::into_inner).entry(ssrc).or_default() += 1;
    }

    /// Packets seen per SSRC so far.
    pub fn ssrc_counts(&self) -> std::collections::BTreeMap<u32, u64> {
        self.per_ssrc.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn set(&self, shape: Shape) {
        *self.shape.lock().unwrap_or_else(PoisonError::into_inner) = shape;
    }

    /// xorshift64*: enough randomness for loss, no extra dependency.
    fn random_percent(&self) -> f64 {
        let mut s = self.rng.lock().unwrap_or_else(PoisonError::into_inner);
        *s ^= *s >> 12;
        *s ^= *s << 25;
        *s ^= *s >> 27;
        #[allow(clippy::cast_precision_loss)]
        let r = (s.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64;
        r * 100.0
    }

    /// [`Self::admit`] for a packet arriving now (used by the relay).
    #[allow(dead_code)] // allez-netsim only
    pub fn admit_packet(&self, len: usize) -> Option<Instant> {
        self.admit(len, Instant::now())
    }

    /// When a packet of `len` bytes arriving `now` leaves the link, or
    /// `None` if it is lost or the queue is full. Loss is applied before
    /// the queue, like a lossy radio hop before the bottleneck.
    fn admit(&self, len: usize, now: Instant) -> Option<Instant> {
        let shape = *self.shape.lock().unwrap_or_else(PoisonError::into_inner);
        if shape.loss_percent > 0.0 && self.random_percent() < shape.loss_percent {
            self.dropped_loss.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let Some(kbps) = shape.kbps else { return Some(now + shape.delay) };
        let mut busy = self.busy_until.lock().unwrap_or_else(PoisonError::into_inner);
        let start = (*busy).max(now);
        if start - now > MAX_QUEUE {
            self.dropped_queue.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        #[allow(clippy::cast_precision_loss)] // packet sizes are tiny
        let tx = Duration::from_secs_f64(len as f64 * 8.0 / (f64::from(kbps.max(1)) * 1000.0));
        *busy = start + tx;
        Some(start + tx + shape.delay)
    }
}

/// A webrtc-rs runtime whose UDP sockets go through `link`.
pub struct ShapedRuntime {
    inner: Arc<dyn Runtime>,
    link: Arc<Link>,
}

impl fmt::Debug for ShapedRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapedRuntime").finish_non_exhaustive()
    }
}

impl ShapedRuntime {
    pub fn new(link: Arc<Link>) -> Arc<Self> {
        Arc::new(Self { inner: Arc::new(TokioRuntime), link })
    }
}

impl Runtime for ShapedRuntime {
    fn spawn(&self, future: Pin<Box<dyn Future<Output = ()> + Send>>) -> Box<dyn JoinHandle> {
        self.inner.spawn(future)
    }

    fn wrap_udp_socket(&self, socket: UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        let inner = self.inner.wrap_udp_socket(socket)?;
        Ok(ShapedSocket::start(inner, self.link.clone()))
    }

    fn wrap_tcp_listener(&self, listener: TcpListener) -> io::Result<Arc<dyn AsyncTcpListener>> {
        self.inner.wrap_tcp_listener(listener)
    }

    fn connect_tcp<'a>(&'a self, remote_addr: SocketAddr) -> Pin<Box<dyn Future<Output = io::Result<Arc<dyn AsyncTcpStream>>> + Send + 'a>> {
        self.inner.connect_tcp(remote_addr)
    }

    fn resolve_host<'a>(&'a self, host: &'a str) -> Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send + 'a>> {
        self.inner.resolve_host(host)
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        self.inner.sleep(duration)
    }

    fn interval(&self, period: Duration) -> Box<dyn AsyncInterval> {
        self.inner.interval(period)
    }

    fn block_on(&self, future: Pin<Box<dyn Future<Output = ()> + '_>>) {
        self.inner.block_on(future);
    }
}

/// Packets that left the link, waiting for the stack to read them.
#[derive(Default)]
struct Ready {
    packets: VecDeque<(Vec<u8>, SocketAddr)>,
    waker: Option<Waker>,
    closed: Option<io::ErrorKind>,
}

/// A UDP socket whose inbound packets pass through a [`Link`]. A reader task
/// pulls from the real socket, a delivery task releases each packet when
/// the link would have delivered it.
struct ShapedSocket {
    inner: Arc<dyn AsyncUdpSocket>,
    ready: Arc<Mutex<Ready>>,
}

impl fmt::Debug for ShapedSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShapedSocket").finish_non_exhaustive()
    }
}

impl ShapedSocket {
    fn start(inner: Arc<dyn AsyncUdpSocket>, link: Arc<Link>) -> Arc<dyn AsyncUdpSocket> {
        let ready = Arc::new(Mutex::new(Ready::default()));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(Instant, Vec<u8>, SocketAddr)>();

        let reader_socket = inner.clone();
        let reader_ready = ready.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            loop {
                match reader_socket.recv_from(&mut buf).await {
                    Ok((n, addr)) => {
                        link.count_ssrc(&buf[..n]);
                        if let Some(at) = link.admit(n, Instant::now()) {
                            if tx.send((at, buf[..n].to_vec(), addr)).is_err() {
                                break;
                            }
                        }
                    }
                    Err(e) => {
                        let mut r = reader_ready.lock().unwrap_or_else(PoisonError::into_inner);
                        r.closed = Some(e.kind());
                        if let Some(w) = r.waker.take() {
                            w.wake();
                        }
                        break;
                    }
                }
            }
        });

        // Departure times only grow (FIFO link, fixed delay), so a queue in
        // arrival order is also in delivery order.
        let delivery_ready = ready.clone();
        tokio::spawn(async move {
            while let Some((at, packet, addr)) = rx.recv().await {
                tokio::time::sleep_until(at).await;
                let mut r = delivery_ready.lock().unwrap_or_else(PoisonError::into_inner);
                r.packets.push_back((packet, addr));
                if let Some(w) = r.waker.take() {
                    w.wake();
                }
            }
        });
        Arc::new(Self { inner, ready })
    }
}

impl AsyncUdpSocket for ShapedSocket {
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }

    fn poll_send(&self, cx: &mut Context<'_>, transmit: &Transmit<'_>) -> Poll<io::Result<usize>> {
        self.inner.poll_send(cx, transmit)
    }

    fn poll_recv(&self, cx: &mut Context<'_>, bufs: &mut [IoSliceMut<'_>], meta: &mut [RecvMeta]) -> Poll<io::Result<usize>> {
        let mut r = self.ready.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((packet, addr)) = r.packets.pop_front() {
            let (Some(buf), Some(m)) = (bufs.first_mut(), meta.first_mut()) else { return Poll::Ready(Ok(0)) };
            let n = packet.len().min(buf.len());
            buf[..n].copy_from_slice(&packet[..n]);
            let mut out = RecvMeta::default();
            out.addr = addr;
            out.len = n;
            out.stride = n;
            *m = out;
            return Poll::Ready(Ok(1));
        }
        if let Some(kind) = r.closed {
            return Poll::Ready(Err(io::Error::new(kind, "socket closed")));
        }
        r.waker = Some(cx.waker().clone());
        Poll::Pending
    }

    fn max_gro_segments(&self) -> usize {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_rate_queue_and_loss() {
        let link = Link::new();
        let now = Instant::now();
        assert_eq!(link.admit(1000, now), Some(now), "unshaped: at once");

        // 80 kbps: a 1000-byte packet takes 100 ms on the link.
        link.set(Shape { kbps: Some(80), loss_percent: 0.0, delay: Duration::from_millis(50) });
        let first = link.admit(1000, now).unwrap();
        assert_eq!(first - now, Duration::from_millis(150), "100 ms on the link + 50 ms delay");
        let second = link.admit(1000, now).unwrap();
        assert_eq!(second - now, Duration::from_millis(250), "queued behind the first");
        assert_eq!(link.admit(1000, now).map(|t| t - now), Some(Duration::from_millis(350)));
        // The queue now holds 300 ms > 200 ms: drop-tail.
        assert_eq!(link.admit(1000, now), None);
        assert_eq!(link.dropped_queue.load(Ordering::Relaxed), 1);

        link.set(Shape { kbps: None, loss_percent: 100.0, delay: Duration::ZERO });
        assert_eq!(link.admit(10, now), None, "100 % loss");
        assert_eq!(link.dropped_loss.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn loss_is_roughly_the_given_percent() {
        let link = Link::new();
        link.set(Shape { kbps: None, loss_percent: 10.0, delay: Duration::ZERO });
        let now = Instant::now();
        let lost = (0..10_000).filter(|_| link.admit(100, now).is_none()).count();
        assert!((800..1200).contains(&lost), "{lost} of 10000");
    }
}
