//! Against a real Postgres, when `ALLEZ_TEST_DATABASE_URL` names one (a
//! user that may create schemas). Skipped without it.

use allez_auth::{Claims, KeyStore, TokenVerifier as _};
use std::time::Duration;
use tokio::time::sleep;
use tokio_postgres::NoTls;

use super::*;

/// 32 bytes of 7, and the console's own test vector sealed with it (the
/// same one as `allez_auth`'s and the console's tests).
const SECRETS_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const STORED: &str = "v1.5O2EIx16X5for3Mg.VDNQfiUmvYGbjYt6fYVSbIGBUHkPwBeXkRmabp7DPg9ySy6W2udP2PaC4o-p1BwWOOKEdZM";
const SECRET: &[u8] = b"sk_test-vector-0123456789abcdefghijkl";

fn join_token() -> String {
    let claims = Claims { iss: "app".into(), sub: "ann".into(), name: None, room: "lobby".into(), role: "host".into(), caps: None, meta: None, iat: 0, exp: 4_000_000_000 };
    Hs256::key(ProjectId::new("p_vector"), Some("k_vector".into()), SECRET).unwrap().sign(&claims).unwrap()
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

#[test]
fn settings_are_checked_and_never_repeat_the_password() {
    let error = |url: &str, secret: &str| format!("{:?}", Config::new(url, secret).unwrap_err());
    let bad_url = error("postgres://me:hunter2@host:notaport/db", SECRETS_KEY);
    assert!(!bad_url.contains("hunter2"), "{bad_url}");
    assert!(error("postgres://me:hunter2@host/db", "short").contains("32 bytes"));
    let good = format!("{:?}", Config::new("postgres://me:hunter2@host/db", SECRETS_KEY).unwrap());
    assert!(!good.contains("hunter2") && !good.contains("BwcH"), "{good}");
}

#[tokio::test]
async fn follows_a_real_database_through_changes_and_an_outage() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else {
        eprintln!("skipped: ALLEZ_TEST_DATABASE_URL is not set");
        return;
    };
    // A schema of its own, found through the search path.
    let schema = format!("keys_{}", std::process::id());
    let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin.batch_execute(&format!("CREATE SCHEMA {schema}; SET search_path = {schema}; CREATE TABLE allez_keys (kid text, project text, secret text)")).await.unwrap();
    let mut config = Config::new(&url, SECRETS_KEY).unwrap();
    config.postgres.options(format!("-c search_path={schema}")).application_name(&schema);
    let insert = |kid: &str, project: &str, secret: &str| format!("INSERT INTO allez_keys VALUES ('{kid}', '{project}', '{secret}'); NOTIFY allez_keys");

    let store = KeyStore::single(b"0123456789abcdef0123456789abcdef").unwrap();
    follow(config, store.live()).await.unwrap();
    assert_eq!(store.len(), 1, "an empty console is fine: only the default key");
    let token = join_token();
    assert!(store.verify(&token).is_err());

    // Created: works without a restart, well before the 30 s re-read. Rows
    // that don't open, and one for the default project, are skipped.
    admin.batch_execute(&insert("k_broken", "p_vector", STORED)).await.unwrap();
    admin.batch_execute(&insert("k_default", "default", STORED)).await.unwrap();
    admin.batch_execute(&insert("k_vector", "p_vector", STORED)).await.unwrap();
    until("the new key", || store.verify(&token).is_ok()).await;
    assert_eq!(store.verify(&token).unwrap().project.as_str(), "p_vector");
    assert_eq!(store.len(), 2, "only the good row");

    // The database drops the server's connection: its keys go on working.
    let dropped = admin.execute("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = $1", &[&schema]).await.unwrap();
    assert_eq!(dropped, 1);
    assert!(store.verify(&token).is_ok());
    // Revoked while it's away: seen as soon as it's back, though only
    // unusable rows are left (that mustn't read as "keep the old keys").
    admin.batch_execute("DELETE FROM allez_keys WHERE kid = 'k_vector'; NOTIFY allez_keys").await.unwrap();
    until("the revocation", || store.verify(&token).is_err()).await;
    // And it listens again.
    admin.batch_execute(&insert("k_vector", "p_vector", STORED)).await.unwrap();
    until("the key again", || store.verify(&token).is_ok()).await;

    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
}

#[tokio::test]
async fn a_server_that_cant_read_its_keys_doesnt_start() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else { return };
    let schema = format!("keys_wrong_{}", std::process::id());
    let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin.batch_execute(&format!("CREATE SCHEMA {schema}")).await.unwrap();
    let config = |secret: &str| {
        let mut c = Config::new(&url, secret).unwrap();
        c.postgres.options(format!("-c search_path={schema}"));
        c
    };
    // No view at all: not a console's database.
    assert!(follow(config(SECRETS_KEY), LiveKeys::default()).await.is_err());
    // Keys there, but the wrong secrets key.
    admin.batch_execute(&format!("CREATE TABLE {schema}.allez_keys AS SELECT 'k_vector' AS kid, 'p_vector' AS project, '{STORED}' AS secret")).await.unwrap();
    let error = format!("{:?}", follow(config("CAgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAg="), LiveKeys::default()).await.unwrap_err());
    assert!(error.contains("ALLEZ_KEYS_SECRET"), "{error}");
    follow(config(SECRETS_KEY), LiveKeys::default()).await.unwrap();
    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
}
