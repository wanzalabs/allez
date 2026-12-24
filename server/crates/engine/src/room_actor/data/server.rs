//! Samples from the customer's server (Server API).

use allez_media::RoomMedia;
use tokio::time::Instant;

use super::{now_ms, server_key, Bucket, Publisher};
use crate::error::EngineError;
use crate::room_actor::RoomActor;

impl<R: RoomMedia> RoomActor<R> {
    /// `POST /v0/rooms/{room}/data/{topic}`: the server publishes samples
    /// (JSON payloads; `ts` defaults to now), routed like a participant's:
    /// the topic's schema, size limit and delivery apply; the rate limit
    /// doesn't. Their owner is `SERVER_IDX`. Returns how many were sent.
    pub(in crate::room_actor) fn server_data(&mut self, name: &str, samples: Vec<(Option<u64>, serde_json::Value)>) -> Result<usize, EngineError> {
        let (id, decl) = self.topic_decl(name)?;
        let topic = self.data.0.entry(id).or_default();
        // No rate guard for the server: its bucket never runs dry.
        topic.publishers.entry(server_key()).or_insert_with(|| Publisher {
            track_id: format!("d_{}", uuid::Uuid::new_v4().simple()),
            bucket: Bucket::new(f64::from(u32::MAX), Instant::now()),
            latest: None,
            fresh: false,
            queue: Vec::new(),
            dropped: 0,
        });
        let mut decoded = Vec::with_capacity(samples.len());
        for (ts, payload) in samples {
            let payload = ciborium::Value::serialized(&payload).map_err(|e| EngineError::BadRequest(format!("data sample: {e}")))?;
            let mut bytes = Vec::new();
            ciborium::into_writer(&payload, &mut bytes).map_err(|e| EngineError::BadRequest(format!("data sample: {e}")))?;
            if bytes.len() > decl.max_bytes {
                return Err(EngineError::BadRequest(format!("data sample: {} bytes, the topic allows {}", bytes.len(), decl.max_bytes)));
            }
            topic.server_seq = topic.server_seq.wrapping_add(1);
            decoded.push((topic.server_seq, ts.unwrap_or_else(now_ms), payload));
        }
        let n = decoded.len();
        self.route(&server_key(), name, id, &decl, decoded)?;
        Ok(n)
    }
}
