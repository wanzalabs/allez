//! A project's own bucket, against a real Postgres and a real S3 server
//! where there are ones (`keys_db_tests`, `s3_tests`).

use std::time::Duration;

use tokio_postgres::NoTls;

use super::*;
use crate::egress::{FfmpegRunner, OWNER_FILE};
use allez_engine::egress::EgressRunner as _;
use crate::recordings::{self, Report, Storage, Store};
use crate::{outbox, pg};

/// 32 bytes of 7: as the console's tests seal with.
const SECRETS_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..600 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never: {what}");
}

/// A schema with the view (a table here), and settings that find it.
async fn database(url: &str, name: &str) -> (tokio_postgres::Client, tokio_postgres::Config, String) {
    let schema = format!("{name}_{}", std::process::id());
    let (admin, connection) = tokio_postgres::connect(url, NoTls).await.unwrap();
    tokio::spawn(connection);
    admin.batch_execute(&format!("CREATE SCHEMA {schema}; SET search_path = {schema}; CREATE TABLE allez_buckets (id text, project text, url text, region text, prefix text, key_id text, secret text, in_use boolean)")).await.unwrap();
    let mut config = pg::config("URL", url).unwrap();
    config.options(format!("-c search_path={schema}"));
    (admin, config, schema)
}

/// As the console's `encryptSecret`.
fn seal(secret: &str, id: &str, project: &str) -> String {
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use base64::Engine as _;
    use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &STANDARD.decode(SECRETS_KEY).unwrap()).unwrap());
    let mut data = secret.as_bytes().to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key([1; 12]), Aad::from(format!("{project}/{id}")), &mut data).unwrap();
    format!("v1.{}.{}", URL_SAFE_NO_PAD.encode([1; 12]), URL_SAFE_NO_PAD.encode(data))
}

/// The view's row for a bucket, sealed as the console does.
async fn insert(admin: &tokio_postgres::Client, id: &str, project: &str, url: &str, prefix: &str, key: (&str, &str), in_use: bool) {
    let sealed = seal(key.1, id, project);
    admin.execute("INSERT INTO allez_buckets VALUES ($1, $2, $3, 'us-east-1', $4, $5, $6, $7)", &[&id, &project, &url, &prefix, &key.0, &sealed, &in_use]).await.unwrap();
    admin.batch_execute("NOTIFY allez_buckets").await.unwrap();
}

#[tokio::test]
async fn a_project_has_its_own_or_none() {
    let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else { return };
    let (admin, config, schema) = database(&url, "buckets").await;
    let mut buckets = Buckets::new(Some(Bucket::new("http://127.0.0.1:1/ours", "r", "k", "s").unwrap()));
    buckets.follow(config, SecretsKey::from_base64(SECRETS_KEY).unwrap(), false).await.unwrap();
    let of = |project: &str| buckets.of(project).unwrap();
    let none = |project: &str| buckets.of(project).is_none() && buckets.missing(project) && buckets.stores(project);
    let ids = |project: &str| buckets.all(project).into_iter().map(|p| p.id).collect::<Vec<_>>();
    // The operator's is for the operator's own project, and no one else's.
    assert_eq!((of("default").id, of("default").key("default", "eg_1", "x")), (None, "default/eg_1/x".to_owned()));
    assert!(none("p_a") && ids("p_a").is_empty() && !buckets.missing("default"));
    // Nothing starts that couldn't be kept.
    let mut runner = FfmpegRunner::new("ffmpeg".into(), std::env::temp_dir());
    runner.buckets = buckets.clone();
    assert!(runner.may_record("p_a").unwrap_err().contains("no bucket"));
    assert!(runner.may_record("default").is_ok());

    insert(&admin, "st_1", "p_a", "https://one.example.com", "calls/", ("k", "hush-hush"), true).await;
    insert(&admin, "st_0", "p_a", "https://old.example.com", "", ("k", "hush-hush"), false).await;
    until("both", || ids("p_a").len() == 2).await;
    assert_eq!(ids("p_a"), [Some("st_1".into()), Some("st_0".into())]);
    assert_eq!(of("p_a").key("p_a", "eg_1", "x"), "calls/p_a/eg_1/x");
    assert!(of("p_a").bucket().is_ok());
    assert!(!format!("{buckets:?}").contains("hush"), "the secret stays out of logs");
    // Another project's is its own business.
    assert!(none("p_b") && runner.may_record("p_a").is_ok());

    // Inside this network, http, or with a secret that isn't its own: not
    // used, and not the operator's instead.
    let changes = buckets.changes();
    insert(&admin, "st_2", "p_b", "https://169.254.169.254/latest", "", ("k", "s"), true).await;
    insert(&admin, "st_3", "p_c", "http://three.example.com", "", ("k", "s"), true).await;
    admin.batch_execute("INSERT INTO allez_buckets SELECT 'st_4', 'p_d', url, region, prefix, key_id, secret, true FROM allez_buckets WHERE id = 'st_1'; NOTIFY allez_buckets").await.unwrap();
    until("all", || ["p_b", "p_c", "p_d"].iter().all(|p| buckets.of(p).is_some())).await;
    assert!(["p_b", "p_c", "p_d"].iter().all(|p| of(p).bucket().is_err()));
    assert!(buckets.changes() > changes);

    // A name that leads inside is refused as the connection is made.
    insert(&admin, "st_5", "p_e", "https://localhost:9/b", "", ("k", "s"), true).await;
    until("the name", || buckets.of("p_e").is_some()).await;
    let error = of("p_e").bucket().unwrap().room_of("x").await.unwrap_err();
    assert_eq!(error.to_string(), "storage not reached: blocked");

    // Disconnected: nowhere again.
    admin.batch_execute("DELETE FROM allez_buckets; NOTIFY allez_buckets").await.unwrap();
    until("none", || none("p_a")).await;
    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
}

#[tokio::test]
async fn a_recording_waits_for_its_bucket_and_goes_there() {
    let (Ok(database_url), Some(ours)) = (std::env::var("ALLEZ_TEST_DATABASE_URL"), s3::tests::real()) else { return };
    let var = |name: &str| std::env::var(format!("ALLEZ_TEST_STORAGE_{name}")).unwrap();
    let (admin, config, schema) = database(&database_url, "buckets_wait").await;
    let root = std::env::temp_dir().join(format!("allez-buckets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (egress, spool) = (root.join("egress"), root.join("spool"));
    let [theirs, others, homeless] = ["own", "not", "none"].map(|n| format!("eg_{n}{}", std::process::id()));
    for (id, project) in [(&theirs, "p_own"), (&others, "default"), (&homeless, "p_none")] {
        let dir = egress.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(OWNER_FILE), format!(r#"{{"project":"{project}","room":"lobby"}}"#)).unwrap();
        std::fs::write(dir.join("recording.json"), format!(r#"{{"egress_id":"{id}","room_id":"lobby","type":"track","status":"complete","started_at":1,"ended_at":2,"files":[{{"url":"/x/camera-t1.webm","kind":"track"}}]}}"#)).unwrap();
        std::fs::write(dir.join("camera-t1.webm"), "video").unwrap();
    }
    // The key's secret is wrong at first.
    insert(&admin, "st_own", "p_own", &var("URL"), "in/here/", (&var("KEY_ID"), "wrong"), true).await;
    let mut runner = FfmpegRunner::new("ffmpeg".into(), egress.clone());
    runner.buckets = Buckets::new(Some(ours.clone()));
    runner.buckets.follow(config, SecretsKey::from_base64(SECRETS_KEY).unwrap(), true).await.unwrap();
    let nowhere = outbox::Destination { database: pg::config("URL", "postgres://me@127.0.0.1:1/none").unwrap(), function: "f", spool: spool.clone(), what: "recordings" };
    recordings::start(Store { runner: runner.clone(), reports: Some(Arc::new(outbox::start(nowhere).unwrap())) });
    let told = |id: &str| -> Vec<Report> { outbox::waiting(&spool).iter().flat_map(|f| serde_json::from_slice::<Vec<Report>>(&std::fs::read(f).unwrap()).unwrap()).filter(|r| r.id == id).collect() };

    // The operator's isn't held up; this one's stays here, and says why.
    until("the other one stored", || !egress.join(&others).exists()).await;
    until("the reason", || !told(&theirs).is_empty()).await;
    assert!(egress.join(&theirs).join("camera-t1.webm").exists());
    assert_eq!(ours.room_of(&format!("p_own/{theirs}/camera-t1.webm")).await.unwrap(), None);
    // Tried again meanwhile, but the same trouble is said once.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let first = told(&theirs);
    // Nor does one without a bucket go to anybody else's.
    let alone = told(&homeless);
    assert_eq!(alone.iter().map(|r| (r.storage, r.bucket.as_deref(), r.storage_error.as_deref())).collect::<Vec<_>>(), [(Storage::Pending, None, Some("no bucket"))]);
    assert!(egress.join(&homeless).join("camera-t1.webm").exists());
    assert_eq!(ours.room_of(&format!("p_none/{homeless}/camera-t1.webm")).await.unwrap(), None);
    assert_eq!(first.iter().map(|r| (r.storage, r.bucket.as_deref(), r.storage_error.as_deref())).collect::<Vec<_>>(), [(Storage::Pending, Some("st_own"), Some("storage answered 403 SignatureDoesNotMatch"))]);

    // The right one: at once, not after the next pause.
    admin.batch_execute("DELETE FROM allez_buckets").await.unwrap();
    insert(&admin, "st_own", "p_own", &var("URL"), "in/here/", (&var("KEY_ID"), &var("SECRET")), true).await;
    until("stored", || !egress.join(&theirs).exists()).await;
    until("told", || told(&theirs).len() == 2).await;
    // It gets one.
    insert(&admin, "st_none", "p_none", &var("URL"), "late/", (&var("KEY_ID"), &var("SECRET")), true).await;
    until("that one too", || !egress.join(&homeless).exists()).await;
    assert_eq!(ours.room_of(&format!("late/p_none/{homeless}/camera-t1.webm")).await.unwrap().as_deref(), Some("lobby"));
    let last = told(&theirs).pop().unwrap();
    assert_eq!((last.storage, last.bucket.as_deref(), last.storage_error), (Storage::Stored, Some("st_own"), None));
    assert_eq!(ours.room_of(&format!("in/here/p_own/{theirs}/camera-t1.webm")).await.unwrap().as_deref(), Some("lobby"));
    let other = told(&others).pop().unwrap();
    assert_eq!((other.storage, other.bucket), (Storage::Stored, None));

    admin.batch_execute(&format!("DROP SCHEMA {schema} CASCADE")).await.unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}
