//! Fake taps: record what was tapped, resumed and keyframed.

use std::sync::{Arc, Mutex};

use crate::tap::TapInfo;
use crate::{Kind, MediaError};

/// One tap's state, as tests see it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TapState {
    /// Track tapped.
    pub track_id: String,
    /// Where it sends.
    pub rtp_port: u16,
    /// Sending.
    pub resumed: bool,
    /// Keyframes requested.
    pub key_frames: u32,
    /// Dropped.
    pub closed: bool,
}

/// All taps of a fake engine, in creation order.
pub(crate) type Taps = Arc<Mutex<Vec<TapState>>>;

/// A fake tap.
#[derive(Debug)]
pub struct FakeTap {
    index: usize,
    kind: Kind,
    taps: Taps,
}

pub(crate) fn tap(taps: &Taps, track_id: &str, kind: Kind, rtp_port: u16) -> FakeTap {
    let mut all = taps.lock().unwrap();
    all.push(TapState { track_id: track_id.to_owned(), rtp_port, ..TapState::default() });
    FakeTap { index: all.len() - 1, kind, taps: taps.clone() }
}

impl FakeTap {
    fn with(&self, f: impl FnOnce(&mut TapState)) {
        f(&mut self.taps.lock().unwrap()[self.index]);
    }
}

impl Drop for FakeTap {
    fn drop(&mut self) {
        self.with(|t| t.closed = true);
    }
}

impl crate::Tap for FakeTap {
    fn info(&self) -> TapInfo {
        match self.kind {
            Kind::Audio => TapInfo { kind: Kind::Audio, payload_type: 100, codec: "opus".into(), clock_rate: 48000, channels: Some(2), ssrc: Some(1), slides: false },
            Kind::Video => TapInfo { kind: Kind::Video, payload_type: 101, codec: "VP8".into(), clock_rate: 90000, channels: None, ssrc: Some(2), slides: false },
        }
    }

    async fn resume(&self) -> Result<(), MediaError> {
        self.with(|t| t.resumed = true);
        Ok(())
    }

    async fn request_key_frame(&self) -> Result<(), MediaError> {
        self.with(|t| t.key_frames += 1);
        Ok(())
    }
}
