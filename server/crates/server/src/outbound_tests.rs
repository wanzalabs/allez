use axum::http::StatusCode;
use axum::routing::post;

use super::*;

#[test]
fn only_the_public_internet_is_public() {
    let public = |ip: &str| is_public(ip.parse().unwrap());
    for ip in ["8.8.8.8", "1.1.1.1", "100.63.0.1", "100.128.0.1", "172.15.0.1", "172.32.0.1", "192.0.1.1", "198.17.0.1", "198.20.0.1", "223.255.255.255", "2606:4700::1111", "2a00:1450:4001::1", "2001:4860:4860::8888"] {
        assert!(public(ip), "{ip}");
    }
    for ip in [
        "0.0.0.0", "10.1.2.3", "100.64.0.1", "100.127.255.255", "127.0.0.1", "169.254.169.254", "172.16.0.1", "172.31.255.255", "192.168.1.1", "192.0.0.1", "192.0.2.1", "198.18.0.1", "198.19.255.255", "198.51.100.1", "203.0.113.1", "224.0.0.1", "255.255.255.255",
        "::", "::1", "::ffff:127.0.0.1", "::ffff:8.8.8.8", "64:ff9b::a00:1", "fc00::1", "fd00:ec2::254", "fe80::1", "ff02::1", "2001::1", "2001:db8::1", "2002:7f00:1::", "3fff::1",
    ] {
        assert!(!public(ip), "{ip}");
    }
}

#[test]
fn addresses_in_any_spelling_are_checked() {
    for url in ["https://example.com/hook", "https://example.com:8443/hook", "https://8.8.8.8/", "https://[2606:4700::1111]/"] {
        assert!(allowed(url, false).is_ok(), "{url}");
    }
    for url in [
        "http://example.com/hook", "https://127.0.0.1/", "https://127.1/", "https://2130706433/", "https://0x7f.0.0.1/", "https://0177.0.0.1/", "https://[::1]/", "https://[::ffff:10.0.0.1]/", "https://169.254.169.254/latest", "file:///etc/passwd", "gopher://example.com/", "nonsense",
    ] {
        assert_eq!(allowed(url, false).unwrap_err(), Failure::Blocked, "{url}");
    }
    assert!(allowed("http://127.0.0.1:9000/hook", true).is_ok());
}

async fn listen(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("127.0.0.1:{port}")
}

#[tokio::test]
async fn answers_are_cut_short_and_redirects_not_followed() {
    let app = axum::Router::new()
        .route("/long", post(|| async { (StatusCode::IM_A_TEAPOT, format!("a\0b{}", "x".repeat(100_000))) }))
        .route("/away", post(|| async { (StatusCode::FOUND, [("location", "/long")], "moved") }));
    let host = listen(app).await;
    let out = Outbound::new(true).unwrap();
    let long = out.post(&format!("http://{host}/long"), &[], "{}".into()).await.unwrap();
    assert_eq!((long.status, long.body.len(), &long.body[..3]), (418, KEPT - 1, "abx"));
    assert_eq!(out.post(&format!("http://{host}/away"), &[], "{}".into()).await.unwrap(), Answer { status: 302, body: "moved".into() });
}

#[tokio::test]
async fn says_what_went_wrong() {
    let [strict, dev] = [false, true].map(|private| Outbound::new(private).unwrap());
    let post = |out: &Outbound, url: String| {
        let out = out.clone();
        async move { out.post(&url, &[], "{}".into()).await.unwrap_err() }
    };
    // A name that resolves to this machine, found out as it connects.
    assert_eq!(post(&strict, "https://localhost:1/".into()).await, Failure::Blocked);
    assert_eq!(post(&dev, "http://no-such-host.invalid/".into()).await, Failure::Dns);
    assert_eq!(post(&dev, "http://127.0.0.1:1/".into()).await, Failure::Connect);
    // Not TLS: one answers in plain text, the other just hangs up.
    for answer in [&b"HTTP/1.1 400 Bad Request\r\n\r\n"[..], b""] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut socket, _) = listener.accept().await.unwrap();
            let _ = socket.read(&mut [0; 4096]).await;
            let _ = socket.write_all(answer).await;
        });
        assert_eq!(post(&dev, format!("https://127.0.0.1:{port}/")).await, Failure::Tls, "{answer:?}");
    }
}
