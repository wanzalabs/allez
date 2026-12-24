//! A tap on a real mediasoup worker, fed a simulcast track over UDP.

use std::time::{Duration, Instant};

use serde_json::json;
use tokio::net::UdpSocket;

use super::*;
use crate::mediasoup::spread::Pool;
use crate::mediasoup::{MediasoupEngine, RtcNetwork};
use crate::{MediaEngine as _, Tap as _};

/// Milliseconds between two 1000-byte packets of each layer: about 125 kbps,
/// 500 kbps and 2 Mbps. Only the first two fit in mediasoup's first guess.
const EVERY_MS: [u32; 3] = [64, 16, 4];

/// A VP8 key frame in one RTP packet, its last byte naming the layer.
fn key_frame(layer: u8, seq: u16, ms: u32) -> Vec<u8> {
    let mut p = vec![0x80, 0x80 | 101];
    p.extend(seq.to_be_bytes());
    p.extend((ms * 90).to_be_bytes());
    p.extend((100 + u32::from(layer)).to_be_bytes());
    // Payload descriptor (start of partition 0), frame tag, start code, size.
    p.extend([0x10, 0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a, 0x40, 0x01, 0xb4, 0x00]);
    p.resize(1000, 0);
    p.push(layer);
    p
}

/// Send all three layers to `port`, on the clock, until dropped.
async fn send(port: u16) {
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    socket.connect(("127.0.0.1", port)).await.unwrap();
    let start = Instant::now();
    let mut sent = [0_u16; 3];
    loop {
        let now = u32::try_from(start.elapsed().as_millis()).unwrap();
        for (layer, every) in (0_u8..).zip(EVERY_MS) {
            let n = &mut sent[usize::from(layer)];
            while u32::from(*n) * every <= now {
                socket.send(&key_frame(layer, *n, u32::from(*n) * every)).await.unwrap();
                *n += 1;
            }
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tap_gets_the_top_layer_from_its_first_packet() {
    let network = RtcNetwork { listen_ip: "127.0.0.1".parse().unwrap(), announced_address: None, ports: 43_000..=43_099 };
    let room = MediasoupEngine(std::sync::Arc::new(Pool::start(1, &network, 500).await.unwrap())).create_room().await.unwrap();
    let router = &room.spread.home.router;

    let listen = ListenInfo { protocol: Protocol::Udp, ip: "127.0.0.1".parse().unwrap(), announced_address: None, expose_internal_ip: false, port: None, port_range: None, flags: None, send_buffer_size: None, recv_buffer_size: None };
    let mut options = PlainTransportOptions::new(listen);
    options.comedia = true;
    let host = router.create_plain_transport(options).await.unwrap();
    let parameters = json!({
        "mid": "0",
        "codecs": [{ "mimeType": "video/VP8", "payloadType": 101, "clockRate": 90000, "parameters": {}, "rtcpFeedback": [] }],
        "headerExtensions": [],
        "encodings": [{ "ssrc": 100 }, { "ssrc": 101 }, { "ssrc": 102 }],
        "rtcp": { "cname": "host", "reducedSize": true },
    });
    let track = host.produce(ProducerOptions::new(MediaKind::Video, serde_json::from_value(parameters).unwrap())).await.unwrap();
    let sending = tokio::spawn(send(host.tuple().local_port()));
    // As when a recording starts: every layer has been arriving for a while.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let tap = tap(router, &track.id().to_string(), receiver.local_addr().unwrap().port()).await.unwrap();
    tap.resume().await.unwrap();
    tap.request_key_frame().await.unwrap();
    let mut layers = Vec::new();
    let mut packet = [0; 1500];
    while layers.len() < 200 {
        let size = tokio::time::timeout(Duration::from_secs(5), receiver.recv(&mut packet)).await.expect("the tap sends").unwrap();
        layers.push(packet[size - 1]);
    }
    sending.abort();
    assert!(layers.iter().all(|&l| l == 2), "layers sent: {layers:?}");
}
