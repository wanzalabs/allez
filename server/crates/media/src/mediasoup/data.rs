//! Data channels in the mediasoup adapter: client data
//! producers and consumers on WebRTC transports, and the room's direct
//! transport where our code sends and receives.

use ::mediasoup::prelude::*;

use std::sync::{Arc, Weak};

use super::spread::Spread;
use super::{from_object, to_object};
use crate::{DataConsumerInfo, DataWatcher, MediaError};

/// A room-side direct data producer.
#[derive(Debug)]
pub struct MsDataSource {
    home: DataProducer,
    /// The room's other workers send it on to their viewers.
    spread: Weak<Spread>,
}

impl crate::DataSource for MsDataSource {
    fn id(&self) -> String {
        self.home.id().to_string()
    }

    fn send(&self, message: Vec<u8>, subchannels: Vec<u16>) -> Result<(), MediaError> {
        let others = self.spread.upgrade().map(|s| s.topics(self.home.id())).unwrap_or_default();
        for producer in others.iter().chain([&self.home]) {
            let DataProducer::Direct(direct) = producer else { return Err(MediaError::Engine("not a direct data producer".into())) };
            direct.send(WebRtcMessage::Binary(message.clone().into()), Some(subchannels.clone()), None, None).map_err(|e| MediaError::Engine(format!("data send: {e}")))?;
        }
        Ok(())
    }
}

/// A direct data consumer feeding a watcher.
#[derive(Debug)]
pub struct MsDataSink(#[allow(dead_code)] DataConsumer);

/// A client's data producer.
#[derive(Debug)]
pub struct MsDataProducer(DataProducer);

impl crate::DataProducer for MsDataProducer {
    fn id(&self) -> String {
        self.0.id().to_string()
    }
}

/// A client's data consumer.
#[derive(Debug)]
pub struct MsDataConsumer(DataConsumer);

impl crate::DataConsumer for MsDataConsumer {
    fn info(&self) -> DataConsumerInfo {
        DataConsumerInfo {
            id: self.0.id().to_string(),
            data_producer_id: self.0.data_producer_id().to_string(),
            sctp_stream_parameters: self.0.sctp_stream_parameters().map(|p| to_object(&p)).unwrap_or_default(),
            label: self.0.label().clone(),
        }
    }
}

pub(super) fn id(id: &str) -> Result<DataProducerId, MediaError> {
    id.parse().map_err(|_| MediaError::NotFound(id.to_owned()))
}

pub(super) async fn create_source(spread: &Arc<Spread>, label: &str) -> Result<MsDataSource, MediaError> {
    let mut options = DataProducerOptions::new_direct();
    options.label = label.to_owned();
    let home = spread.home.direct.produce_data(options).await.map_err(|e| MediaError::Engine(format!("direct data producer: {e}")))?;
    Ok(MsDataSource { home, spread: Arc::downgrade(spread) })
}

pub(super) async fn watch(direct: &DirectTransport, producer: &str, watcher: DataWatcher) -> Result<MsDataSink, MediaError> {
    let consumer = direct.consume_data(DataConsumerOptions::new_direct(id(producer)?, None)).await.map_err(|e| MediaError::Engine(format!("direct data consumer: {e}")))?;
    consumer
        .on_message(move |message| match message {
            WebRtcMessage::Binary(b) | WebRtcMessage::String(b) => watcher(b.to_vec()),
            WebRtcMessage::EmptyBinary | WebRtcMessage::EmptyString => {}
        })
        .detach();
    Ok(MsDataSink(consumer))
}

pub(super) async fn produce(transport: &WebRtcTransport, sctp_stream_parameters: &crate::JsonObject, label: &str) -> Result<MsDataProducer, MediaError> {
    let params: SctpStreamParameters = from_object(sctp_stream_parameters, "sctp_stream_parameters")?;
    let mut options = DataProducerOptions::new_sctp(params);
    options.label = label.to_owned();
    let producer = transport.produce_data(options).await.map_err(|e| MediaError::Invalid { what: "sctp_stream_parameters", detail: e.to_string() })?;
    Ok(MsDataProducer(producer))
}

pub(super) async fn consume(transport: &WebRtcTransport, id: DataProducerId, reliable: bool, subchannel: u16) -> Result<MsDataConsumer, MediaError> {
    let mut options = if reliable { DataConsumerOptions::new_sctp_ordered(id) } else { DataConsumerOptions::new_sctp_unordered_with_retransmits(id, 0) };
    options.subchannels = Some(vec![subchannel]);
    let consumer = transport.consume_data(options).await.map_err(|e| MediaError::Engine(format!("consume data: {e}")))?;
    Ok(MsDataConsumer(consumer))
}
