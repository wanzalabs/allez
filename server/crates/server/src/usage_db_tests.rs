//! Against a real Postgres, when `ALLEZ_TEST_DATABASE_URL` names one (a
//! user that may create schemas). Skipped without it.

use std::time::Duration;

use tokio::time::sleep;
use tokio_postgres::NoTls;

use super::*;
use crate::outbox::{waiting, write};
use crate::pg;

fn record(id: &str, room: &str) -> UsageRecord {
    UsageRecord { id: id.into(), project: "p_ann".into(), room: room.into(), session: "rs_1".into(), from_ms: 1_798_243_140_000, to_ms: 1_798_243_200_000, video_minutes: 2.0, audio_minutes: 0.5, data_minutes: 0.0, egress_minutes: 1.0, bytes_out: 1_000, last: false }
}

#[tokio::test]
async fn records_survive_an_outage_a_restart_and_a_bad_neighbour() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else {
        eprintln!("skipped: ALLEZ_TEST_DATABASE_URL is not set");
        return;
    };
    let schema = format!("usage_{}", std::process::id());
    let spool = std::env::temp_dir().join(format!("allez-usage-spool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&spool);
    let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin.batch_execute(&format!("CREATE SCHEMA {schema}; SET search_path = {schema}; CREATE TABLE taken (id text PRIMARY KEY, room text)")).await.unwrap();
    let mut database = pg::config("URL", &url).unwrap();
    database.options(format!("-c search_path={schema}")).application_name(&schema);
    let taken = || async { admin.query("SELECT id FROM taken ORDER BY id", &[]).await.unwrap().iter().map(|r| r.get::<_, String>(0)).collect::<Vec<_>>() };
    let until = |want: &'static [&'static str]| async move {
        for _ in 0..800 {
            if taken().await == want {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never: {want:?}, only {:?}", taken().await);
    };

    // The console isn't ready (no function yet): kept on disk.
    let sink = start(database.clone(), spool.clone()).unwrap();
    sink.record(record("us_1", "lobby"));
    for _ in 0..500 {
        if waiting(&spool).len() == 1 {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(waiting(&spool).len(), 1, "spooled while it can't be sent");
    // This server stops; a crash left one more file, already half known.
    drop(sink);
    write(&spool, &[record("us_1", "lobby"), record("us_2", "lobby")]).await.unwrap();
    admin.batch_execute("CREATE FUNCTION allez_record_usage(records jsonb) RETURNS integer LANGUAGE sql AS $$ WITH a AS (INSERT INTO taken SELECT r->>'id', r->>'room' FROM jsonb_array_elements(records) r ON CONFLICT DO NOTHING RETURNING 1) SELECT count(*)::integer FROM a $$").await.unwrap();

    // The next one sends what was left, each record once.
    let sink = start(database, spool.clone()).unwrap();
    until(&["us_1", "us_2"]).await;

    // Cut off: the next record arrives on a new connection.
    admin.execute("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = $1", &[&schema]).await.unwrap();
    sink.record(record("us_3", "lobby"));
    until(&["us_1", "us_2", "us_3"]).await;

    // Postgres can't store a NUL: that record is set aside, its neighbours aren't.
    write(&spool, &[record("us_4", "lobby"), record("us_5", "bad\0room"), record("us_6", "lobby")]).await.unwrap();
    sink.record(record("us_7", "lobby"));
    until(&["us_1", "us_2", "us_3", "us_4", "us_6", "us_7"]).await;
    for _ in 0..500 {
        if waiting(&spool).is_empty() {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }
    assert!(waiting(&spool).is_empty(), "nothing left to send");
    let refused: Vec<_> = std::fs::read_dir(spool.join("refused")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    assert!(refused.len() == 1 && refused[0].contains("us_5"), "{refused:?}");

    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
    std::fs::remove_dir_all(&spool).unwrap();
}
