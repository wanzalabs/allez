//! Data samples for the viewers of HLS outputs.

use allez_domain as dom;
use allez_media::RoomMedia;

use super::egress::live;
use super::RoomActor;

impl<R: RoomMedia> RoomActor<R> {
    /// Whether a live HLS output takes data samples.
    pub(super) fn hls_takes_data(&self) -> bool {
        self.egress.list.iter().any(|o| o.include_data && live(o.status))
    }

    /// Samples of a `record` topic, to the HLS outputs that take them.
    pub(super) fn hls_samples(&self, topic: &str, user_id: &dom::UserId, samples: &[(u32, u64, ciborium::Value)]) {
        let Some(runner) = &self.egress.runner else { return };
        for o in self.egress.list.iter().filter(|o| o.include_data && live(o.status)) {
            for (seq, ts, payload) in samples {
                let payload = serde_json::to_value(payload).unwrap_or_default();
                let json = serde_json::json!({ "ts": ts, "topic": topic, "user_id": user_id.as_str(), "seq": seq, "payload": payload });
                runner.hls_sample(&o.id, *ts, topic, user_id.as_str(), json.to_string());
            }
        }
    }
}
