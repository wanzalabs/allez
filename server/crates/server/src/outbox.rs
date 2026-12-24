//! Records on their way to a console's Postgres, one JSON
//! array at a time, through one function that ignores an `id` it already has.
//!
//! Usage is money, so nothing here depends on the database being up: records
//! go to files in a spool first, and a file goes away only once the database
//! has taken it. An outage or a restart delays them; a file sent twice (a
//! crash between the two) counts once, by its records' ids.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_postgres::Client;

use crate::pg::{self, PATIENCE};

/// Most records in one file, and so in one statement.
const BATCH: usize = 500;
/// The longest pause between tries.
const MAX_PAUSE: Duration = Duration::from_secs(30);

/// What a record can be.
pub trait Record: Serialize + DeserializeOwned + Send + Sync + 'static {}
impl<T: Serialize + DeserializeOwned + Send + Sync + 'static> Record for T {}

/// Where records go.
pub struct Destination {
    pub database: tokio_postgres::Config,
    /// The function that takes them: `name(records jsonb) RETURNS integer`.
    pub function: &'static str,
    /// Where they wait.
    pub spool: PathBuf,
    /// What the log calls them.
    pub what: &'static str,
}

/// The spool writer's queue. Sending never blocks.
#[derive(Debug)]
pub struct Outbox<T> {
    tx: mpsc::UnboundedSender<T>,
}

impl<T> Outbox<T> {
    /// One that only hands over what it's sent.
    #[cfg(test)]
    pub fn to_test() -> (Self, mpsc::UnboundedReceiver<T>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    pub fn send(&self, record: T) {
        let _ = self.tx.send(record);
    }
}

/// Start sending: what an earlier run left in `spool` first.
pub fn start<T: Record>(to: Destination) -> Result<Outbox<T>> {
    let Destination { database, function, spool, what } = to;
    std::fs::create_dir_all(spool.join("refused")).with_context(|| format!("creating {}", spool.display()))?;
    tracing::info!(spool = %spool.display(), waiting = waiting(&spool).len(), what, "console database: on");
    let (tx, mut rx) = mpsc::unbounded_channel::<T>();
    // One slot: files written during a send ask for one more look.
    let (tell, mut told) = mpsc::channel::<()>(1);
    let dir = spool.clone();
    tokio::spawn(async move {
        let mut records = Vec::new();
        while rx.recv_many(&mut records, BATCH).await > 0 {
            // A full disk mustn't lose them: hold on and try again.
            while let Err(error) = write(&dir, &records).await {
                tracing::warn!(%error, what, "console database: spool not written; trying again");
                sleep(Duration::from_secs(5)).await;
            }
            records.clear();
            let _ = tell.try_send(());
        }
    });
    tokio::spawn(async move {
        let mut sender = Sender::<T> { database, statement: format!("SELECT {function}($1::text::jsonb)"), spool, what, client: None, record: PhantomData };
        let mut pause = Duration::from_secs(1);
        loop {
            match sender.send_all().await {
                Ok(()) => {
                    pause = Duration::from_secs(1);
                    if told.recv().await.is_none() {
                        return;
                    }
                }
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), what, "console database: not sent; kept in the spool");
                    sender.client = None;
                    sleep(pause).await;
                    pause = (pause * 2).min(MAX_PAUSE);
                }
            }
        }
    });
    Ok(Outbox { tx })
}

/// Write one file of records, whole or not at all.
pub async fn write<T: Record>(spool: &Path, records: &[T]) -> Result<()> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    // Names sort by time, so files go out in order.
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let name = format!("{ms:013}-{:010}", NEXT.fetch_add(1, Ordering::Relaxed));
    let partial = spool.join(format!("{name}.partial"));
    tokio::fs::write(&partial, serde_json::to_vec(records)?).await?;
    tokio::fs::rename(&partial, spool.join(format!("{name}.json"))).await?;
    Ok(())
}

/// The spool's files, oldest first.
pub fn waiting(spool: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(spool) else { return vec![] };
    let mut files: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    files.sort();
    files
}

struct Sender<T> {
    database: tokio_postgres::Config,
    statement: String,
    spool: PathBuf,
    what: &'static str,
    client: Option<Client>,
    record: PhantomData<T>,
}

impl<T: Record> Sender<T> {
    /// Send every file there is. An error means: later, from where it stopped.
    async fn send_all(&mut self) -> Result<()> {
        loop {
            let files = waiting(&self.spool);
            if files.is_empty() {
                return Ok(());
            }
            for file in files {
                self.send(&file).await?;
            }
        }
    }

    async fn send(&mut self, file: &Path) -> Result<()> {
        let records = tokio::fs::read_to_string(file).await.with_context(|| format!("reading {}", file.display()))?;
        let client = match &mut self.client {
            Some(client) => client,
            none => none.insert(connect(&self.database).await?),
        };
        match timeout(PATIENCE, client.query_one(self.statement.as_str(), &[&records])).await.context("no answer")? {
            Ok(row) => tracing::debug!(new = row.try_get::<_, i32>(0).unwrap_or_default(), what = self.what, "console database: sent"),
            Err(e) if is_about_the_data(&e) => return self.refused(file, &records, &e).await,
            Err(e) => return Err(e.into()),
        }
        tokio::fs::remove_file(file).await?;
        Ok(())
    }

    /// The database will never take this file. One bad record mustn't cost
    /// the others: send them one by one, and set only the bad one aside.
    async fn refused(&self, file: &Path, records: &str, error: &tokio_postgres::Error) -> Result<()> {
        if let Ok(records) = serde_json::from_str::<Vec<T>>(records) {
            if records.len() > 1 {
                for record in records {
                    write(&self.spool, &[record]).await?;
                }
                return Ok(tokio::fs::remove_file(file).await?);
            }
        }
        tracing::error!(file = %file.display(), error = error.as_db_error().map_or("", |e| e.message()), what = self.what, "console database: record refused; kept in refused/");
        let name = file.file_name().unwrap_or_default();
        Ok(tokio::fs::rename(file, self.spool.join("refused").join(name)).await?)
    }
}

/// SQLSTATE classes 22 (data exception) and 23 (constraint): trying again
/// can't help. Anything else, a missing function included, may be put right.
fn is_about_the_data(e: &tokio_postgres::Error) -> bool {
    e.code().is_some_and(|c| c.code().starts_with("22") || c.code().starts_with("23"))
}

async fn connect(database: &tokio_postgres::Config) -> Result<Client> {
    let (client, connection) = timeout(PATIENCE, database.connect(pg::tls()?)).await.context("no answer")??;
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            tracing::debug!(error = %e, "console database: connection ended");
        }
    });
    Ok(client)
}
