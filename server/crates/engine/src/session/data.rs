//! Data tracks: open / send / close a topic, subscribe /
//! unsubscribe; over the connection's data channels when a transport is
//! given, else over the WebSocket. The room's data router
//! does the rest.

use allez_auth::TokenVerifier;
use allez_media::{DataConsumer as _, DataProducer as _, MediaEngine, RoomMedia as _, Transport as _};
use allez_protocol as wire;
use serde_json::Value;

use super::Session;
use crate::error::EngineError;
use crate::room_actor::RoomCommand;
use crate::wire as w;

type Result<T> = std::result::Result<T, EngineError>;

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    pub(super) async fn data_open(&mut self, req: wire::DataOpenRequest) -> Result<Value> {
        let (user_id, _) = self.identity()?;
        let topic = req.topic;
        // A channel's transport and parameters are checked before the room
        // registers the publisher.
        let channel = match req.transport_id {
            Some(transport_id) => {
                let params = req.sctp_stream_parameters.ok_or_else(|| EngineError::BadRequest("sctp_stream_parameters required with transport_id".into()))?;
                self.member()?.transport(&transport_id)?;
                Some((transport_id, params))
            }
            None => None,
        };
        let (track_id, topic_id) = {
            let (user_id, topic) = (user_id.clone(), topic.clone());
            self.member()?.room.ask(|reply| RoomCommand::DataOpen { user_id, topic, reply }).await?
        };
        if let Some((transport_id, params)) = channel {
            if let Err(e) = self.open_channel(&user_id, &topic, &transport_id, &params).await {
                let (user_id, topic) = (user_id.clone(), topic.clone());
                let _ = self.member()?.room.ask(|reply| RoomCommand::DataClose { user_id, topic, reply }).await;
                return Err(e);
            }
        }
        Ok(w::json(&wire::DataOpenResult { track_id, topic_id: i64::from(topic_id), sctp_stream_parameters: None }))
    }

    /// The client's data producer for `topic`, watched by the room.
    async fn open_channel(&mut self, user_id: &allez_domain::UserId, topic: &str, transport_id: &str, params: &allez_media::JsonObject) -> Result<()> {
        let m = self.member()?;
        let producer = m.transport(transport_id)?.produce_data(params, topic).await?;
        let room = m.room.clone();
        let (who, about) = (user_id.clone(), topic.to_owned());
        let watcher = Box::new(move |frame: Vec<u8>| room.try_tell(RoomCommand::DataIn { user_id: who.clone(), topic: about.clone(), frame }));
        let sink = m.room.media.watch_data(&producer.id(), watcher).await?;
        tracing::debug!(topic, data_producer = %producer.id(), "data channel publisher");
        self.member_mut()?.data_producers.insert(topic.to_owned(), (producer, sink));
        Ok(())
    }

    pub(super) async fn data_send(&mut self, req: wire::DataSendRequest) -> Result<Value> {
        let (user_id, _) = self.identity()?;
        let (topic, samples) = (req.topic, req.samples);
        self.member()?.room.ask(|reply| RoomCommand::DataSend { user_id, topic, samples, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn data_close(&mut self, req: wire::DataTopicRef) -> Result<Value> {
        let (user_id, _) = self.identity()?;
        self.member_mut()?.data_producers.remove(&req.topic);
        let topic = req.topic;
        self.member()?.room.ask(|reply| RoomCommand::DataClose { user_id, topic, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }

    pub(super) async fn data_subscribe(&mut self, req: wire::DataSubscribeRequest) -> Result<Value> {
        let (user_id, _) = self.identity()?;
        let channel = req.transport_id.is_some();
        let topic = req.topic.clone();
        let (topic_id, consume) = self.member()?.room.ask(|reply| RoomCommand::DataSubscribe { user_id, topic, channel, reply }).await?;
        let (Some(transport_id), Some((source_id, reliable, subchannel))) = (req.transport_id, consume) else {
            return Ok(w::json(&wire::DataSubscribeResult { consumer_id: None, topic_id: i64::from(topic_id), sctp_stream_parameters: None, data_producer_id: None, label: None }));
        };
        let consumer = self.member()?.transport(&transport_id)?.consume_data(&source_id, reliable, subchannel).await?;
        let info = consumer.info();
        self.member_mut()?.data_consumers.insert(req.topic.clone(), consumer);
        Ok(w::json(&wire::DataSubscribeResult {
            consumer_id: Some(info.id),
            topic_id: i64::from(topic_id),
            sctp_stream_parameters: Some(info.sctp_stream_parameters),
            data_producer_id: Some(info.data_producer_id),
            label: Some(req.topic),
        }))
    }

    pub(super) async fn data_unsubscribe(&mut self, req: wire::DataTopicRef) -> Result<Value> {
        let (user_id, _) = self.identity()?;
        self.member_mut()?.data_consumers.remove(&req.topic);
        let topic = req.topic;
        self.member()?.room.ask(|reply| RoomCommand::DataUnsubscribe { user_id, topic, reply }).await?;
        Ok(w::json(&wire::Empty {}))
    }
}
