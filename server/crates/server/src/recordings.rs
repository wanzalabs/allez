//! Recordings after they're made.
//! - **To storage:** once a recording is final its files go to its
//!   project's bucket (`buckets`), as `<project>/<egress id>/<file>`, and
//!   its folder here goes away. The folder is the queue: one that's still here
//!   isn't stored yet, so an outage or a restart only delays it. One a
//!   server left unfinished is finished first (`salvage`).
//! - **To a console:** what each output is and how it's going, to a function
//!   `allez_record_recordings(records jsonb)`
//!   (`ALLEZ_RECORDINGS_DATABASE_URL`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use allez_domain::ProjectId;
use allez_engine::events::EventSink;
use allez_protocol as wire;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::buckets::{Buckets, Place};
use crate::egress::{FfmpegRunner, OWNER_FILE};
use crate::outbox::Outbox;
use crate::s3::Trouble;
use crate::salvage::{self, name_of};

/// How often the folders are looked at.
const EVERY: Duration = Duration::from_secs(3);
/// Recordings stored at once in the operator's bucket.
const AT_ONCE: usize = 4;
/// And in customers' ones, all together and for one project: a slow one
/// holds up nobody else's for long, and never the operator's.
const AT_ONCE_THEIRS: usize = 6;
const AT_ONCE_EACH: usize = 2;
/// The longest pause before one that failed is tried again.
const MAX_PAUSE: Duration = Duration::from_secs(300);
/// A final recording with parts still in it is being finished by its
/// process, unless nothing has changed for this long.
const QUIET: Duration = Duration::from_secs(60);
/// How long one waits here for a project that has no bucket. Its people
/// disconnected it, or deleted the project: this server isn't storage.
const HOMELESS: Duration = Duration::from_secs(30 * 24 * 3600);
/// Why it waits: a console has the words.
const NO_BUCKET: &str = "no bucket";
/// In a folder: stored, but something in it was worth keeping.
const STORED: &str = ".stored";

/// Where an output's files are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage {
    /// On this server only, or it has none.
    None,
    /// On their way to the bucket.
    Pending,
    /// In the bucket.
    Stored,
}

/// One file of a recording.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub kind: wire::EgressFileKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<i64>,
}

/// An output as it is now. A console may get them late and out of order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub id: String,
    pub project: String,
    pub room: String,
    /// The run of the room, where it's known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub r#type: wire::EgressType,
    /// `active`, `complete` or `failed`.
    pub status: wire::EgressStatus,
    pub started_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub storage: Storage,
    /// A console's id for the project's own bucket it's in, or on its way to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bucket: Option<String>,
    /// Why it couldn't be stored so far; it's tried again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_error: Option<String>,
    pub files: Vec<File>,
}

impl Report {
    fn new(project: &str, room: &str, session: Option<&str>, egress: &wire::Egress, storage: Storage) -> Self {
        let file = |f: &wire::EgressFile| File {
            name: name_of(f).to_owned(),
            kind: f.kind,
            user_id: f.user_id.clone(),
            source: f.source.as_ref().and_then(|s| serde_json::to_value(s).ok()?.as_str().map(str::to_owned)),
            duration_ms: f.duration_ms,
            bytes: f.bytes,
        };
        Self {
            id: egress.egress_id.clone(),
            project: project.to_owned(),
            room: room.to_owned(),
            session: session.map(str::to_owned),
            r#type: egress.r#type,
            status: egress.status,
            started_ms: egress.started_at,
            ended_ms: egress.ended_at,
            error: egress.error.clone(),
            storage,
            bucket: None,
            storage_error: None,
            files: egress.files.iter().flatten().map(file).collect(),
        }
    }
}

/// Tells the console how each output is going.
#[derive(Debug)]
pub struct Reports {
    pub out: Arc<Outbox<Report>>,
    /// Where finished recordings will be stored, if anywhere.
    pub buckets: Buckets,
}

impl EventSink for Reports {
    fn send(&self, project: &ProjectId, session: &str, event: wire::WebhookEvent) {
        let wire::WebhookEventData::Egress(egress) = &event.data else { return };
        let files = matches!(egress.r#type, wire::EgressType::Composite | wire::EgressType::Track);
        // It never began (a room's own, with no bucket): nothing will come.
        let nothing = egress.status == wire::EgressStatus::Failed && egress.files.as_ref().is_none_or(Vec::is_empty);
        let storage = if files && !nothing && self.buckets.stores(project.as_str()) { Storage::Pending } else { Storage::None };
        self.out.send(Report::new(project.as_str(), &egress.room_id, Some(session), egress, storage));
    }
}

/// Who a folder belongs to.
#[derive(Debug, Deserialize)]
struct Owner {
    project: String,
    room: String,
}

/// Moves finished recordings to their bucket.
pub struct Store {
    pub runner: FfmpegRunner,
    pub reports: Option<Arc<Outbox<Report>>>,
}

/// Start storing: what an earlier run left first.
pub fn start(store: Store) {
    tracing::info!(buckets = ?store.runner.buckets, "recordings go to storage");
    let store = Arc::new(store);
    // No room runs yet: whatever isn't final now was cut off.
    let mut earlier: HashSet<PathBuf> = store.folders().into_iter().collect();
    tokio::spawn(async move {
        let mut running: JoinSet<(PathBuf, Option<String>)> = JoinSet::new();
        // Whose, and whether to their own bucket.
        let mut busy: HashMap<PathBuf, (String, bool)> = HashMap::new();
        let mut failed: HashMap<PathBuf, Failed> = HashMap::new();
        let mut changes = store.runner.buckets.changes();
        loop {
            // Another bucket or key may be what they were waiting for.
            if changes != store.runner.buckets.changes() {
                changes = store.runner.buckets.changes();
                failed.values_mut().for_each(|f| f.pause = Duration::ZERO);
            }
            for dir in store.folders() {
                let wait = failed.get(&dir).is_some_and(|f| f.at.elapsed() < f.pause);
                if wait || busy.contains_key(&dir) || !store.ready(&dir, earlier.contains(&dir)) {
                    continue;
                }
                let Ok(owner) = read::<Owner>(&dir.join(OWNER_FILE)) else { continue };
                let Some(place) = store.runner.buckets.of(&owner.project) else {
                    // Without a console it stays, as on a server without storage.
                    if store.runner.buckets.missing(&owner.project) && !store.homeless(&dir, &owner, HOMELESS) {
                        if failed.get(&dir).is_none_or(|f| f.why != NO_BUCKET) {
                            store.waits(&dir, &owner, None, NO_BUCKET);
                        }
                        failed.insert(dir, Failed { at: Instant::now(), pause: MAX_PAUSE, why: NO_BUCKET.into() });
                    }
                    continue;
                };
                let theirs = place.id.is_some();
                let going = busy.values().filter(|b| b.1 == theirs).count();
                let same = busy.values().filter(|b| b.1 && b.0 == owner.project).count();
                if going >= (if theirs { AT_ONCE_THEIRS } else { AT_ONCE }) || (theirs && same >= AT_ONCE_EACH) {
                    continue;
                }
                busy.insert(dir.clone(), (owner.project.clone(), theirs));
                let (store, told) = (store.clone(), failed.get(&dir).map(|f| f.why.clone()));
                running.spawn(async move {
                    let why = store.store(&dir, &owner, &place).await.err().map(|e| {
                        tracing::warn!(egress = %name(&dir), bucket = place.id, error = format!("{e:#}"), "recording not stored; trying again later");
                        why(&e, &place)
                    });
                    if let Some(why) = why.as_ref().filter(|why| told.as_ref() != Some(why)) {
                        store.waits(&dir, &owner, Some(&place), why);
                    }
                    (dir, why)
                });
            }
            let next = tokio::select! {
                Some(next) = running.join_next() => next.ok(),
                () = tokio::time::sleep(EVERY) => None,
            };
            if let Some((dir, why)) = next {
                busy.remove(&dir);
                if let Some(why) = why {
                    let pause = failed.get(&dir).map_or(EVERY, |f| (f.pause * 2).clamp(EVERY, MAX_PAUSE));
                    failed.insert(dir, Failed { at: Instant::now(), pause, why });
                } else {
                    earlier.remove(&dir);
                    failed.remove(&dir);
                }
            }
        }
    });
}

/// One that wasn't stored: when, for how long it waits now, and why.
struct Failed {
    at: Instant,
    pause: Duration,
    why: String,
}

/// Why, for the console, with the bucket: another one's trouble is news.
fn why(error: &anyhow::Error, place: &Place) -> String {
    match (error.downcast_ref::<Trouble>(), place.bucket()) {
        (Some(trouble), _) => trouble.to_string(),
        (None, Err(_)) => "the bucket's settings can't be used".into(),
        (None, Ok(_)) => "the media server has a problem".into(),
    }
}

impl Store {
    /// The folders of recordings that aren't stored.
    fn folders(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.runner.dir()) else { return vec![] };
        entries.filter_map(|e| Some(e.ok()?.path())).filter(|d| d.join("recording.json").is_file() && d.join(OWNER_FILE).is_file() && !d.join(STORED).exists()).collect()
    }

    fn ready(&self, dir: &Path, earlier: bool) -> bool {
        if earlier {
            return true;
        }
        let last = read::<wire::Egress>(&dir.join("recording.json")).is_ok_and(|e| matches!(e.status, wire::EgressStatus::Complete | wire::EgressStatus::Failed));
        last && (salvage::parts(dir).is_empty() || salvage::changed(dir).elapsed().is_ok_and(|quiet| quiet > QUIET))
    }

    async fn store(&self, dir: &Path, owner: &Owner, place: &Place) -> Result<()> {
        let mut egress: wire::Egress = read(&dir.join("recording.json"))?;
        let cut_off = !matches!(egress.status, wire::EgressStatus::Complete | wire::EgressStatus::Failed);
        salvage::finish(self.runner.ffmpeg(), dir, &mut egress).await;
        // Of what it lists, what's there.
        let files = egress.files.get_or_insert_with(Vec::new);
        files.retain_mut(|f| match std::fs::metadata(dir.join(name_of(f))) {
            Ok(m) => {
                f.bytes = i64::try_from(m.len()).ok();
                m.len() > 0
            }
            Err(_) => false,
        });
        if cut_off {
            // It's known now, and stays right if storing it takes a few tries.
            tracing::warn!(egress = %egress.egress_id, files = files.len(), "a recording was cut off; what there is of it is kept");
            self.report(owner, &egress, Storage::Pending, None, None);
        }
        std::fs::write(dir.join("recording.json"), serde_json::to_vec_pretty(&egress)?)?;
        let names: Vec<String> = egress.files.iter().flatten().map(|f| name_of(f).to_owned()).collect();
        if !names.is_empty() {
            let bucket = place.bucket()?;
            for name in names.iter().map(String::as_str).chain(["recording.json"]) {
                bucket.put(&place.key(&owner.project, &egress.egress_id, name), &dir.join(name), content_type(name), &owner.room).await.with_context(|| name.to_owned())?;
            }
        }
        tracing::info!(egress = %egress.egress_id, files = names.len(), bucket = place.id, "recording stored");
        if names.is_empty() {
            self.report(owner, &egress, Storage::None, None, None);
        } else {
            self.report(owner, &egress, Storage::Stored, Some(place), None);
        }
        if salvage::parts(dir).is_empty() {
            tokio::fs::remove_dir_all(dir).await?;
        } else {
            // Parts nobody could join: for a person to look at.
            tracing::error!(dir = %dir.display(), "recording stored, but not all of its parts could be read; they are kept");
            tokio::fs::write(dir.join(STORED), "").await?;
        }
        Ok(())
    }

    /// Delete one that has waited for a bucket for `longest`: whether it did.
    fn homeless(&self, dir: &Path, owner: &Owner, longest: Duration) -> bool {
        if salvage::changed(dir).elapsed().map_or(true, |waited| waited < longest) {
            return false;
        }
        let egress = read::<wire::Egress>(&dir.join("recording.json"));
        if let Err(e) = std::fs::remove_dir_all(dir) {
            tracing::error!(dir = %dir.display(), "a recording nobody has a bucket for couldn't be deleted: {e}");
            return false;
        }
        tracing::warn!(egress = %name(dir), project = owner.project, "recording deleted: its project had no bucket for 30 days");
        if let Ok(mut egress) = egress {
            egress.status = wire::EgressStatus::Failed;
            egress.error = Some("deleted from the media server: the project had no bucket for 30 days".into());
            egress.files = None;
            self.report(owner, &egress, Storage::None, None, None);
        }
        true
    }

    /// Tell the console that it isn't stored yet, and why.
    fn waits(&self, dir: &Path, owner: &Owner, place: Option<&Place>, why: &str) {
        if let Ok(egress) = read::<wire::Egress>(&dir.join("recording.json")) {
            self.report(owner, &egress, Storage::Pending, place, Some(why));
        }
    }

    fn report(&self, owner: &Owner, egress: &wire::Egress, storage: Storage, place: Option<&Place>, why: Option<&str>) {
        if let Some(out) = &self.reports {
            let mut report = Report::new(&owner.project, &owner.room, None, egress, storage);
            report.bucket = place.and_then(|p| p.id.clone());
            report.storage_error = why.map(str::to_owned);
            out.send(report);
        }
    }
}

/// What a recording's file is, by its name.
pub fn content_type(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some("webm") => "video/webm",
        Some("mp4") => "video/mp4",
        Some("jsonl") => "application/x-ndjson",
        _ => "application/json",
    }
}

fn name(dir: &Path) -> String {
    dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

fn read<T: serde::de::DeserializeOwned>(file: &Path) -> Result<T> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("in {}", file.display()))
}

#[cfg(test)]
#[path = "recordings_tests.rs"]
mod tests;
