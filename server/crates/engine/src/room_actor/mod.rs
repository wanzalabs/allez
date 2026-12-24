//! `RoomActor`: the single owner of one room's state.
//!
//! Sessions talk to it only through [`RoomHandle`] commands. It applies them
//! to the pure `domain::Room`, keeps media producers alive, runs grace
//! timers, keeps a short history for resume diffs, and fans events out to
//! connected members. When the room has been empty for `empty_timeout`, it
//! removes itself from the registry and exits.

mod data;
mod api;
mod composite;
mod effects;
mod egress;
mod egress_data;
mod inspect;
mod speakers;
mod emit;
mod handle;
mod history;
mod hooks;
mod invites;
mod layers;
mod meter;
mod permits;
mod rates;
mod presence;
mod recording;

pub use handle::{Admitted, CloseRequest, MemberLink, RoomCommand, RoomHandle};

use std::collections::HashMap;
use std::time::Duration;

use allez_domain as dom;
use allez_media::{Producer, RoomMedia};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, Instant};
use tracing::Instrument;

use self::history::History;
use crate::error::EngineError;
use crate::registry::Reaper;
use crate::wire as w;

/// Room actor timing and buffer settings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoomTiming {
    pub empty_timeout: Duration,
    pub resume_grace: Duration,
    pub history_len: usize,
    pub layer_hold: Duration,
    pub usage_every: Duration,
}

/// What a room uses beyond itself: egress processes and server events.
#[derive(Debug)]
pub(crate) struct Services {
    pub(crate) egress: Option<std::sync::Arc<dyn crate::egress::EgressRunner>>,
    pub(crate) events: crate::events::Events,
    pub(crate) limits: crate::limits::Limits,
    /// The room's own place in its project's quota.
    pub(crate) permit: crate::limits::Permit,
}

/// Spawn the actor; returns its handle.
pub(crate) fn spawn<R: RoomMedia>(project: dom::ProjectId, id: dom::RoomId, media: R, policy: dom::Policy, timing: RoomTiming, reaper: Reaper, generation: u64, services: Services) -> RoomHandle<R> {
    let Services { egress: runner, events, limits, permit } = services;
    let mut timing = timing;
    if let Some(ms) = policy.empty_timeout_ms {
        timing.empty_timeout = Duration::from_millis(ms);
    }
    let (tx, rx) = mpsc::channel(256);
    let span = tracing::info_span!("room", project = %project, id = %id);
    let handle = RoomHandle { project: project.clone(), id: id.clone(), media: media.clone(), tx: tx.clone() };
    let (egress, egress_events) = egress::Outputs::new(runner);
    let actor = RoomActor::<R> {
        room: dom::Room::new(id, policy),
        members: HashMap::new(),
        producers: HashMap::new(),
        history: History::new(timing.history_len),
        timing,
        self_tx: tx.downgrade(),
        commands: 0,
        started_at: crate::wire::now_ms(),
        media_ops: Vec::new(),
        wants: layers::Wants::default(),
        rates: rates::LayerRates::default(),
        data: data::DataRouter::default(),
        data_sources: HashMap::new(),
        speakers: speakers::Speakers::default(),
        inspector: inspect::Inspector::default(),
        egress,
        auto: composite::Auto::default(),
        hooks: hooks::Hooks::new(events, project.clone()),
        project,
        meter: meter::Meter::default(),
        permits: permits::Permits::new(limits, permit),
        media,
    };
    tokio::spawn(actor.run(rx, egress_events, reaper, generation).instrument(span));
    handle
}

struct RoomActor<R: RoomMedia> {
    /// The project the room belongs to.
    project: dom::ProjectId,
    room: dom::Room,
    /// When the room started (server ms).
    started_at: u64,
    /// Links of currently connected members (reconnecting members have none).
    members: HashMap<dom::UserId, MemberLink>,
    producers: HashMap<dom::TrackId, R::Producer>,
    history: History,
    timing: RoomTiming,
    /// Weak, so the actor does not keep its own channel open forever.
    self_tx: mpsc::WeakSender<RoomCommand<R>>,
    /// Counter for server-initiated command ids.
    commands: u64,
    /// Producer pauses (`true`) / resumes queued by the last command.
    media_ops: Vec<(dom::TrackId, bool)>,
    /// Wanted simulcast layers per track (publisher side).
    wants: layers::Wants,
    /// Measured per-layer bitrates (for the ladder).
    rates: rates::LayerRates,
    /// Data topics: publishers, subscribers, samples.
    data: data::DataRouter,
    /// Per topic id, the room-side data producer data channel subscribers
    /// consume.
    data_sources: HashMap<u16, R::DataSource>,
    /// Who is talking.
    speakers: speakers::Speakers,
    /// The session inspector's timeline and stats.
    inspector: inspect::Inspector,
    /// Egress outputs.
    egress: egress::Outputs<R::Tap>,
    /// The room's own recording.
    auto: composite::Auto,
    /// Server events (webhooks).
    hooks: hooks::Hooks,
    /// Usage so far (metering).
    meter: meter::Meter,
    /// What it uses of its project's quota.
    permits: permits::Permits,
    media: R,
}

impl<R: RoomMedia> RoomActor<R> {
    async fn run(mut self, mut rx: mpsc::Receiver<RoomCommand<R>>, mut egress_events: mpsc::UnboundedReceiver<egress::EgressEvent>, reaper: Reaper, generation: u64) {
        tracing::info!("room started");
        self.hook_room(false);
        self.open_data_sources().await;
        self.watch_speakers();
        let mut empty_since = Some(Instant::now());
        let mut sample = tokio::time::interval(rates::SAMPLE_EVERY);
        sample.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut data_tick = tokio::time::interval(data::FLUSH_EVERY);
        data_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut usage_tick = tokio::time::interval_at(Instant::now() + self.timing.usage_every, self.timing.usage_every);
        usage_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            self.meter_tick();
            self.release_permits();
            let deadline = empty_since.map(|t| t + self.timing.empty_timeout);
            tokio::select! {
                command = rx.recv() => {
                    let Some(command) = command else { break };
                    self.handle(command);
                    self.flush_media().await;
                    self.flush_speakers().await;
                    self.auto_record();
                    self.flush_egress().await;
                    if self.room.ended {
                        reaper.end(generation).await;
                        tracing::info!("room ended");
                        break;
                    }
                    empty_since = if self.room.is_empty() { empty_since.or_else(|| Some(Instant::now())) } else { None };
                }
                Some(event) = egress_events.recv() => {
                    self.egress_event(event);
                    self.flush_egress().await;
                    self.flush_media().await;
                }
                _ = sample.tick() => {
                    self.sample_layer_rates().await;
                    if self.auto_record() {
                        self.flush_egress().await;
                        self.flush_media().await;
                    }
                }
                _ = data_tick.tick(), if self.data_active() => self.data_flush(),
                _ = usage_tick.tick() => self.report_usage(false),
                () = async { sleep_until(deadline.unwrap_or_else(Instant::now)).await }, if deadline.is_some() => {
                    if reaper.reap(generation).await {
                        break;
                    }
                    empty_since = Some(Instant::now());
                }
            }
        }
        self.permits.room_is_over();
        self.end_recordings(&mut egress_events).await;
        self.final_usage(&mut rx).await;
        self.hook_room(true);
        tracing::info!("room closed");
    }

    fn owns(&self, user_id: &dom::UserId, connection: u64) -> bool {
        self.room.participants.get(user_id).is_some_and(|p| p.connection == connection)
    }

    fn handle(&mut self, command: RoomCommand<R>) {
        match command {
            RoomCommand::Connect { request, resume_rev, link, reply } => {
                let _ = reply.send(self.connect(request, resume_rev, link));
            }
            RoomCommand::Disconnect { user_id, connection } => self.disconnect(user_id, connection),
            RoomCommand::GraceExpired { user_id, connection } => {
                if self.apply(dom::Command::GraceExpired { user_id: user_id.clone(), connection }).is_ok_and(|n| n > 0) {
                    tracing::info!(user = %user_id, "grace expired; removed");
                }
            }
            RoomCommand::Leave { user_id, reason, connection } => {
                if connection.is_none_or(|c| self.owns(&user_id, c)) {
                    self.members.remove(&user_id);
                }
                let _ = self.apply(dom::Command::Leave { user_id, reason, connection });
            }
            RoomCommand::AuthorizePublish { user_id, kind, source, reply } => {
                let _ = reply.send(self.room.authorize_publish(&user_id, kind, source).map_err(Into::into));
            }
            RoomCommand::Publish { user_id, connection, producer, kind, source, orientation, paused, layers, reply } => {
                let track_id = dom::TrackId::new(producer.id());
                let track = dom::Track { id: track_id.clone(), owner: user_id, kind, source, paused, orientation, layers };
                // On failure the producer is dropped here, which stops the media.
                let result = self.apply(dom::Command::Publish { track, connection }).map(|_| {
                    self.producers.insert(track_id.clone(), producer);
                    // Owner-paused or muted: stop forwarding from the start.
                    if self.room.tracks.get(&track_id).is_some_and(|t| t.paused) {
                        self.media_ops.push((track_id.clone(), true));
                    }
                    track_id
                });
                let _ = reply.send(result);
            }
            RoomCommand::AuthorizeSubscribe { user_id, track_id, reply } => {
                let result = self.room.authorize_subscribe(&user_id, &track_id).map(|()| self.room.tracks.get(&track_id).map(|t| t.layers.clone()).unwrap_or_default());
                let _ = reply.send(result.map_err(Into::into));
            }
            RoomCommand::Apply { command, reply } => {
                let result = self.apply(command).map(|_| self.room.rev);
                let _ = reply.send(result);
            }
            RoomCommand::PostChat { post, reply } => {
                let result = self.room.post_chat(post).map_err(EngineError::from).map(|posted| {
                    self.emit(&posted.events);
                    posted.message
                });
                let _ = reply.send(result);
            }
            RoomCommand::CreateInvite { request, reply } => {
                let result = self.room.create_invite(request).map_err(EngineError::from).map(|(invite, events)| {
                    self.emit(&events);
                    invite
                });
                let _ = reply.send(result);
            }
            RoomCommand::Want { user_id, connection, track_id, consumer_id, layer } => self.set_want(user_id, connection, &track_id, consumer_id, layer),
            RoomCommand::LayersCheck { track_id, hold } => self.layers_check(&track_id, hold),
            RoomCommand::LayerRates { track_ids, reply } => {
                let _ = reply.send(Ok(self.layer_rates(&track_ids)));
            }
            RoomCommand::CloseInvite { invite_id, command, reply } => {
                let _ = reply.send(self.close_invite(&invite_id, command));
            }
            RoomCommand::DataOpen { user_id, topic, reply } => {
                let _ = reply.send(self.data_open(&user_id, &topic));
            }
            RoomCommand::DataClose { user_id, topic, reply } => {
                let _ = reply.send(self.data_close(&user_id, &topic));
            }
            RoomCommand::DataSend { user_id, topic, samples, reply } => {
                let _ = reply.send(self.data_send(&user_id, &topic, &samples));
            }
            RoomCommand::DataSubscribe { user_id, topic, channel, reply } => {
                let _ = reply.send(self.data_subscribe(&user_id, &topic, channel));
            }
            RoomCommand::DataIn { user_id, topic, frame } => self.data_in(&user_id, &topic, &frame),
            RoomCommand::Speakers(update) => self.on_speakers(update),
            RoomCommand::Note { user_id, kind, detail } => self.inspect_note(&user_id, kind, detail),
            RoomCommand::Stats { user_id, report } => self.inspect_stats(user_id, report),
            command @ (RoomCommand::EgressStart { .. } | RoomCommand::EgressGet { .. } | RoomCommand::EgressList { .. } | RoomCommand::EgressStop { .. } | RoomCommand::EgressKick { .. }) => self.egress_command(command),
            RoomCommand::Inspect { reply } => {
                let _ = reply.send(Ok(self.inspect()));
            }
            RoomCommand::Usage { bytes } => self.meter.bytes += bytes,
            RoomCommand::Quality { user_id, samples } => self.hooks.quality(&user_id, samples),
            RoomCommand::Info { reply } => {
                let _ = reply.send(Ok(self.info()));
            }
            RoomCommand::ServerData { topic, samples, reply } => {
                let _ = reply.send(self.server_data(&topic, samples));
            }
            RoomCommand::DataUnsubscribe { user_id, topic, reply } => {
                let _ = reply.send(self.data_unsubscribe(&user_id, &topic));
            }
            RoomCommand::ChatHistory { before, limit, reply } => {
                let (page, more) = self.room.chat_history(before.as_deref(), limit);
                let _ = reply.send(Ok((page.into_iter().map(w::chat_message).collect(), more)));
            }
        }
    }
}
