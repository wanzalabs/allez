//! Requests to addresses a customer chose. Without care, a webhook to
//! `http://169.254.169.254/` or a name that resolves to 10.0.0.5 would have
//! this server read its own network for them. So outside development:
//! - **https only**, and redirects aren't followed anywhere;
//! - **only public addresses**, checked on what the name resolved to as the
//!   connection is made, so a name can't answer differently the second time.

use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// The longest a request takes, its answer included.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// How much of an answer is kept, in bytes.
const KEPT: usize = 1024;

/// Why a request got no answer. The words are the console's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    /// Not an address requests may go to.
    Blocked,
    /// The name has no address.
    Dns,
    /// No connection.
    Connect,
    /// The certificate isn't valid for the name, or it isn't TLS.
    Tls,
    /// No answer in time.
    Timeout,
    /// The answer broke off.
    Broken,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for Failure {}

/// An answer: its status and the start of its body.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// The client for customers' addresses.
#[derive(Debug, Clone)]
pub struct Outbound {
    http: reqwest::Client,
    /// Development: http, and this machine and its network, are fine.
    private: bool,
}

impl Outbound {
    pub fn new(private: bool) -> Result<Self> {
        let http = client(private).timeout(TIMEOUT).user_agent("allez-webhooks/0").build().context("webhook client")?;
        Ok(Self { http, private })
    }

    /// `POST` JSON with these headers.
    pub async fn post(&self, url: &str, headers: &[(&'static str, String)], body: String) -> Result<Answer, Failure> {
        let url = allowed(url, self.private)?;
        let mut request = self.http.post(url).header("content-type", "application/json").body(body);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let mut response = request.send().await.map_err(|e| failure(&e))?;
        let status = response.status().as_u16();
        // The status decides: what comes after it is only for people to read.
        let mut kept = Vec::new();
        while let Ok(Some(chunk)) = response.chunk().await {
            kept.extend_from_slice(&chunk[..chunk.len().min(KEPT - kept.len())]);
            if kept.len() == KEPT {
                break;
            }
        }
        // Postgres has no NUL in text.
        Ok(Answer { status, body: String::from_utf8_lossy(&kept).replace('\0', "") })
    }
}

/// A client that only connects to where requests may go. `allowed` checks
/// the address itself: one written as numbers never reaches the resolver.
pub fn client(private: bool) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        // A proxy from the environment would look names up itself.
        .no_proxy()
        .dns_resolver(std::sync::Arc::new(Resolver { private }))
}

/// https, and not a private address written as numbers.
pub fn allowed(url: &str, private: bool) -> Result<reqwest::Url, Failure> {
    let url = reqwest::Url::parse(url).map_err(|_| Failure::Blocked)?;
    let literal = url.host_str().and_then(|h| h.trim_matches(['[', ']']).parse::<IpAddr>().ok());
    let ok = match url.scheme() {
        "https" => private || literal.is_none_or(is_public),
        "http" => private,
        _ => false,
    };
    if ok { Ok(url) } else { Err(Failure::Blocked) }
}

struct Resolver {
    private: bool,
}

impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let private = self.private;
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await.map_err(|_| Failure::Dns)?.collect();
            if found.is_empty() {
                return Err(Failure::Dns.into());
            }
            // All of them: a name that's partly inside is up to something.
            if !private && !found.iter().all(|a| is_public(a.ip())) {
                return Err(Failure::Blocked.into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

/// What went wrong, from however deep it is.
pub fn failure(error: &reqwest::Error) -> Failure {
    let mut cause: Option<&(dyn Error + 'static)> = Some(error);
    while let Some(e) = cause {
        if let Some(ours) = e.downcast_ref::<Failure>() {
            return *ours;
        }
        if e.is::<rustls::Error>() {
            return Failure::Tls;
        }
        cause = match e.downcast_ref::<std::io::Error>() {
            // Hung up in the middle of the handshake.
            Some(io) if error.is_connect() && io.kind() == std::io::ErrorKind::UnexpectedEof => return Failure::Tls,
            // `source` would skip the error it holds.
            Some(io) => io.get_ref().map(|inner| inner as &(dyn Error + 'static)),
            None => e.source(),
        };
    }
    if error.is_timeout() {
        Failure::Timeout
    } else if error.is_connect() {
        Failure::Connect
    } else {
        Failure::Broken
    }
}

/// On the public internet: not this machine, a private network, a cloud's
/// metadata address, or a range kept for other uses (IANA's registries).
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            const NOT: [(Ipv4Addr, u32); 15] = [
                (Ipv4Addr::new(0, 0, 0, 0), 8),
                (Ipv4Addr::new(10, 0, 0, 0), 8),
                (Ipv4Addr::new(100, 64, 0, 0), 10),
                (Ipv4Addr::new(127, 0, 0, 0), 8),
                (Ipv4Addr::new(169, 254, 0, 0), 16),
                (Ipv4Addr::new(172, 16, 0, 0), 12),
                (Ipv4Addr::new(192, 0, 0, 0), 24),
                (Ipv4Addr::new(192, 0, 2, 0), 24),
                (Ipv4Addr::new(192, 88, 99, 0), 24),
                (Ipv4Addr::new(192, 168, 0, 0), 16),
                (Ipv4Addr::new(198, 18, 0, 0), 15),
                (Ipv4Addr::new(198, 51, 100, 0), 24),
                (Ipv4Addr::new(203, 0, 113, 0), 24),
                (Ipv4Addr::new(224, 0, 0, 0), 4),
                (Ipv4Addr::new(240, 0, 0, 0), 4),
            ];
            !NOT.iter().any(|&(net, bits)| (u32::from(ip) ^ u32::from(net)) >> (32 - bits) == 0)
        }
        IpAddr::V6(ip) => {
            // Only 2000::/3 is handed out. IPv4 inside IPv6 (mapped, NAT64)
            // is outside it; the rest of these are inside.
            const NOT: [(Ipv6Addr, u32); 4] = [
                (Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 23),
                (Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
                (Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
                (Ipv6Addr::new(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20),
            ];
            u128::from(ip) >> 125 == 1 && !NOT.iter().any(|&(net, bits)| (u128::from(ip) ^ u128::from(net)) >> (128 - bits) == 0)
        }
    }
}

#[cfg(test)]
#[path = "outbound_tests.rs"]
mod tests;
