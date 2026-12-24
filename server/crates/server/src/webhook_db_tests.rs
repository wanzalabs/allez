//! Against a real Postgres, when `ALLEZ_TEST_DATABASE_URL` names one (a
//! user that may create schemas). Skipped without it. The functions here are
//! the smallest that keep the contract; the console's own have its tests.

use std::sync::Mutex;

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use tokio_postgres::NoTls;

use super::*;

/// As in `keys_db_tests`: sealed by the console, for `k_vector` of `p_vector`.
const SECRETS_KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
const STORED: &str = "v1.5O2EIx16X5for3Mg.VDNQfiUmvYGbjYt6fYVSbIGBUHkPwBeXkRmabp7DPg9ySy6W2udP2PaC4o-p1BwWOOKEdZM";
const SECRET: &[u8] = b"sk_test-vector-0123456789abcdefghijkl";

const CONSOLE: &str = "
CREATE TABLE queue (delivery bigint GENERATED ALWAYS AS IDENTITY, event text UNIQUE, project text, endpoint text DEFAULT 'k_vector', secrets text[], body text, attempts integer DEFAULT 0, due timestamptz DEFAULT now(), done boolean DEFAULT false);
CREATE TABLE attempts (id text PRIMARY KEY, delivery bigint, attempt integer, status integer, error text, response text);
CREATE FUNCTION allez_record_webhooks(events jsonb) RETURNS integer LANGUAGE plpgsql AS $$ BEGIN
  INSERT INTO queue (event, project, secrets, body) SELECT e->>'id', e->>'project', ARRAY['STORED'], e->>'body' FROM jsonb_array_elements(events) e ON CONFLICT DO NOTHING;
  PERFORM pg_notify('allez_webhooks', ''); RETURN 1;
END $$;
CREATE FUNCTION allez_take_webhooks(most integer) RETURNS TABLE (delivery bigint, attempt integer, event text, project text, endpoint text, url text, secrets text[], body text) LANGUAGE sql AS $$
  UPDATE queue q SET attempts = attempts + 1, due = now() + interval '1 minute' WHERE q.delivery IN (SELECT delivery FROM queue WHERE NOT done AND due <= now() ORDER BY delivery LIMIT most FOR UPDATE SKIP LOCKED)
  RETURNING q.delivery, q.attempts, q.event, q.project, q.endpoint, 'URL', q.secrets, q.body $$;
CREATE FUNCTION allez_record_webhook_attempts(list jsonb) RETURNS integer LANGUAGE plpgsql AS $$ BEGIN
  INSERT INTO attempts SELECT a->>'id', (a->>'delivery')::bigint, (a->>'attempt')::integer, (a->>'status')::integer, a->>'error', a->>'response' FROM jsonb_array_elements(list) a ON CONFLICT DO NOTHING;
  UPDATE queue q SET done = (a->>'status')::integer = 200, due = now() FROM jsonb_array_elements(list) a WHERE q.delivery = (a->>'delivery')::bigint AND q.attempts = (a->>'attempt')::integer AND a->>'status' IS NOT NULL;
  RETURN 1;
END $$;";

/// Every request: headers, body, when, and whether another was running.
type Seen = Arc<Mutex<Vec<(HeaderMap, String)>>>;

/// Refuses the first `refuse` requests.
async fn receiver(refuse: usize) -> (String, Seen) {
    let seen: Seen = Arc::default();
    let log = seen.clone();
    let app = axum::Router::new().route(
        "/hook",
        post(move |headers: HeaderMap, body: String| async move {
            let mut log = log.lock().unwrap();
            log.push((headers, body));
            if log.len() <= refuse { (StatusCode::SERVICE_UNAVAILABLE, "not now") } else { (StatusCode::OK, "thanks") }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

fn event(id: &str) -> wire::WebhookEvent {
    let data = wire::WhRoom { room_id: "lobby".into(), started_at: 1, ended_at: None, reason: None };
    wire::WebhookEvent { id: id.into(), r#type: wire::WebhookType::RoomStarted, created_at: 1_798_243_140_000, app: "p_vector".into(), data: wire::WebhookEventData::WhRoom(data) }
}

struct Console {
    admin: Client,
    schema: String,
    database: tokio_postgres::Config,
    spool: std::path::PathBuf,
}

impl Console {
    async fn new(name: &str, hook: &str) -> Option<Self> {
        let Ok(url) = std::env::var("ALLEZ_TEST_DATABASE_URL") else {
            eprintln!("skipped: ALLEZ_TEST_DATABASE_URL is not set");
            return None;
        };
        let schema = format!("hooks_{name}_{}", std::process::id());
        let (admin, connection) = tokio_postgres::connect(&url, NoTls).await.unwrap();
        tokio::spawn(connection);
        admin.batch_execute(&format!("CREATE SCHEMA {schema}; SET search_path = {schema}; {}", CONSOLE.replace("STORED", STORED).replace("URL", hook))).await.unwrap();
        let mut database = pg::config("URL", &url).unwrap();
        database.options(format!("-c search_path={schema}")).application_name(&schema);
        let spool = std::env::temp_dir().join(format!("allez-{schema}"));
        let _ = std::fs::remove_dir_all(&spool);
        Some(Self { admin, schema, database, spool })
    }

    fn server(&self, private: bool) -> WebhookDb {
        let config = Config { database: self.database.clone(), secrets: SecretsKey::from_base64(SECRETS_KEY).unwrap(), outbound: Outbound::new(private).unwrap() };
        start(config, &self.spool).unwrap()
    }

    /// The attempts at an event: status, error, response.
    async fn attempts(&self, event: &str) -> Vec<(Option<i32>, Option<String>, String)> {
        let rows = self.admin.query("SELECT a.status, a.error, a.response FROM attempts a JOIN queue q USING (delivery) WHERE q.event = $1 ORDER BY a.attempt", &[&event]).await.unwrap();
        rows.iter().map(|r| (r.get(0), r.get(1), r.get(2))).collect()
    }

    async fn until_attempts(&self, event: &str, n: usize) -> Vec<(Option<i32>, Option<String>, String)> {
        for _ in 0..1000 {
            let found = self.attempts(event).await;
            if found.len() >= n {
                return found;
            }
            sleep(Duration::from_millis(10)).await;
        }
        panic!("never: {n} attempts at {event}, only {:?}", self.attempts(event).await);
    }

    async fn done(self) {
        self.admin.batch_execute(&format!("DROP SCHEMA {} CASCADE", self.schema)).await.unwrap();
        let _ = std::fs::remove_dir_all(&self.spool);
    }
}

#[tokio::test]
async fn delivers_signed_until_taken_through_a_lost_connection() {
    let (url, seen) = receiver(1).await;
    let Some(console) = Console::new("deliver", &url).await else { return };
    let sink = console.server(true);
    // Not a console's project.
    sink.send(&ProjectId::default_project(), "rs_1", event("ev_default"));
    sink.send(&ProjectId::new("p_vector"), "rs_1", event("ev_1"));
    let attempts = console.until_attempts("ev_1", 2).await;
    assert_eq!(attempts, [(Some(503), None, "not now".into()), (Some(200), None, "thanks".into())]);
    let got = seen.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "and nothing for the default project");
    for (headers, body) in &got {
        assert_eq!(body, &serde_json::to_string(&event("ev_1")).unwrap(), "the same bytes");
        assert_eq!(headers["allez-event-id"], "ev_1");
        let sent = headers["allez-signature"].to_str().unwrap();
        let t: u64 = sent.strip_prefix("t=").unwrap().split(',').next().unwrap().parse().unwrap();
        assert_eq!(sent, signature(&[SECRET], t, body.as_bytes()));
        assert!(now_ms() / 1000 - t < 60);
    }
    // The database drops everyone: what happens next still arrives.
    let dropped = console.admin.execute("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE application_name = $1", &[&console.schema]).await.unwrap();
    assert!(dropped >= 1);
    sink.send(&ProjectId::new("p_vector"), "rs_1", event("ev_2"));
    assert_eq!(console.until_attempts("ev_2", 1).await[0].0, Some(200));
    console.done().await;
}

#[tokio::test]
async fn two_servers_share_the_work_and_send_nothing_twice() {
    let (url, seen) = receiver(0).await;
    let Some(console) = Console::new("share", &url).await else { return };
    let servers = [console.server(true), { sleep(Duration::from_millis(50)).await; console.server(true) }];
    for i in 0..200 {
        servers[i % 2].send(&ProjectId::new("p_vector"), "rs_1", event(&format!("ev_{i}")));
    }
    for i in 0..200 {
        console.until_attempts(&format!("ev_{i}"), 1).await;
    }
    sleep(Duration::from_millis(200)).await;
    let ids: std::collections::HashSet<_> = seen.lock().unwrap().iter().map(|(h, _)| h["allez-event-id"].to_str().unwrap().to_owned()).collect();
    assert_eq!((ids.len(), seen.lock().unwrap().len()), (200, 200));
    console.done().await;
}

#[tokio::test]
async fn never_reaches_inside_and_never_sends_unsigned() {
    let (url, seen) = receiver(0).await;
    let Some(console) = Console::new("inside", &url.replace("http://127.0.0.1", "https://localhost")).await else { return };
    let sink = console.server(false);
    sink.send(&ProjectId::new("p_vector"), "rs_1", event("ev_in"));
    assert_eq!(console.until_attempts("ev_in", 1).await[0], (None, Some("blocked".into()), String::new()));
    // Its secret was sealed for another project: no request at all.
    sink.send(&ProjectId::new("p_other"), "rs_1", event("ev_other"));
    sleep(Duration::from_millis(500)).await;
    assert_eq!(console.attempts("ev_other").await, []);
    assert!(seen.lock().unwrap().is_empty());
    console.done().await;
}
