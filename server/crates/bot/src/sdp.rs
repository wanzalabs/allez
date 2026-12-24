//! The remote SDP a mediasoup client builds for a consumer: the server's
//! recv transport (ICE-lite, DTLS) plus the consumer's RTP parameters, as an
//! offer the bot's WebRTC stack can answer.

use std::fmt::Write as _;
use std::net::IpAddr;

use anyhow::{anyhow, Result};
use serde_json::Value;

/// mediasoup's probation stream (as mediasoup clients set it up): the
/// server sends bandwidth probes on it, and without it a viewer's estimate
/// never grows back after a bad patch.
pub const PROBATOR_SSRC: u64 = 1234;

/// The probator's RTP parameters, derived from a video consumer's.
pub fn probator(video: &Value) -> Value {
    let mut codec = video["codecs"][0].clone();
    codec["payloadType"] = 127.into();
    serde_json::json!({
        "mid": "probator",
        "codecs": [codec],
        "headerExtensions": video["headerExtensions"],
        "encodings": [{ "ssrc": PROBATOR_SSRC }],
        "rtcp": { "cname": "probator", "reducedSize": true, "mux": true },
    })
}

/// The SDP offer for receiving `consumers` (their `rtp_parameters`, one
/// m-section each) over `transport` (`transport.create` reply). With
/// `media_host`, candidate addresses are rewritten to it (the announced
/// address may be unreachable from where the bot runs).
pub fn offer(transport: &Value, consumers: &[Value], media_host: Option<IpAddr>) -> Result<String> {
    let fingerprint = transport["dtls_parameters"]["fingerprints"]
        .as_array()
        .and_then(|f| f.iter().find(|f| f["algorithm"] == "sha-256").or_else(|| f.first()))
        .ok_or_else(|| anyhow!("no DTLS fingerprint"))?;
    let mids: Vec<&str> = consumers.iter().map(|c| c["mid"].as_str().unwrap_or("0")).collect();
    let mut s = String::new();
    let _ = writeln!(s, "v=0\r\no=allez-bot 10000 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=ice-lite");
    let _ = writeln!(s, "a=fingerprint:{} {}", str_of(&fingerprint["algorithm"]), str_of(&fingerprint["value"]));
    let _ = writeln!(s, "a=group:BUNDLE {}\r\na=msid-semantic: WMS *", mids.join(" "));
    for rtp in consumers {
        section(&mut s, transport, rtp, media_host)?;
    }
    Ok(s.replace("\r\n", "\n").replace('\n', "\r\n"))
}

/// The answer to our `offer` to send, from a mediasoup send transport: it
/// takes every section as offered.
#[allow(dead_code)] // allez-load only
pub fn answer(transport: &Value, offer: &str, media_host: Option<IpAddr>) -> Result<String> {
    let fingerprint = transport["dtls_parameters"]["fingerprints"].as_array().and_then(|f| f.iter().find(|f| f["algorithm"] == "sha-256")).ok_or_else(|| anyhow!("no DTLS fingerprint"))?;
    let ice = &transport["ice_parameters"];
    let mut head = String::new();
    let mut body = String::new();
    let mut mids = Vec::new();
    for line in offer.lines().map(str::trim) {
        if line.starts_with("m=") {
            let _ = writeln!(body, "{line}\r\nc=IN IP4 127.0.0.1\r\na=ice-ufrag:{}\r\na=ice-pwd:{}", str_of(&ice["usernameFragment"]), str_of(&ice["password"]));
            for c in transport["ice_candidates"].as_array().into_iter().flatten().filter(|c| c["protocol"] == "udp") {
                let address = media_host.map_or_else(|| str_of(c.get("address").unwrap_or(&c["ip"])).to_owned(), |h| h.to_string());
                let _ = writeln!(body, "a=candidate:{} 1 udp {} {} {} typ {}", str_of(&c["foundation"]), c["priority"], address, c["port"], str_of(&c["type"]));
            }
            let _ = writeln!(body, "a=end-of-candidates\r\na=setup:passive\r\na=recvonly\r\na=rtcp-mux\r\na=rtcp-rsize");
        } else if let Some(mid) = line.strip_prefix("a=mid:") {
            mids.push(mid.to_owned());
            let _ = writeln!(body, "{line}");
        } else if ["a=rtpmap:", "a=fmtp:", "a=rtcp-fb:"].iter().any(|p| line.starts_with(p)) {
            let _ = writeln!(body, "{line}");
        }
    }
    let _ = writeln!(head, "v=0\r\no=allez 10000 1 IN IP4 0.0.0.0\r\ns=-\r\nt=0 0\r\na=ice-lite\r\na=fingerprint:{} {}", str_of(&fingerprint["algorithm"]), str_of(&fingerprint["value"]));
    let _ = writeln!(head, "a=group:BUNDLE {}\r\na=msid-semantic: WMS *", mids.join(" "));
    Ok((head + &body).replace("\r\n", "\n").replace('\n', "\r\n"))
}

/// One sendonly m-section for a consumer.
fn section(w: &mut String, transport: &Value, rtp: &Value, media_host: Option<IpAddr>) -> Result<()> {
    let mid = rtp["mid"].as_str().unwrap_or("0");
    let ice = &transport["ice_parameters"];
    let codecs = rtp["codecs"].as_array().ok_or_else(|| anyhow!("no codecs"))?;
    let kind = codecs.first().and_then(|c| c["mimeType"].as_str()).and_then(|m| m.split('/').next()).unwrap_or("video");
    let pts: Vec<String> = codecs.iter().filter_map(|c| c["payloadType"].as_u64().map(|p| p.to_string())).collect();
    let _ = writeln!(w, "m={kind} 7 UDP/TLS/RTP/SAVPF {}", pts.join(" "));
    let _ = writeln!(w, "c=IN IP4 127.0.0.1");
    let _ = writeln!(w, "a=ice-ufrag:{}\r\na=ice-pwd:{}", str_of(&ice["usernameFragment"]), str_of(&ice["password"]));
    for c in transport["ice_candidates"].as_array().into_iter().flatten().filter(|c| c["protocol"] == "udp") {
        let address = media_host.map_or_else(|| str_of(c.get("address").unwrap_or(&c["ip"])).to_owned(), |h| h.to_string());
        let _ = writeln!(w, "a=candidate:{} 1 udp {} {} {} typ {}", str_of(&c["foundation"]), c["priority"], address, c["port"], str_of(&c["type"]));
    }
    let _ = writeln!(w, "a=end-of-candidates\r\na=setup:actpass\r\na=mid:{mid}\r\na=sendonly\r\na=rtcp-mux\r\na=rtcp-rsize");
    for c in codecs {
        let pt = &c["payloadType"];
        let name = str_of(&c["mimeType"]).split('/').nth(1).unwrap_or_default();
        let channels = c["channels"].as_u64().filter(|n| *n > 1).map(|n| format!("/{n}")).unwrap_or_default();
        let _ = writeln!(w, "a=rtpmap:{pt} {name}/{}{channels}", c["clockRate"]);
        if let Some(params) = c["parameters"].as_object().filter(|p| !p.is_empty()) {
            let fmtp: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", v.as_str().map_or_else(|| v.to_string(), str::to_owned))).collect();
            let _ = writeln!(w, "a=fmtp:{pt} {}", fmtp.join(";"));
        }
        for fb in c["rtcpFeedback"].as_array().into_iter().flatten() {
            let param = fb["parameter"].as_str().filter(|p| !p.is_empty()).map(|p| format!(" {p}")).unwrap_or_default();
            let _ = writeln!(w, "a=rtcp-fb:{pt} {}{param}", str_of(&fb["type"]));
        }
    }
    for ext in rtp["headerExtensions"].as_array().into_iter().flatten() {
        let _ = writeln!(w, "a=extmap:{} {}", ext["id"], str_of(&ext["uri"]));
    }
    let cname = str_of(&rtp["rtcp"]["cname"]);
    let (stream, track) = ("allez", format!("bot-{mid}"));
    let _ = writeln!(w, "a=msid:{stream} {track}");
    for e in rtp["encodings"].as_array().into_iter().flatten() {
        let ssrc = &e["ssrc"];
        if let Some(rtx) = e["rtx"]["ssrc"].as_u64() {
            let _ = writeln!(w, "a=ssrc-group:FID {ssrc} {rtx}");
            let _ = writeln!(w, "a=ssrc:{rtx} cname:{cname}\r\na=ssrc:{rtx} msid:{stream} {track}");
        }
        let _ = writeln!(w, "a=ssrc:{ssrc} cname:{cname}\r\na=ssrc:{ssrc} msid:{stream} {track}");
    }
    Ok(())
}

fn str_of(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

/// `transport.connect`'s DTLS parameters from our SDP answer: its
/// fingerprint, and role `client` (we answered `a=setup:active`).
pub fn dtls_parameters(answer: &str) -> Result<Value> {
    let line = answer.lines().find_map(|l| l.trim().strip_prefix("a=fingerprint:")).ok_or_else(|| anyhow!("answer has no fingerprint"))?;
    let (algorithm, value) = line.split_once(' ').ok_or_else(|| anyhow!("bad fingerprint line"))?;
    let role = if answer.lines().any(|l| l.trim() == "a=setup:passive") { "server" } else { "client" };
    Ok(serde_json::json!({ "role": role, "fingerprints": [{ "algorithm": algorithm, "value": value.trim() }] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn transport() -> Value {
        json!({
            "transport_id": "t1",
            "ice_parameters": { "usernameFragment": "uf", "password": "pw", "iceLite": true },
            "ice_candidates": [
                { "foundation": "udpcandidate", "priority": 1_076_302_079, "address": "10.0.2.2", "protocol": "udp", "port": 40001, "type": "host" },
                { "foundation": "tcpcandidate", "priority": 1_076_276_479, "address": "10.0.2.2", "protocol": "tcp", "port": 40002, "type": "host", "tcpType": "passive" }
            ],
            "dtls_parameters": { "role": "auto", "fingerprints": [
                { "algorithm": "sha-1", "value": "AA" }, { "algorithm": "sha-256", "value": "BB:CC" }
            ] }
        })
    }

    fn consumer() -> Value {
        json!({
            "mid": "0",
            "codecs": [
                { "mimeType": "video/VP8", "payloadType": 101, "clockRate": 90000, "parameters": {},
                  "rtcpFeedback": [{ "type": "nack", "parameter": "" }, { "type": "nack", "parameter": "pli" }, { "type": "transport-cc", "parameter": "" }] },
                { "mimeType": "video/rtx", "payloadType": 102, "clockRate": 90000, "parameters": { "apt": 101 }, "rtcpFeedback": [] }
            ],
            "headerExtensions": [
                { "uri": "urn:ietf:params:rtp-hdrext:sdes:mid", "id": 1, "encrypt": false, "parameters": {} },
                { "uri": "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01", "id": 5, "encrypt": false, "parameters": {} }
            ],
            "encodings": [{ "ssrc": 1111, "rtx": { "ssrc": 2222 } }],
            "rtcp": { "cname": "abc", "reducedSize": true, "mux": true }
        })
    }

    #[test]
    fn offer_is_a_mediasoup_style_sendonly_section() {
        let sdp = offer(&transport(), &[consumer()], "127.0.0.1".parse().ok()).unwrap();
        for line in [
            "a=ice-lite",
            "a=fingerprint:sha-256 BB:CC",
            "m=video 7 UDP/TLS/RTP/SAVPF 101 102",
            "a=ice-ufrag:uf",
            "a=candidate:udpcandidate 1 udp 1076302079 127.0.0.1 40001 typ host",
            "a=setup:actpass",
            "a=mid:0",
            "a=sendonly",
            "a=rtpmap:101 VP8/90000",
            "a=rtcp-fb:101 nack pli",
            "a=rtcp-fb:101 transport-cc",
            "a=rtpmap:102 rtx/90000",
            "a=fmtp:102 apt=101",
            "a=extmap:5 http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01",
            "a=ssrc-group:FID 1111 2222",
            "a=ssrc:1111 cname:abc",
        ] {
            assert!(sdp.lines().any(|l| l == line), "missing {line:?} in\n{sdp}");
        }
        assert!(!sdp.contains("tcpcandidate"), "UDP candidates only");
        assert!(sdp.ends_with("\r\n") && !sdp.replace("\r\n", "").contains('\n'), "CRLF line endings");
    }

    #[test]
    fn the_probator_is_a_second_bundled_section() {
        let video = consumer();
        let sdp = offer(&transport(), &[video.clone(), probator(&video)], None).unwrap();
        for line in ["a=group:BUNDLE 0 probator", "a=mid:probator", "m=video 7 UDP/TLS/RTP/SAVPF 127", "a=rtpmap:127 VP8/90000", "a=ssrc:1234 cname:probator"] {
            assert!(sdp.lines().any(|l| l == line), "missing {line:?} in\n{sdp}");
        }
        assert_eq!(sdp.matches("m=video").count(), 2);
    }

    #[test]
    fn an_answer_takes_what_was_offered() {
        let offer = "v=0\r\na=fingerprint:sha-256 DE:AD\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:0\r\na=rtpmap:96 VP8/90000\r\na=sendonly\r\na=ssrc:1 cname:x\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:1\r\na=rtpmap:111 opus/48000/2\r\n";
        let sdp = answer(&transport(), offer, "127.0.0.1".parse().ok()).unwrap();
        for line in ["a=group:BUNDLE 0 1", "a=fingerprint:sha-256 BB:CC", "a=candidate:udpcandidate 1 udp 1076302079 127.0.0.1 40001 typ host", "a=setup:passive", "a=rtpmap:111 opus/48000/2"] {
            assert!(sdp.lines().any(|l| l == line), "missing {line:?} in\n{sdp}");
        }
        assert_eq!((sdp.matches("a=recvonly").count(), sdp.matches("a=sendonly").count(), sdp.matches("DE:AD").count()), (2, 0, 0));
    }

    #[test]
    fn dtls_parameters_come_from_the_answer() {
        let answer = "v=0\r\na=fingerprint:sha-256 DE:AD\r\na=setup:active\r\n";
        assert_eq!(dtls_parameters(answer).unwrap(), json!({ "role": "client", "fingerprints": [{ "algorithm": "sha-256", "value": "DE:AD" }] }));
        assert!(dtls_parameters("v=0\r\n").is_err());
    }
}
