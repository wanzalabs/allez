//! Against a real Postgres, when `ALLEZ_TEST_DATABASE_URL` names one (a
//! user that may create schemas). Skipped without it.

use std::time::Duration;

use allez_domain::{CohostMode, Recorded};
use tokio_postgres::NoTls;

use super::*;

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

#[test]
fn a_field_it_doesnt_know_is_refused_not_dropped() {
    let refused = |json: &str| format!("{:#}", parse(json, &Policy::default()).unwrap_err());
    assert!(refused(r#"{"max_minutes": 5}"#).contains("max_minutes"));
    assert!(refused(r#"{"recording": {"auto": true, "quality": "low"}}"#).contains("recording.quality"));
    assert!(refused(r#"{"auto_create": false}"#).contains("auto_create"));
    assert!(parse(r#"{"max_cohosts": null, "recording": {"auto": true, "who": "hosts"}}"#, &Policy::default()).is_ok());
}

#[tokio::test]
async fn projects_have_their_own_and_a_bad_one_changes_nothing() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else {
        eprintln!("skipped: ALLEZ_TEST_DATABASE_URL is not set");
        return;
    };
    let schema = format!("defaults_{}", std::process::id());
    let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin.batch_execute(&format!("CREATE SCHEMA {schema}; SET search_path = {schema}; CREATE TABLE allez_room_defaults (project text, policy jsonb)")).await.unwrap();
    let mut config: tokio_postgres::Config = url.parse().unwrap();
    config.options(format!("-c search_path={schema}"));
    let mut server = Policy::default();
    server.chat.tail = 7;
    let defaults = follow(config, server).await.unwrap();
    let of = |project: &str| defaults.policy(&ProjectId::new(project));
    assert_eq!(of("p_a"), None, "the server's");

    admin
        .batch_execute(r#"INSERT INTO allez_room_defaults VALUES
            ('p_a', '{"max_participants": 5, "cohost_mode": "closed", "max_cohosts": 0, "recording": {"auto": true, "who": "hosts"}}'),
            ('p_b', '{"max_participants": 9, "recording": {"auto": false}}'),
            ('default', '{"max_participants": 1}'), ('p_bad', '{"max_people": 1}');
            NOTIFY allez_room_defaults"#)
        .await
        .unwrap();
    until("the new ones", || of("p_a").is_some()).await;
    let a = of("p_a").unwrap();
    assert_eq!((a.limits.max_participants, a.limits.max_publishers, a.cohost.mode, a.recording.unwrap().who), (5, 1, CohostMode::Closed, Recorded::Hosts));
    assert_eq!(a.chat.tail, 7, "what it doesn't say is the server's");
    assert_eq!(of("p_b").unwrap().recording, None);
    assert_eq!((of("default"), of("p_bad")), (None, None));

    // Unusable now: its limit stays. Others change as usual.
    admin.batch_execute(r#"UPDATE allez_room_defaults SET policy = '{"state_schema": {}}' WHERE project = 'p_a'; UPDATE allez_room_defaults SET policy = '{"max_participants": 10}' WHERE project = 'p_b'; NOTIFY allez_room_defaults"#).await.unwrap();
    until("the change", || of("p_b").unwrap().limits.max_participants == 10).await;
    assert_eq!(of("p_a").unwrap().limits.max_participants, 5);

    // Deleted: the server's again.
    admin.batch_execute("DELETE FROM allez_room_defaults WHERE project = 'p_a'; NOTIFY allez_room_defaults").await.unwrap();
    until("gone", || of("p_a").is_none()).await;
    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
}
