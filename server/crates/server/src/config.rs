//! Configuration: defaults overridden by `ALLEZ_*` environment variables,
//! validated at startup (fail fast). A config file layer comes later.

use std::net::{IpAddr, SocketAddr};
use std::ops::RangeInclusive;

use anyhow::{bail, Context, Result};

/// Validated server configuration.
#[derive(Clone)]
pub struct Config {
    /// HTTP/WebSocket listen address (`ALLEZ_LISTEN`, default `0.0.0.0:7880`).
    pub listen: SocketAddr,
    /// RTC bind IP (`ALLEZ_RTC_IP`, default `0.0.0.0`).
    pub rtc_ip: IpAddr,
    /// Address clients can reach, put in ICE candidates (`ALLEZ_ANNOUNCED_ADDRESS`).
    /// Android emulators reach the host machine at `10.0.2.2`.
    pub announced_address: Option<String>,
    /// UDP port range for RTC (`ALLEZ_RTC_PORTS`, default `40000-40199`).
    pub rtc_ports: RangeInclusive<u16>,
    /// mediasoup workers (`ALLEZ_WORKERS`, default: number of CPUs).
    pub workers: usize,
    /// HS256 token secret, >= 32 bytes (`ALLEZ_TOKEN_SECRET`, required).
    pub token_secret: String,
    /// Log format: `pretty` or `json` (`ALLEZ_LOG_FORMAT`).
    pub log_json: bool,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("rtc_ip", &self.rtc_ip)
            .field("announced_address", &self.announced_address)
            .field("rtc_ports", &self.rtc_ports)
            .field("workers", &self.workers)
            .field("token_secret", &"<redacted>")
            .field("log_json", &self.log_json)
            .finish()
    }
}

fn var(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

/// `ALLEZ_RTC_PORTS`, else `default`. Each worker listens on one of them,
/// shared by all its clients.
pub fn rtc_ports(default: &str, workers: usize) -> Result<RangeInclusive<u16>> {
    parse_ports(&var("ALLEZ_RTC_PORTS").unwrap_or_else(|| default.into()), workers)
}

fn parse_ports(ports: &str, workers: usize) -> Result<RangeInclusive<u16>> {
    let (lo, hi) = ports.split_once('-').context("ALLEZ_RTC_PORTS must be LO-HI")?;
    let (lo, hi): (u16, u16) = (lo.parse().context("ALLEZ_RTC_PORTS low")?, hi.parse().context("ALLEZ_RTC_PORTS high")?);
    if lo > hi {
        bail!("ALLEZ_RTC_PORTS: low port above high port");
    }
    if usize::from(hi - lo) + 1 < workers {
        bail!("ALLEZ_RTC_PORTS: {} ports for {workers} workers; each needs one", usize::from(hi - lo) + 1);
    }
    Ok(lo..=hi)
}

impl Config {
    /// Read and validate.
    pub fn from_env() -> Result<Self> {
        let listen: SocketAddr = var("ALLEZ_LISTEN").unwrap_or_else(|| "0.0.0.0:7880".into()).parse().context("ALLEZ_LISTEN")?;
        let rtc_ip: IpAddr = var("ALLEZ_RTC_IP").unwrap_or_else(|| "0.0.0.0".into()).parse().context("ALLEZ_RTC_IP")?;
        let workers = match var("ALLEZ_WORKERS") {
            Some(n) => n.parse().context("ALLEZ_WORKERS")?,
            None => std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        };
        let token_secret = var("ALLEZ_TOKEN_SECRET").context("ALLEZ_TOKEN_SECRET is required")?;
        if rtc_ip.is_unspecified() && var("ALLEZ_ANNOUNCED_ADDRESS").is_none() {
            bail!("ALLEZ_ANNOUNCED_ADDRESS is required when ALLEZ_RTC_IP is 0.0.0.0 (clients need a reachable address)");
        }
        Ok(Self {
            listen,
            rtc_ip,
            announced_address: var("ALLEZ_ANNOUNCED_ADDRESS"),
            rtc_ports: rtc_ports("40000-40199", workers)?,
            workers,
            token_secret,
            log_json: var("ALLEZ_LOG_FORMAT").is_some_and(|f| f == "json"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_worker_needs_a_port() {
        assert_eq!(parse_ports("40000-40001", 2).unwrap(), 40000..=40001);
        assert!(parse_ports("40000-40001", 3).unwrap_err().to_string().contains("2 ports for 3 workers"));
        assert!(parse_ports("40001-40000", 1).is_err());
        assert!(parse_ports("40000", 1).is_err());
    }
}
