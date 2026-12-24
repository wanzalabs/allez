//! Data channels in the fake engine: records what the
//! room sends, lets tests play a client data producer, and lists data
//! consumers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::{obj, FakeEngine};
use crate::{DataConsumerInfo, DataWatcher, MediaError};

/// A message sent, and its subchannels.
type Sent = (Vec<u8>, Vec<u16>);

/// `(transport id, data producer id, reliable, subchannel)`.
type Consumed = (String, String, bool, u16);

/// Data channel state shared by a fake engine's rooms.
#[derive(Default)]
pub(super) struct FakeData {
    /// Room-side source id → messages sent, with their subchannels.
    sent: Mutex<HashMap<String, Vec<Sent>>>,
    /// Client data producer id → the room's watcher.
    watchers: Mutex<HashMap<String, DataWatcher>>,
    /// Data consumer id → what it consumes.
    consumers: Mutex<HashMap<String, Consumed>>,
}

impl std::fmt::Debug for FakeData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeData").field("consumers", &self.consumers.lock().unwrap().len()).finish_non_exhaustive()
    }
}

impl FakeEngine {
    /// Messages a room-side data source sent, with their subchannels.
    pub fn data_sent(&self, source_id: &str) -> Vec<Sent> {
        self.data.sent.lock().unwrap().get(source_id).cloned().unwrap_or_default()
    }

    /// Play a client's data producer sending `message`. Returns whether
    /// the room watches it.
    pub fn client_data(&self, data_producer_id: &str, message: &[u8]) -> bool {
        match self.data.watchers.lock().unwrap().get(data_producer_id) {
            Some(w) => {
                w(message.to_vec());
                true
            }
            None => false,
        }
    }

    /// Client data producers the room watches, sorted.
    pub fn watched_data_producers(&self) -> Vec<String> {
        let mut all: Vec<_> = self.data.watchers.lock().unwrap().keys().cloned().collect();
        all.sort();
        all
    }

    /// Open data consumers: `(consumer id, transport id, data producer id, reliable, subchannel)`.
    pub fn data_consumers(&self) -> Vec<(String, String, String, bool, u16)> {
        let mut all: Vec<_> = self.data.consumers.lock().unwrap().iter().map(|(id, (t, p, r, s))| (id.clone(), t.clone(), p.clone(), *r, *s)).collect();
        all.sort();
        all
    }
}

/// Fake room-side data source.
#[derive(Debug)]
pub struct FakeDataSource {
    pub(super) id: String,
    pub(super) data: Arc<FakeData>,
}

impl crate::DataSource for FakeDataSource {
    fn id(&self) -> String {
        self.id.clone()
    }

    fn send(&self, message: Vec<u8>, subchannels: Vec<u16>) -> Result<(), MediaError> {
        self.data.sent.lock().unwrap().entry(self.id.clone()).or_default().push((message, subchannels));
        Ok(())
    }
}

/// Fake data sink: stops watching when dropped.
#[derive(Debug)]
pub struct FakeDataSink {
    pub(super) producer_id: String,
    pub(super) data: Arc<FakeData>,
}

impl Drop for FakeDataSink {
    fn drop(&mut self) {
        self.data.watchers.lock().unwrap().remove(&self.producer_id);
    }
}

pub(super) fn watch(data: &Arc<FakeData>, producer_id: &str, watcher: DataWatcher) -> FakeDataSink {
    data.watchers.lock().unwrap().insert(producer_id.to_owned(), watcher);
    FakeDataSink { producer_id: producer_id.to_owned(), data: data.clone() }
}

/// Fake client data producer.
#[derive(Debug)]
pub struct FakeDataProducer {
    pub(super) id: String,
}

impl crate::DataProducer for FakeDataProducer {
    fn id(&self) -> String {
        self.id.clone()
    }
}

/// Fake client data consumer: gone from `data_consumers` when dropped.
#[derive(Debug)]
pub struct FakeDataConsumer {
    pub(super) info: DataConsumerInfo,
    pub(super) data: Arc<FakeData>,
}

impl crate::DataConsumer for FakeDataConsumer {
    fn info(&self) -> DataConsumerInfo {
        self.info.clone()
    }
}

impl Drop for FakeDataConsumer {
    fn drop(&mut self) {
        self.data.consumers.lock().unwrap().remove(&self.info.id);
    }
}

pub(super) fn consume(data: &Arc<FakeData>, id: String, transport_id: &str, producer_id: &str, reliable: bool, subchannel: u16) -> FakeDataConsumer {
    data.consumers.lock().unwrap().insert(id.clone(), (transport_id.to_owned(), producer_id.to_owned(), reliable, subchannel));
    let stream = json!({ "streamId": 1, "ordered": reliable });
    FakeDataConsumer { info: DataConsumerInfo { id, data_producer_id: producer_id.to_owned(), sctp_stream_parameters: obj(stream), label: String::new() }, data: data.clone() }
}
