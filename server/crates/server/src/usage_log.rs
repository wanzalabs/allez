//! Usage records on disk: one JSON line per record in
//! `<dir>/<project>/<YYYY-MM-DD>.jsonl` (UTC, by the window's end). An
//! append-only log for reports of what each project used. `usage_db` sends the same
//! records to a console's database.
//!
//! Writes happen off the rooms' tasks: a slow disk never blocks a room.

use std::io::Write as _;
use std::path::PathBuf;

use allez_engine::events::{UsageRecord, UsageSink};
use tokio::sync::mpsc;

/// The log's writer queue.
#[derive(Debug)]
pub struct UsageLog {
    tx: mpsc::UnboundedSender<UsageRecord>,
}

impl UsageSink for UsageLog {
    fn record(&self, record: UsageRecord) {
        let _ = self.tx.send(record);
    }
}

/// Start writing records under `dir`.
pub fn start(dir: PathBuf) -> std::io::Result<UsageLog> {
    std::fs::create_dir_all(&dir)?;
    let (tx, mut rx) = mpsc::unbounded_channel::<UsageRecord>();
    tracing::info!(dir = %dir.display(), "usage records on");
    tokio::spawn(async move {
        while let Some(record) = rx.recv().await {
            let dir = dir.clone();
            // A blocking write, off the async workers.
            let result = tokio::task::spawn_blocking(move || append(&dir, &record)).await;
            if let Ok(Err(e)) | Err(e) = result.map_err(std::io::Error::other) {
                tracing::warn!(error = %e, "usage record not written");
            }
        }
    });
    Ok(UsageLog { tx })
}

fn append(dir: &std::path::Path, record: &UsageRecord) -> std::io::Result<()> {
    // Project ids come from keys files or the console: keep them to a safe file name.
    let safe = record.project.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')) && !record.project.is_empty();
    let project = if safe { record.project.as_str() } else { "_invalid" };
    let folder = dir.join(project);
    std::fs::create_dir_all(&folder)?;
    let mut line = serde_json::to_vec(record).map_err(std::io::Error::other)?;
    line.push(b'\n');
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(folder.join(format!("{}.jsonl", utc_date(record.to_ms))))?;
    file.write_all(&line)
}

/// `YYYY-MM-DD` (UTC) of a Unix time in ms (Howard Hinnant's civil-from-days).
pub fn utc_date(ms: u64) -> String {
    let days = i64::try_from(ms / 86_400_000).unwrap_or(0);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(project: &str, to_ms: u64) -> UsageRecord {
        UsageRecord { id: "us_1".into(), project: project.into(), room: "lobby".into(), session: "rs_1".into(), from_ms: to_ms - 60_000, to_ms, video_minutes: 2.0, audio_minutes: 0.0, data_minutes: 0.0, egress_minutes: 1.0, bytes_out: 1_000, last: false }
    }

    #[test]
    fn dates_are_utc_days() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(951_782_400_000), "2000-02-29");
        assert_eq!(utc_date(1_798_243_199_999), "2026-12-25");
        assert_eq!(utc_date(1_798_243_200_000), "2026-12-26");
    }

    #[test]
    fn records_go_to_their_projects_daily_file() {
        let dir = std::env::temp_dir().join(format!("allez-usage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        append(&dir, &record("p_alice", 1_798_243_199_999)).unwrap();
        append(&dir, &record("p_alice", 1_798_243_199_999)).unwrap();
        append(&dir, &record("p_bob", 1_798_243_200_000)).unwrap();
        append(&dir, &record("../escape", 1_798_243_200_000)).unwrap();
        let alice = std::fs::read_to_string(dir.join("p_alice/2026-12-25.jsonl")).unwrap();
        assert_eq!(alice.lines().count(), 2);
        let line: serde_json::Value = serde_json::from_str(alice.lines().next().unwrap()).unwrap();
        assert_eq!((line["project"].as_str(), line["video_minutes"].as_f64(), line["bytes_out"].as_u64()), (Some("p_alice"), Some(2.0), Some(1_000)));
        assert!(dir.join("p_bob/2026-12-26.jsonl").is_file());
        assert!(dir.join("_invalid/2026-12-26.jsonl").is_file(), "an odd project id never leaves the folder");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
