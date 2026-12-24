//! Against a real Postgres, when `ALLEZ_TEST_DATABASE_URL` names one (a
//! schema of its own, dropped after).

use allez_domain::ProjectId;
use tokio_postgres::NoTls;

use super::*;

fn used(now: usize, peak: usize, refused: u64) -> Usage {
    Usage { now, peak, refused }
}

#[test]
fn hours_add_up_and_wait_for_the_database() {
    let mut hours = Hours { server: "s".into(), ..Hours::default() };
    let q = |u| vec![("q".to_owned(), Limit::Rooms, u)];
    hours.add(HOUR_MS + 5, q(used(2, 3, 1)));
    hours.add(HOUR_MS + 9, q(used(1, 2, 4)));
    let of = |h: &Hours| h.records().into_iter().map(|r| (r.hour_ms / HOUR_MS, r.now, r.peak, r.refused)).collect::<Vec<_>>();
    assert_eq!(of(&hours), [(1, 1, 3, 5)]);
    // Never taken: it goes with the next hour's, and nobody is in it now.
    hours.add(2 * HOUR_MS, q(used(1, 1, 0)));
    assert_eq!(of(&hours), [(1, 0, 3, 5), (2, 1, 1, 0)]);
    hours.sent(2 * HOUR_MS);
    assert_eq!(of(&hours), [(2, 1, 1, 0)]);
    hours.add((3 + KEEP_HOURS) * HOUR_MS, vec![]);
    assert!(of(&hours).is_empty(), "not for ever");
}

#[tokio::test]
async fn follows_the_view_and_reports() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else {
        eprintln!("skipped: ALLEZ_TEST_DATABASE_URL is not set");
        return;
    };
    let schema = format!("limits_{}", std::process::id());
    let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin
        .batch_execute(&format!(
            "CREATE SCHEMA {schema}; SET search_path = {schema};
             CREATE TABLE allez_limits (project text, quota text, max_participants integer, max_rooms integer, max_egress integer);
             INSERT INTO allez_limits VALUES ('p_a', 'org', 2, 1, NULL), ('p_b', 'org', 2, 1, NULL), ('default', 'org', 0, 0, 0);
             CREATE TABLE got (records jsonb);
             CREATE FUNCTION allez_record_limits(records jsonb) RETURNS void LANGUAGE sql AS 'INSERT INTO {schema}.got VALUES (records)'"
        ))
        .await
        .unwrap();
    let mut config: tokio_postgres::Config = url.parse().unwrap();
    config.options(format!("-c search_path={schema}"));

    let mut source = Source { quotas: Quotas::default() };
    let quotas = source.quotas.clone();
    let connection = follow::connect(&config, &mut source).await.unwrap();
    follow::keep(config.clone(), source, connection);
    let current = Current(quotas);
    let quota = |p: &str| current.quota(&ProjectId::new(p));
    assert_eq!(quota("p_a"), Some(Quota { id: "org".into(), participants: Some(2), rooms: Some(1), egress: None }));
    assert_eq!((quota("p_a") == quota("p_b"), quota("default"), quota("p_new")), (true, None, None));

    admin.batch_execute("UPDATE allez_limits SET max_participants = 5 WHERE project = 'p_a'; NOTIFY allez_limits").await.unwrap();
    for _ in 0..100 {
        if quota("p_a").unwrap().participants == Some(5) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(quota("p_a").unwrap().participants, Some(5));

    let mut hours = Hours { server: "s".into(), ..Hours::default() };
    hours.add(HOUR_MS, vec![("org".into(), Limit::Egress, used(1, 2, 3))]);
    send(&config, &mut None, &hours.records()).await.unwrap();
    let got: String = admin.query_one("SELECT records::text FROM got", &[]).await.unwrap().get(0);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&got).unwrap(), serde_json::json!([{ "server": "s", "quota": "org", "limit": "egress", "hour_ms": HOUR_MS, "now": 1, "peak": 2, "refused": 3 }]));
    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
}
