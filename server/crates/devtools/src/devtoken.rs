//! Mint a development token.
//!
//! ```text
//! ALLEZ_TOKEN_SECRET=... cargo run -p allez-devtools --bin devtoken -- <room> <user> <host|cohost|audience> [name] [hours] [caps]
//! ```
//! `caps` (comma-separated) narrows the role's defaults and may add
//! `publish:data:<topic>` / `state:write:<key>`, e.g.
//! `subscribe,chat:send,publish:data:hr`.
//!
//! In production the customer's backend mints tokens; this is for local testing only.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use allez_auth::{Claims, Hs256};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        bail!("usage: devtoken <room> <user> <host|cohost|audience|hidden> [name] [hours] [caps,comma,separated]");
    }
    let secret = std::env::var("ALLEZ_TOKEN_SECRET").context("ALLEZ_TOKEN_SECRET is required")?;
    let hours: u64 = args.get(4).map_or(Ok(12), |h| h.parse()).context("hours")?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let claims = Claims {
        iss: "dev".into(),
        sub: args[1].clone(),
        name: args.get(3).cloned(),
        room: args[0].clone(),
        role: args[2].clone(),
        caps: args.get(5).map(|c| c.split(',').map(str::to_owned).collect()),
        meta: None,
        iat: now,
        exp: now + hours * 3600,
    };
    let signer = Hs256::new(secret.as_bytes()).context("ALLEZ_TOKEN_SECRET")?;
    println!("{}", signer.sign(&claims)?);
    Ok(())
}
