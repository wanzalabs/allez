//! S3-compatible object storage (AWS, Cloudflare R2, `MinIO`…): just what
//! recordings need. Requests are signed with AWS Signature Version 4, each
//! body's SHA-256 included, so the storage refuses one damaged on its way.

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use axum::body::Bytes;
use reqwest::{Method, Response};
use ring::{digest, hmac};
use tokio::io::AsyncReadExt;

use crate::outbound::{self, Failure};

/// A file up to this goes in one request, a larger one in parts of it: what
/// one upload holds in memory. (S3 takes 5 MiB to 5 GiB, 10,000 parts.)
const PART: usize = 16 * 1024 * 1024;
/// The longest one request takes: a part over a slow line.
const TIMEOUT: Duration = Duration::from_secs(300);
/// And one that only asks about an object.
const ASK: Duration = Duration::from_secs(10);
/// The most of an answer that's read: a customer's storage may say anything.
const ANSWER: usize = 64 * 1024;
/// How often one request is tried.
const TRIES: u32 = 4;
/// The object header that holds which room it's from.
const ROOM: &str = "x-amz-meta-room";

/// A bucket and the key to it.
#[derive(Clone)]
pub struct Bucket {
    http: reqwest::Client,
    /// Everything is below this, the bucket's name included.
    url: reqwest::Url,
    region: String,
    key_id: String,
    secret: String,
    part: usize,
}

/// The secret is never in logs.
impl std::fmt::Debug for Bucket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bucket({}, {})", self.url, self.region)
    }
}

/// Why storage didn't do it. The words are the console's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// Its status and error code.
    Answered(u16, String),
    NotReached(Failure),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Answered(status, code) if code.is_empty() => write!(f, "storage answered {status}"),
            Self::Answered(status, code) => write!(f, "storage answered {status} {code}"),
            Self::NotReached(why) => write!(f, "storage not reached: {}", format!("{why}").to_lowercase()),
        }
    }
}
impl std::error::Error for Trouble {}

/// One request, before it's signed.
struct Call<'a> {
    method: Method,
    key: &'a str,
    query: Vec<(&'a str, String)>,
    headers: Vec<(&'static str, String)>,
    body: Bytes,
}

/// With the time limits of storage.
pub fn client(http: reqwest::ClientBuilder) -> Result<reqwest::Client> {
    http.timeout(TIMEOUT).connect_timeout(Duration::from_secs(10)).build().context("storage client")
}

impl Bucket {
    /// `ALLEZ_STORAGE_URL` (the bucket's address, as
    /// `https://<bucket>.s3.<region>.amazonaws.com` or
    /// `https://<account>.r2.cloudflarestorage.com/<bucket>`),
    /// `ALLEZ_STORAGE_REGION`, `ALLEZ_STORAGE_KEY_ID` and
    /// `ALLEZ_STORAGE_SECRET`. `None` without the first.
    pub fn from_env() -> Result<Option<Self>> {
        let Ok(url) = std::env::var("ALLEZ_STORAGE_URL") else { return Ok(None) };
        let var = |name: &str| std::env::var(name).with_context(|| format!("ALLEZ_STORAGE_URL needs {name}"));
        Self::new(&url, &std::env::var("ALLEZ_STORAGE_REGION").unwrap_or_else(|_| "us-east-1".into()), &var("ALLEZ_STORAGE_KEY_ID")?, &var("ALLEZ_STORAGE_SECRET")?).map(Some)
    }

    /// The operator's own bucket: wherever it is.
    pub fn new(url: &str, region: &str, key_id: &str, secret: &str) -> Result<Self> {
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let bucket = Self::with(client(http)?, url, region, key_id, secret).context("ALLEZ_STORAGE_URL")?;
        if bucket.url.scheme() == "http" {
            tracing::warn!("ALLEZ_STORAGE_URL is http: recordings travel unencrypted");
        }
        Ok(bucket)
    }

    /// Reached through `http`: a customer's goes through `outbound`.
    pub fn with(http: reqwest::Client, url: &str, region: &str, key_id: &str, secret: &str) -> Result<Self> {
        let url = reqwest::Url::parse(url.trim_end_matches('/')).context("not a URL")?;
        ensure!(matches!(url.scheme(), "https" | "http") && url.host().is_some() && url.query().is_none() && url.fragment().is_none() && url.username().is_empty() && url.password().is_none(), "must be a bucket's plain https address");
        Ok(Self { http, url, region: region.into(), key_id: key_id.into(), secret: secret.into(), part: PART })
    }

    /// Parts of another size, for tests.
    #[cfg(test)]
    pub fn with_part(mut self, part: usize) -> Self {
        self.part = part;
        self
    }

    /// Store `file` as `key`, and say it's from `room`.
    pub async fn put(&self, key: &str, file: &Path, content_type: &str, room: &str) -> Result<()> {
        let mut from = tokio::fs::File::open(file).await.with_context(|| format!("opening {}", file.display()))?;
        let headers = vec![("content-type", content_type.to_owned()), (ROOM, encode(room, false))];
        let first = self.chunk(&mut from).await?;
        if first.len() < self.part {
            self.send(&Call { method: Method::PUT, key, query: vec![], headers, body: first }).await?;
            return Ok(());
        }
        let begun = body(self.send(&Call { method: Method::POST, key, query: vec![("uploads", String::new())], headers, body: Bytes::new() }).await?).await?;
        let id = tag(&begun, "UploadId").context("storage gave no UploadId")?;
        let done = self.parts(key, &id, first, &mut from).await;
        if done.is_err() {
            // Or its parts are kept, and paid for.
            let _ = self.send(&Call { method: Method::DELETE, key, query: vec![("uploadId", id)], headers: vec![], body: Bytes::new() }).await;
        }
        done
    }

    async fn parts(&self, key: &str, id: &str, first: Bytes, from: &mut tokio::fs::File) -> Result<()> {
        let mut list = String::from("<CompleteMultipartUpload>");
        let (mut chunk, mut n) = (first, 1);
        while !chunk.is_empty() {
            let answer = self.send(&Call { method: Method::PUT, key, query: vec![("partNumber", n.to_string()), ("uploadId", id.to_owned())], headers: vec![], body: chunk }).await?;
            let etag = answer.headers().get("etag").and_then(|e| e.to_str().ok()).context("storage gave no ETag")?;
            let _ = write!(list, "<Part><PartNumber>{n}</PartNumber><ETag>{}</ETag></Part>", etag.replace('&', "&amp;").replace('<', "&lt;"));
            n += 1;
            chunk = self.chunk(from).await?;
        }
        list.push_str("</CompleteMultipartUpload>");
        let answer = body(self.send(&Call { method: Method::POST, key, query: vec![("uploadId", id.to_owned())], headers: vec![], body: list.into() }).await?).await?;
        // This one can fail after its 200 went out.
        ensure!(tag(&answer, "ETag").is_some(), Trouble::Answered(200, code(&answer)));
        Ok(())
    }

    /// The next part of a file; shorter only at its end.
    async fn chunk(&self, from: &mut tokio::fs::File) -> Result<Bytes> {
        let mut chunk = Vec::new();
        from.take(self.part as u64).read_to_end(&mut chunk).await?;
        Ok(chunk.into())
    }

    /// The room an object is from; `None` if there's no such object.
    pub async fn room_of(&self, key: &str) -> Result<Option<String>> {
        let answer = self.once(&Call { method: Method::HEAD, key, query: vec![], headers: vec![], body: Bytes::new() }).await?;
        match answer.status().as_u16() {
            200 => Ok(Some(answer.headers().get(ROOM).and_then(|r| r.to_str().ok()).map(decode).unwrap_or_default())),
            404 => Ok(None),
            status => Err(Trouble::Answered(status, String::new()).into()),
        }
    }

    /// An address that downloads an object, for `valid`, without the key.
    pub fn link(&self, key: &str, valid: Duration) -> String {
        self.link_at(key, valid, now())
    }

    fn link_at(&self, key: &str, valid: Duration, at: u64) -> String {
        let (date, day) = (stamp(at), &stamp(at)[..8]);
        let query = canonical(&[
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".into()),
            ("X-Amz-Credential", format!("{}/{}", self.key_id, self.scope(day))),
            ("X-Amz-Date", date.clone()),
            ("X-Amz-Expires", valid.as_secs().to_string()),
            ("X-Amz-SignedHeaders", "host".into()),
        ]);
        let request = format!("GET\n{}\n{query}\nhost:{}\n\nhost\nUNSIGNED-PAYLOAD", self.path(key), self.host());
        format!("{}{}?{query}&X-Amz-Signature={}", self.origin(), self.path(key), self.signature(&request, &date))
    }

    /// Send it, again if the storage or the way there has a moment.
    async fn send(&self, call: &Call<'_>) -> Result<Response> {
        let mut pause = Duration::from_millis(500);
        for tried in 1.. {
            let error = match self.once(call).await {
                Ok(answer) if answer.status().is_success() => return Ok(answer),
                Ok(answer) => {
                    let status = answer.status();
                    let error = Trouble::Answered(status.as_u16(), code(&body(answer).await.unwrap_or_default()));
                    if !(status.is_server_error() || status.as_u16() == 429 || status.as_u16() == 408) {
                        return Err(error.into());
                    }
                    error
                }
                Err(e) => e,
            };
            if tried == TRIES {
                return Err(error.into());
            }
            tokio::time::sleep(pause).await;
            pause *= 4;
        }
        unreachable!("the last try returns")
    }

    async fn once(&self, call: &Call<'_>) -> Result<Response, Trouble> {
        let date = stamp(now());
        let hash = hex(digest::digest(&digest::SHA256, &call.body).as_ref());
        let mut headers = call.headers.clone();
        headers.extend([("x-amz-content-sha256", hash.clone()), ("x-amz-date", date.clone())]);
        let mut signed = headers.clone();
        signed.push(("host", self.host()));
        signed.sort_unstable();
        let names = signed.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(";");
        let lines = signed.iter().fold(String::new(), |all, (n, v)| all + n + ":" + v.trim() + "\n");
        let query = canonical(&call.query);
        let request = format!("{}\n{}\n{query}\n{lines}\n{names}\n{hash}", call.method, self.path(call.key));
        let authorization = format!("AWS4-HMAC-SHA256 Credential={}/{}, SignedHeaders={names}, Signature={}", self.key_id, self.scope(&date[..8]), self.signature(&request, &date));
        let question = if query.is_empty() { "" } else { "?" };
        let mut send = self.http.request(call.method.clone(), format!("{}{}{question}{query}", self.origin(), self.path(call.key))).header("authorization", authorization).body(call.body.clone());
        for (name, value) in headers {
            send = send.header(name, value);
        }
        if call.method == Method::HEAD {
            send = send.timeout(ASK);
        }
        send.send().await.map_err(|e| Trouble::NotReached(outbound::failure(&e)))
    }

    fn signature(&self, request: &str, date: &str) -> String {
        let day = &date[..8];
        let text = format!("AWS4-HMAC-SHA256\n{date}\n{}\n{}", self.scope(day), hex(digest::digest(&digest::SHA256, request.as_bytes()).as_ref()));
        let mut key = format!("AWS4{}", self.secret).into_bytes();
        for part in [day, &self.region, "s3", "aws4_request"] {
            key = mac(&key, part);
        }
        hex(&mac(&key, &text))
    }

    fn scope(&self, day: &str) -> String {
        format!("{day}/{}/s3/aws4_request", self.region)
    }

    /// As the `Host` header has it: no port when it's the scheme's own.
    fn host(&self) -> String {
        let host = self.url.host_str().unwrap_or_default();
        self.url.port().map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
    }

    fn origin(&self) -> String {
        format!("{}://{}", self.url.scheme(), self.host())
    }

    fn path(&self, key: &str) -> String {
        format!("{}/{}", self.url.path().trim_end_matches('/'), encode(key, true))
    }
}

/// An answer's text, or the start of it.
async fn body(mut answer: Response) -> Result<String> {
    let mut all = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(|e| Trouble::NotReached(outbound::failure(&e)))? {
        all.extend_from_slice(&chunk[..chunk.len().min(ANSWER - all.len())]);
        if all.len() == ANSWER {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// An answer's error code: letters and numbers, whoever wrote it.
fn code(answer: &str) -> String {
    tag(answer, "Code").unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).take(64).collect()
}

fn mac(key: &[u8], text: &str) -> Vec<u8> {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), text.as_bytes()).as_ref().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut all, b| {
        let _ = write!(all, "{b:02x}");
        all
    })
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `20261222T134500Z`
fn stamp(secs: u64) -> String {
    let (day, time) = (crate::usage_log::utc_date(secs * 1000).replace('-', ""), secs % 86_400);
    format!("{day}T{:02}{:02}{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

/// Percent-encoded as signatures want it, `/` kept in a path.
fn encode(text: &str, path: bool) -> String {
    text.bytes().fold(String::new(), |mut all, b| {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') || (path && b == b'/') {
            all.push(char::from(b));
        } else {
            let _ = write!(all, "%{b:02X}");
        }
        all
    })
}

fn decode(text: &str) -> String {
    let (bytes, mut out, mut i) = (text.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        let escaped = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(escaped.unwrap_or(bytes[i]));
        i += if escaped.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A query, sorted and encoded.
fn canonical(query: &[(&str, String)]) -> String {
    let mut all: Vec<String> = query.iter().map(|(k, v)| format!("{}={}", encode(k, false), encode(v, false))).collect();
    all.sort_unstable();
    all.join("&")
}

/// The text of the first `<name>` in an answer.
fn tag(xml: &str, name: &str) -> Option<String> {
    let from = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let to = from + xml[from..].find(&format!("</{name}>"))?;
    Some(xml[from..to].replace("&quot;", "\"").replace("&#34;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

#[cfg(test)]
#[path = "s3_tests.rs"]
pub mod tests;
