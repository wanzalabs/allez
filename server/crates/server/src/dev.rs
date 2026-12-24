//! `allez dev`: a local server in one command. No environment
//! needed: a persisted random secret, the LAN address announced, and
//! ready-to-use tokens printed.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use base64::Engine as _;
use clap::{Args, Subcommand};
use allez_auth::{Claims, Hs256};

use crate::config::Config;

/// Enough to see rooms spread over workers.
const WORKERS: usize = 2;

/// `allez dev`.
#[derive(Debug, Args)]
pub struct DevArgs {
    #[command(subcommand)]
    command: Option<DevCommand>,
    /// The room the printed tokens are for.
    #[arg(long, default_value = "dev", global = true)]
    room: String,
    /// HTTP/WebSocket port.
    #[arg(long, default_value_t = 7880)]
    port: u16,
    /// The address clients reach for media (default: this machine's LAN
    /// address).
    #[arg(long)]
    announce: Option<IpAddr>,
    /// How long printed and minted tokens are valid.
    #[arg(long, default_value_t = 168, global = true)]
    hours: u64,
}

#[derive(Debug, Subcommand)]
enum DevCommand {
    /// Mint a token with the dev secret.
    Token {
        /// User id.
        user: String,
        /// host, cohost, audience or hidden.
        role: String,
        /// Display name.
        #[arg(long)]
        name: Option<String>,
        /// Narrow the role's capabilities (comma-separated, e.g.
        /// `subscribe,chat:send,publish:data:hr`).
        #[arg(long, value_delimiter = ',')]
        caps: Option<Vec<String>>,
    },
}

/// What `main` does next.
pub enum DevRun {
    /// Serve with this config and egress directory, then print the banner.
    Serve(Config, Banner, PathBuf),
    /// Done (a token was printed).
    Done,
}

/// Printed once the server listens.
pub struct Banner(String);

impl Banner {
    pub fn print(&self) {
        println!("{}", self.0);
    }
}

/// Parse `dev` into a config to serve, or handle a subcommand.
pub fn prepare(args: DevArgs) -> Result<DevRun> {
    let dir = dev_dir()?;
    let secret = load_or_create_secret(&dir)?;
    let signer = Hs256::new(secret.as_bytes()).context("dev secret")?;
    if let Some(DevCommand::Token { user, role, name, caps }) = args.command {
        println!("{}", mint(&signer, &args.room, &user, &role, name, caps, args.hours)?);
        return Ok(DevRun::Done);
    }
    let lan = args.announce.unwrap_or_else(lan_address);
    let config = Config {
        listen: SocketAddr::from((Ipv4Addr::UNSPECIFIED, args.port)),
        rtc_ip: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        announced_address: Some(lan.to_string()),
        // As many as workers: the ones in use are then known, to publish
        // them from a container or open them in a firewall.
        rtc_ports: crate::config::rtc_ports("40000-40001", WORKERS)?,
        workers: WORKERS,
        token_secret: secret,
        log_json: false,
    };
    let guessed_in_container = args.announce.is_none() && in_container();
    let banner = banner(&signer, &args.room, args.port, lan, args.hours, guessed_in_container)?;
    Ok(DevRun::Serve(config, banner, dir.join("egress")))
}

fn banner(signer: &Hs256, room: &str, port: u16, lan: IpAddr, hours: u64, guessed_in_container: bool) -> Result<Banner> {
    let token = |user: &str, role: &str, name: &str| mint(signer, room, user, role, Some(name.to_owned()), None, hours);
    let warning = if guessed_in_container {
        // Its own address is one that only this computer's containers reach.
        "\n  (in a container: without your computer's address there is no video.\n   Start it with --announce and that address, such as --announce 192.168.1.5)"
    } else if lan.is_loopback() { "\n  (no network found: only this machine can connect; pass --announce)" } else { "" };
    Ok(Banner(format!(
        "\nallez dev is running{warning}\n\n  \
         Phones (same Wi-Fi):  ws://{lan}:{port}/v0/ws\n  \
         Android emulator:     ws://10.0.2.2:{port}/v0/ws\n\n  \
         Room \"{room}\", tokens valid {hours} h:\n    \
         host     {host}\n    \
         cohost   {cohost}\n    \
         viewer   {viewer}\n\n  \
         Inspector:  http://localhost:{port}/inspect\n  \
         Egress:     curl -X POST localhost:{port}/v0/rooms/{room}/egress -d '{{\"type\":\"hls\"}}'

           More:  allez dev token <user> <host|cohost|audience> [--room R] [--name N] [--caps a,b]\n",
        host = token("host", "host", "Host")?,
        cohost = token("cohost", "cohost", "Co-host")?,
        viewer = token("viewer", "audience", "Viewer")?,
    )))
}

fn mint(signer: &Hs256, room: &str, user: &str, role: &str, name: Option<String>, caps: Option<Vec<String>>, hours: u64) -> Result<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let claims = Claims { iss: "dev".into(), sub: user.into(), name, room: room.into(), role: role.into(), caps, meta: None, iat: now, exp: now + hours * 3600 };
    Ok(signer.sign(&claims)?)
}

/// `ALLEZ_DEV_DIR`, else `~/.allez`.
fn dev_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("ALLEZ_DEV_DIR") {
        return Ok(dir.into());
    }
    let home = std::env::var_os("HOME").context("HOME is not set; set ALLEZ_DEV_DIR")?;
    Ok(Path::new(&home).join(".allez"))
}

/// The dev secret: random on first run, then reused so tokens survive
/// restarts. Only this user can read it.
fn load_or_create_secret(dir: &Path) -> Result<String> {
    let path = dir.join("dev-secret");
    if let Ok(secret) = std::fs::read_to_string(&path) {
        let secret = secret.trim().to_owned();
        if secret.len() >= 32 {
            return Ok(secret);
        }
    }
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let mut bytes = [0u8; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).map_err(|_| anyhow::anyhow!("no system randomness"))?;
    let secret = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    write_private(&path, &secret)?;
    Ok(secret)
}

#[cfg(unix)]
fn write_private(path: &Path, contents: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).with_context(|| format!("write {}", path.display()))?;
    file.write_all(contents.as_bytes())?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, contents: &str) -> Result<()> {
    std::fs::write(path, contents).with_context(|| format!("write {}", path.display()))
}

/// Docker and Podman each leave a file at the root.
fn in_container() -> bool {
    ["/.dockerenv", "/run/.containerenv"].iter().any(|f| Path::new(f).exists())
}

/// The address this machine uses on its network: the source address of a
/// route to the internet (no packet is sent). Loopback without a network.
fn lan_address() -> IpAddr {
    UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|s| s.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).map(|()| s))
        .and_then(|s| s.local_addr())
        .map(|a| a.ip())
        .ok()
        .filter(|ip| !ip.is_unspecified())
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("allez-dev-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn secret_is_created_once_and_private() {
        let dir = temp_dir("secret");
        let first = load_or_create_secret(&dir).unwrap();
        assert!(first.len() >= 32);
        assert_eq!(load_or_create_secret(&dir).unwrap(), first, "reused across restarts");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join("dev-secret")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_ne!(load_or_create_secret(&temp_dir("other")).unwrap(), first, "random per machine");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn printed_tokens_verify() {
        let dir = temp_dir("tokens");
        let secret = load_or_create_secret(&dir).unwrap();
        let signer = Hs256::new(secret.as_bytes()).unwrap();
        let token = mint(&signer, "dev", "ann", "cohost", Some("Ann".into()), Some(vec!["subscribe".into()]), 1).unwrap();
        let grant = allez_auth::TokenVerifier::verify(&signer, &token).unwrap();
        assert_eq!((grant.user_id.to_string(), grant.room.to_string(), grant.name.as_str()), ("ann".to_owned(), "dev".to_owned(), "Ann"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_container_asks_for_the_address() {
        let signer = Hs256::new(&[7; 32]).unwrap();
        let text = |guessed| banner(&signer, "dev", 7880, "172.17.0.2".parse().unwrap(), 1, guessed).unwrap().0;
        assert!(text(true).contains("Start it with --announce"));
        assert!(!text(false).contains("--announce"));
    }

    #[test]
    fn lan_address_is_usable() {
        assert!(!lan_address().is_unspecified());
    }
}
