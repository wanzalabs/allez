//! Server API requests to a console's Postgres: who asked for
//! what, how it was answered and how long that took. The contract, for any
//! console: a function `allez_record_requests(requests jsonb)` that takes
//! an array of `ApiRequest`s and ignores an `id` it already has.
//!
//! Never what was sent: bodies hold stream keys and people's data. Nor the
//! query, where a token may have been put by mistake.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use axum::http::{HeaderValue, Method, StatusCode, Uri};
use axum::response::Response;
use allez_protocol as wire;
use serde::{Deserialize, Serialize};

use crate::outbox::{self, Destination, Outbox};

/// The answer's header with the request's id, to look it up by.
pub const REQUEST_ID: &str = "x-request-id";
/// The caller was gone before the answer (nginx's number for it).
const HUNG_UP: u16 = 499;
/// Most refused requests kept per project and minute. A key's id isn't
/// secret (every viewer's token names it), so anyone can be refused in its
/// project's name; they mustn't be able to fill its log.
const REFUSED_PER_MINUTE: u32 = 60;
/// And of those whose key this server doesn't have, whatever they name.
const UNKNOWN_PER_MINUTE: u32 = 600;
/// Longer than any key's id.
const LONGEST_KEY: usize = 64;
/// Most characters of a path or a message.
const LONGEST: usize = 500;

/// One request to the Server API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApiRequest {
    pub id: String,
    /// Left out if refused for a `key` this server doesn't have, one that
    /// was revoked say: the console knows whose that was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The key it was signed with (or, if refused, that it named).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// When it came (server ms).
    pub at_ms: u64,
    pub method: String,
    pub path: String,
    /// The HTTP status, or 499: the caller hung up first.
    pub status: u16,
    pub duration_ms: u64,
    /// An error's code, `reason` and message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What an error answer leaves for the log (a response extension).
#[derive(Debug, Clone)]
pub struct Failed {
    pub code: wire::ErrorCode,
    pub reason: Option<String>,
    /// Without anything from the request's body.
    pub message: Option<String>,
}

/// Whose request it is.
#[derive(Debug, Clone)]
pub struct Whose {
    /// Unknown, if this server doesn't have the key.
    pub project: Option<String>,
    pub key: Option<String>,
}

/// How many were refused in this minute.
#[derive(Debug, Default)]
struct Refused {
    minute: u64,
    /// By project, or by the key it named.
    by: HashMap<String, u32>,
    unknown: u32,
}

/// The log, on its way to the console.
#[derive(Debug)]
pub struct ApiLog {
    out: Outbox<ApiRequest>,
    refused: Mutex<Refused>,
}

impl ApiLog {
    pub fn new(out: Outbox<ApiRequest>) -> Self {
        Self { out, refused: Mutex::default() }
    }

    /// A request that was let in. Say how it went with `Pending::answered`.
    pub fn begin(self: &Arc<Self>, id: &str, whose: Whose, method: &Method, uri: &Uri) -> Pending {
        let request = ApiRequest {
            id: id.to_owned(),
            project: whose.project,
            key: whose.key,
            at_ms: now_ms(),
            method: method.as_str().chars().take(20).collect(),
            path: uri.path().chars().take(LONGEST).collect(),
            status: HUNG_UP,
            duration_ms: 0,
            error: None,
            reason: None,
            message: None,
        };
        Pending { log: self.clone(), request, started: Instant::now() }
    }

    /// Whether there's room for one more refused request like this.
    pub fn takes_refused(&self, whose: &Whose) -> bool {
        let minute = now_ms() / 60_000;
        let mut refused = self.refused.lock().unwrap_or_else(PoisonError::into_inner);
        if refused.minute != minute {
            *refused = Refused { minute, ..Refused::default() };
        }
        let by = match (&whose.project, &whose.key) {
            (Some(project), _) => project,
            (None, Some(key)) => {
                refused.unknown += 1;
                if refused.unknown > UNKNOWN_PER_MINUTE || key.len() > LONGEST_KEY || !key.bytes().all(|b| b.is_ascii_graphic()) {
                    return false;
                }
                key
            }
            (None, None) => return false,
        };
        let n = refused.by.entry(by.clone()).or_default();
        *n += 1;
        *n <= REFUSED_PER_MINUTE
    }
}

/// A request being answered. Dropped before that, its caller hung up: the
/// server stops working on it, and the log says so.
#[derive(Debug)]
pub struct Pending {
    log: Arc<ApiLog>,
    request: ApiRequest,
    started: Instant,
}

impl Pending {
    /// `why` is for the log only, over the answer's own message.
    pub fn answered(mut self, response: &Response, why: Option<String>) {
        self.request.status = response.status().as_u16();
        if let Some(failed) = response.extensions().get::<Failed>() {
            self.request.error = serde_json::to_value(failed.code).ok().and_then(|v| v.as_str().map(str::to_owned));
            self.request.reason.clone_from(&failed.reason);
            // What went wrong in here is for the server's own log.
            let ours = response.status() == StatusCode::INTERNAL_SERVER_ERROR;
            self.request.message = why.or_else(|| failed.message.clone()).filter(|_| !ours).map(|m| m.chars().filter(|c| !c.is_control()).take(LONGEST).collect());
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.request.duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.log.out.send(self.request.clone());
    }
}

/// A new request's id, and the header that tells the caller.
pub fn new_id() -> (String, Option<HeaderValue>) {
    let id = format!("req_{}", uuid::Uuid::new_v4().simple());
    let header = HeaderValue::from_str(&id).ok();
    (id, header)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Start sending: what an earlier run left in `spool` first.
pub fn start(database: tokio_postgres::Config, spool: PathBuf) -> Result<ApiLog> {
    outbox::start(Destination { database, function: "allez_record_requests", spool, what: "API requests" }).map(ApiLog::new)
}

#[cfg(test)]
#[path = "api_log_tests.rs"]
mod tests;
