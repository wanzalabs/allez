//! Request handlers of a session.

use std::collections::HashMap;

use allez_auth::TokenVerifier;
use allez_domain as dom;
use allez_media::{Consumer as _, Direction, Kind, MediaEngine, RoomMedia, Transport as _};
use allez_protocol::{self as wire, ClientMessage};
use serde_json::Value;

use super::{Expiry, MediaOf, Membership, Session};
use crate::error::EngineError;
use crate::room_actor::{MemberLink, RoomCommand};
use crate::wire as w;

type Result<T> = std::result::Result<T, EngineError>;

fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

impl<E: MediaEngine, V: TokenVerifier> Session<E, V> {
    pub(super) async fn on_text(&mut self, text: &str) {
        let env: wire::Envelope = match serde_json::from_str(text) {
            Ok(env) => env,
            Err(e) => return self.reply(w::error_frame(None, &EngineError::BadRequest(format!("envelope: {e}")))).await,
        };
        if let Some(re) = env.re.as_deref() {
            // A reply to a server command (e.g. media.stop). Nothing waits on it.
            tracing::debug!(t = %env.t, re, connection = self.connection, "command reply");
            return;
        }
        tracing::debug!(t = %env.t, id = ?env.id, connection = self.connection, "request");
        let result = self.dispatch(&env).await;
        let Some(id) = env.id.as_deref() else { return };
        let frame = match result {
            Ok(d) => w::frame(if env.t == "ping" { "pong" } else { "ok" }, None, Some(id), d),
            Err(e) => {
                tracing::debug!(t = %env.t, error = %e, "request failed");
                w::error_frame(Some(id), &e)
            }
        };
        self.reply(frame).await;
        for frame in std::mem::take(&mut self.after_reply) {
            self.reply(frame).await;
        }
    }

    pub(super) async fn warn_expiring(&mut self) {
        if let Some(expiry) = self.expiry.as_mut() {
            expiry.warned = true;
            let in_ms = u64::try_from(expiry.at.saturating_duration_since(tokio::time::Instant::now()).as_millis()).unwrap_or(0);
            let frame = w::frame("auth.expiring", None, None, w::json(&wire::AuthExpiringEvent { in_ms: ms(in_ms) }));
            self.reply(frame).await;
        }
    }

    async fn dispatch(&mut self, env: &wire::Envelope) -> Result<Value> {
        if env.v != 0 {
            self.unsupported = true;
            return Err(EngineError::UnsupportedVersion);
        }
        let msg = ClientMessage::decode(&env.t, Value::Object(env.d.clone())).map_err(|e| EngineError::BadRequest(e.to_string()))?;
        if let Err(wait) = self.limiter.check(&env.t) {
            return Err(EngineError::RateLimited { retry_after_ms: u64::try_from(wait.as_millis()).unwrap_or(u64::MAX).max(1) });
        }
        match msg {
            ClientMessage::RoomJoin(req) => self.join(req).await,
            ClientMessage::Ping(p) => {
                let t1 = ms(w::now_ms());
                Ok(w::json(&wire::PongResult { t0: p.t0, t1, t2: ms(w::now_ms()) }))
            }
            ClientMessage::AuthRenew(req) => self.renew(&req.token),
            ClientMessage::RoomLeave(_) => {
                let m = self.member()?;
                m.room.tell(RoomCommand::Leave { user_id: m.user_id.clone(), reason: dom::LeaveReason::Leave, connection: Some(self.connection) }).await;
                self.left = true;
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::MediaCapabilities(_) => Ok(w::json(&wire::MediaCapabilitiesResult { router_rtp_capabilities: self.member()?.room.media.capabilities() })),
            ClientMessage::MediaDevice(req) => {
                let m = self.member_mut()?;
                m.device_caps = Some(m.room.media.parse_device_caps(&req.rtp_capabilities)?);
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::TransportCreate(req) => self.create_transport(req).await,
            ClientMessage::TransportConnect(req) => {
                self.member()?.transport(&req.transport_id)?.connect(&req.dtls_parameters).await?;
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::MediaProduce(req) => self.produce(req).await,
            ClientMessage::MediaSubscribe(req) => self.subscribe(req).await,
            ClientMessage::MediaConsumerResume(req) => {
                self.member()?.subscription(&req.consumer_id)?.mark_resumed();
                // The level's cap first, so an L4 viewer gets no video at all.
                self.apply_level().await;
                self.member()?.subscription(&req.consumer_id)?.start().await?;
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::MediaUnpublish(req) => {
                let m = self.member()?;
                let command = dom::Command::Unpublish { user_id: m.user_id.clone(), connection: self.connection, track_id: dom::TrackId::new(req.track_id) };
                m.room.ask(|reply| RoomCommand::Apply { command, reply }).await?;
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::MediaSetPreference(req) => self.set_preference(req).await,
            ClientMessage::MediaSetVisibility(req) => self.set_visibility(req).await,
            ClientMessage::MediaSetDataSaver(req) => self.set_data_saver(req).await,
            ClientMessage::MediaUnsubscribe(req) => {
                self.member_mut()?.consumers.remove(&req.consumer_id);
                Ok(w::json(&wire::Empty {}))
            }
            ClientMessage::DataOpen(req) => self.data_open(req).await,
            ClientMessage::DataSend(req) => self.data_send(req).await,
            ClientMessage::DataClose(req) => self.data_close(req).await,
            ClientMessage::DataSubscribe(req) => self.data_subscribe(req).await,
            ClientMessage::DataUnsubscribe(req) => self.data_unsubscribe(req).await,
            ClientMessage::StateSet(req) => self.set_state(req).await,
            ClientMessage::StateDelete(req) => self.delete_state(req).await,
            ClientMessage::ChatSend(req) => self.send_chat(req).await,
            ClientMessage::ChatDelete(req) => self.delete_chat(req.message_id).await,
            ClientMessage::ChatClear(_) => self.clear_chat().await,
            ClientMessage::ChatHistory(req) => self.chat_history(req).await,
            ClientMessage::InviteCreate(req) => self.create_invite(req).await,
            ClientMessage::InviteRespond(req) => self.respond_invite(req).await,
            ClientMessage::InviteCancel(req) => self.cancel_invite(req.invite_id).await,
            ClientMessage::RoleSet(req) => self.set_role(req).await,
            ClientMessage::ParticipantUpdate(req) => self.update_self(req).await,
            ClientMessage::ParticipantKick(req) => self.kick(req).await,
            ClientMessage::MediaMute(req) => self.mute(req).await,
            ClientMessage::MediaMuteAll(req) => self.mute_all(req).await,
            ClientMessage::MediaAskUnmute(req) => self.ask_unmute(req).await,
            ClientMessage::MediaPause(req) => self.pause_track(req.track_id, true).await,
            ClientMessage::MediaResume(req) => self.pause_track(req.track_id, false).await,
            ClientMessage::MediaSetOrientation(req) => self.set_orientation(req.track_id, w::orientation(req.orientation)).await,
            ClientMessage::RoomEnd(_) => self.end_room().await,
            // Not acknowledged; the inspector keeps the latest.
            ClientMessage::StatsReport(report) => {
                let m = self.member()?;
                m.room.try_tell(RoomCommand::Stats { user_id: m.user_id.clone(), report: w::json(&report) });
                Ok(w::json(&wire::Empty {}))
            }
            other => Err(EngineError::NotImplemented(other.message_type().to_owned())),
        }
    }

    pub(super) fn member(&self) -> Result<&Membership<MediaOf<E>>> {
        self.joined.as_ref().ok_or(EngineError::NotJoined)
    }

    pub(super) fn member_mut(&mut self) -> Result<&mut Membership<MediaOf<E>>> {
        self.joined.as_mut().ok_or(EngineError::NotJoined)
    }

    async fn join(&mut self, req: wire::RoomJoinRequest) -> Result<Value> {
        if self.joined.is_some() {
            return Err(EngineError::BadRequest("already joined".into()));
        }
        let grant = self.verifier.verify(&req.token)?;
        let request = dom::ConnectRequest {
            user_id: grant.user_id.clone(),
            name: grant.name.clone(),
            meta: grant.meta.clone(),
            role: grant.role,
            caps: dom::Capabilities::granted(grant.role, grant.caps.as_deref()),
            token_caps: grant.caps.clone(),
            device_id: req.device_id.clone(),
            new_session_id: uuid::Uuid::new_v4().simple().to_string(),
            resume_session_id: req.resume.as_ref().map(|r| r.session_id.clone()),
            connection: self.connection,
            now_ms: w::now_ms(),
        };
        let resume_rev = req.resume.as_ref().and_then(|r| u64::try_from(r.rev).ok());
        let link = MemberLink { outbox: self.outbox.clone(), close: self.close.clone() };

        // One retry covers the race where the room reaped itself between lookup and connect.
        let mut attempt = 0;
        let (room, admitted) = loop {
            let room = self.registry.get_or_start(&grant.project, &grant.room).await?;
            let result = room.ask(|reply| RoomCommand::Connect { request: request.clone(), resume_rev, link: link.clone(), reply }).await;
            match result {
                Err(EngineError::RoomClosed) if attempt == 0 => {
                    self.registry.forget(&room).await;
                    attempt += 1;
                }
                other => break (room, other?),
            }
        };
        self.expiry = Some(Expiry::from_unix(grant.expires_at, self.config.expiry_warning));
        let p = &admitted.participant;
        let result = wire::RoomJoinResult {
            session_id: p.session_id.clone(),
            self_: wire::SelfInfo { user_id: p.user_id.to_string(), idx: i64::from(p.idx), role: w::role(p.role), caps: w::caps(&p.caps) },
            room: wire::RoomInfo { id: room.id.to_string(), status: wire::RoomStatus::Live, policy: admitted.policy.clone(), started_at: Some(ms(admitted.started_at)) },
            server_time: ms(w::now_ms()),
            resumed: admitted.diff.is_some(),
            snapshot: admitted.snapshot,
            diff: admitted.diff.map(|frames| frames.into_iter().filter_map(|f| serde_json::from_value(f).ok()).collect()),
        };
        self.after_reply = admitted.after;
        self.quality.start();
        self.joined = Some(Membership { room, user_id: grant.user_id, device_caps: None, transports: HashMap::new(), consumers: HashMap::new(), recv: None, data_producers: HashMap::new(), data_consumers: HashMap::new(), reported: HashMap::new() });
        Ok(w::json(&result))
    }

    fn renew(&mut self, token: &str) -> Result<Value> {
        let grant = self.verifier.verify(token)?;
        let m = self.member()?;
        if grant.user_id != m.user_id || grant.room != m.room.id || grant.project != m.room.project {
            return Err(EngineError::Forbidden("token is for another user or room".into()));
        }
        self.expiry = Some(Expiry::from_unix(grant.expires_at, self.config.expiry_warning));
        tracing::debug!(user = %grant.user_id, "token renewed");
        Ok(w::json(&wire::AuthRenewResult { exp: ms(grant.expires_at) }))
    }

    /// TURN relays with fresh credentials for one transport.
    fn ice_servers(&self) -> Vec<wire::IceServer> {
        let Some(turn) = &self.config.turn else { return vec![] };
        let c = allez_auth::turn_credentials(&turn.secret, turn.ttl, std::time::SystemTime::now());
        vec![wire::IceServer { urls: turn.urls.clone(), username: Some(c.username), credential: Some(c.credential) }]
    }

    async fn create_transport(&mut self, req: wire::TransportCreateRequest) -> Result<Value> {
        let m = self.member_mut()?;
        if m.transports.len() >= 4 {
            return Err(EngineError::BadRequest("transport limit reached".into()));
        }
        let direction = match req.direction {
            wire::TransportDirection::Send => Direction::Send,
            wire::TransportDirection::Recv => Direction::Recv,
        };
        let transport = m.room.media.create_transport(direction, req.sctp.unwrap_or(false)).await?;
        if direction == Direction::Recv {
            let estimates = self.bandwidth.clone();
            transport.watch_bandwidth(Box::new(move |bps| {
                let _ = estimates.send(bps);
            }));
        }
        let m = self.member_mut()?;
        let info = transport.info();
        if direction == Direction::Recv {
            m.recv = Some(info.id.clone());
        }
        m.transports.insert(info.id.clone(), transport);
        Ok(w::json(&wire::TransportCreateResult {
            transport_id: info.id,
            ice_parameters: info.ice_parameters,
            ice_candidates: info.ice_candidates,
            dtls_parameters: info.dtls_parameters,
            sctp_parameters: info.sctp_parameters,
            ice_servers: self.ice_servers(),
        }))
    }

    async fn produce(&mut self, req: wire::MediaProduceRequest) -> Result<Value> {
        let connection = self.connection;
        let m = self.member()?;
        let (kind, media_kind) = match req.kind {
            wire::MediaKindAV::Audio => (dom::MediaKind::Audio, Kind::Audio),
            wire::MediaKindAV::Video => (dom::MediaKind::Video, Kind::Video),
        };
        let source = w::produce_source(req.source);
        let user_id = m.user_id.clone();
        let layers = w::layers_of(&req.rtp_parameters, req.layers.as_deref()).map_err(EngineError::BadRequest)?;
        dom::Track::check_layers(kind, source, &layers).map_err(|e| EngineError::BadRequest(e.to_owned()))?;
        // Rules first, so a forbidden publish never reaches the media layer.
        m.room.ask(|reply| RoomCommand::AuthorizePublish { user_id: user_id.clone(), kind, source, reply }).await?;
        let producer = m.transport(&req.transport_id)?.produce(media_kind, &req.rtp_parameters).await?;
        let orientation = req.orientation.map(w::orientation);
        let paused = req.paused.unwrap_or(false);
        let track_id = m.room.ask(|reply| RoomCommand::Publish { user_id, connection, producer, kind, source, orientation, paused, layers, reply }).await?;
        Ok(w::json(&wire::TrackRef { track_id: track_id.to_string() }))
    }

    async fn subscribe(&mut self, req: wire::MediaSubscribeRequest) -> Result<Value> {
        let m = self.member()?;
        let caps = m.device_caps.as_ref().ok_or_else(|| EngineError::BadRequest("send media.device first".into()))?;
        let track_id = dom::TrackId::new(req.track_id.clone());
        let user_id = m.user_id.clone();
        let layers = m.room.ask(|reply| RoomCommand::AuthorizeSubscribe { user_id: user_id.clone(), track_id: track_id.clone(), reply }).await?;
        let consumer = m.transport(&req.transport_id)?.consume(&req.track_id, caps).await?;
        let info = consumer.info();
        let (room, connection, consumer_id) = (m.room.clone(), self.connection, info.id.clone());
        let (note_room, note_user, note_track) = (room.clone(), user_id.clone(), req.track_id.clone());
        let note: super::layers::LayerNote = Box::new(move |layer, reason| {
            let detail = serde_json::json!({ "track_id": note_track, "layer": layer, "reason": reason });
            note_room.try_tell(RoomCommand::Note { user_id: note_user.clone(), kind: "subscription.layer", detail });
        });
        let report: super::layers::WantReporter =
            Box::new(move |layer| room.try_tell(RoomCommand::Want { user_id: user_id.clone(), connection, track_id: track_id.clone(), consumer_id: consumer_id.clone(), layer }));
        let track = dom::TrackId::new(req.track_id.clone());
        let sub = super::layers::Subscription::new(consumer, track, &layers, self.outbox.clone(), report, note).await?;
        self.member_mut()?.consumers.insert(info.id.clone(), sub);
        // The current level applies from the start (an L4 viewer gets no
        // video on subscribe).
        self.apply_level().await;
        Ok(w::json(&wire::MediaSubscribeResult {
            consumer_id: info.id,
            track_id: req.track_id,
            kind: if info.kind == Kind::Audio { wire::MediaKindAV::Audio } else { wire::MediaKindAV::Video },
            rtp_parameters: info.rtp_parameters,
            paused: true,
        }))
    }
}

impl<R: RoomMedia> Membership<R> {
    pub(super) fn transport(&self, id: &str) -> Result<&R::Transport> {
        self.transports.get(id).ok_or_else(|| EngineError::BadRequest(format!("unknown transport {id}")))
    }

    pub(super) fn subscription(&self, consumer_id: &str) -> Result<&super::layers::Subscription<R::Consumer>> {
        self.consumers.get(consumer_id).ok_or_else(|| EngineError::NotFound(format!("unknown consumer {consumer_id}")))
    }
}
