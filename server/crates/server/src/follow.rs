//! A view in a console's Postgres, followed while the server runs: read at
//! startup, again on every `NOTIFY` of the same name, and every 30 s in case
//! one was missed. If the database goes away, what was read last stays, and
//! it reconnects.

use std::future::Future;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{stream, StreamExt};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_postgres::{AsyncMessage, Client, Config};

use crate::pg::{self, PATIENCE};

/// Re-read this often even without a notification.
const REFRESH: Duration = Duration::from_secs(30);
/// The longest pause between tries to reconnect.
const MAX_PAUSE: Duration = Duration::from_secs(30);

/// What is read, and where to.
pub trait Followed: Send + 'static {
    /// The channel that says it changed.
    const CHANNEL: &'static str;
    /// For the log.
    const WHAT: &'static str;
    fn read(&mut self, client: &Client) -> impl Future<Output = Result<()>> + Send;
}

pub struct Connection {
    client: Client,
    /// One slot: changes that arrive during a read ask for one more.
    changed: mpsc::Receiver<()>,
}

/// Connect, listen, then read: in that order, so no change is missed.
pub async fn connect<F: Followed>(postgres: &Config, followed: &mut F) -> Result<Connection> {
    let (client, mut connection) = timeout(PATIENCE, postgres.connect(pg::tls()?)).await.context("no answer")??;
    let (tell, changed) = mpsc::channel(1);
    tokio::spawn(async move {
        let mut messages = stream::poll_fn(move |cx| connection.poll_message(cx));
        while let Some(message) = messages.next().await {
            match message {
                Ok(AsyncMessage::Notification(_)) => {
                    let _ = tell.try_send(());
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::debug!(error = %e, what = F::WHAT, "database: connection ended");
                    break;
                }
            }
        }
    });
    let connection = Connection { client, changed };
    timeout(PATIENCE, connection.client.batch_execute(&format!("LISTEN {}", F::CHANNEL))).await.context("no answer")??;
    followed.read(&connection.client).await?;
    Ok(connection)
}

/// Keep it current in the background, through outages.
pub fn keep<F: Followed>(postgres: Config, mut followed: F, mut connection: Connection) {
    tokio::spawn(async move {
        loop {
            let error = until_lost(&mut followed, &mut connection).await;
            tracing::warn!(%error, what = F::WHAT, "database: lost; keeping what was read");
            let mut pause = Duration::from_secs(1);
            connection = loop {
                sleep(pause).await;
                match connect(&postgres, &mut followed).await {
                    Ok(connection) => break connection,
                    Err(e) => tracing::warn!(error = %e, what = F::WHAT, "database: still away"),
                }
                pause = (pause * 2).min(MAX_PAUSE);
            };
            tracing::info!(what = F::WHAT, "database: back");
        }
    });
}

/// Re-read on every change, until the connection fails.
async fn until_lost<F: Followed>(followed: &mut F, connection: &mut Connection) -> anyhow::Error {
    loop {
        tokio::select! {
            changed = connection.changed.recv() => if changed.is_none() {
                return anyhow::anyhow!("connection closed");
            },
            () = sleep(REFRESH) => {}
        }
        if let Err(e) = followed.read(&connection.client).await {
            return e;
        }
    }
}
