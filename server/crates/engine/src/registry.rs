//! `RoomRegistry`: finds or starts the actor for a room, keyed by its
//! project and id: two projects can both have `lobby`.
//!
//! The registry map is the only shared lock in the engine, and it is held
//! only to look up / insert / remove a handle; never across room work.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use allez_domain as dom;
use allez_media::MediaEngine;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::defaults::Defaults;
use crate::error::EngineError;
use crate::limits::{Limit, Limits};
use crate::room_actor::{self, RoomHandle, RoomTiming};

/// A room's key: its project and its id.
pub type RoomKey = (dom::ProjectId, dom::RoomId);

type Entries<R> = HashMap<RoomKey, (u64, RoomHandle<R>)>;

/// Ended rooms and until when their id refuses joins.
type Tombstones = HashMap<RoomKey, Instant>;

/// How long an ended room's id keeps refusing joins (at least this, and at
/// least twice the resume grace), so nobody silently rejoins a fresh room.
const ENDED_TTL: Duration = Duration::from_secs(60);

type ReapFuture = std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
type ReapFn = Box<dyn Fn(RoomKey, u64) -> ReapFuture + Send + Sync>;

/// Lets a room actor remove itself, but only if it is still the registered one.
pub(crate) struct Reaper {
    key: RoomKey,
    remove: ReapFn,
    end: ReapFn,
}

impl Reaper {
    pub(crate) async fn reap(&self, generation: u64) -> bool {
        (self.remove)(self.key.clone(), generation).await
    }

    /// The room was ended: remove it and keep a tombstone for its id.
    pub(crate) async fn end(&self, generation: u64) {
        (self.end)(self.key.clone(), generation).await;
    }
}

/// Registry of live rooms.
#[derive(Debug)]
pub struct RoomRegistry<E: MediaEngine> {
    media: E,
    defaults: Defaults,
    timing: RoomTiming,
    rooms: Arc<Mutex<Entries<E::Room>>>,
    ended: Arc<Mutex<Tombstones>>,
    generation: Arc<AtomicU64>,
    egress: Option<Arc<dyn crate::egress::EgressRunner>>,
    /// Joins may start rooms (else only `create` does).
    auto_create: bool,
    events: crate::events::Events,
    limits: Limits,
}

impl<E: MediaEngine> Clone for RoomRegistry<E> {
    fn clone(&self) -> Self {
        Self { media: self.media.clone(), defaults: self.defaults.clone(), timing: self.timing, rooms: self.rooms.clone(), ended: self.ended.clone(), generation: self.generation.clone(), egress: self.egress.clone(), auto_create: self.auto_create, events: self.events.clone(), limits: self.limits.clone() }
    }
}

impl<E: MediaEngine> RoomRegistry<E> {
    /// New registry.
    pub(crate) fn new(media: E, defaults: Defaults, timing: RoomTiming, egress: Option<Arc<dyn crate::egress::EgressRunner>>, auto_create: bool, events: crate::events::Events, limits: Limits) -> Self {
        Self { media, defaults, timing, rooms: Arc::default(), ended: Arc::default(), generation: Arc::default(), egress, auto_create, events, limits }
    }

    /// The policy `project`'s next room gets.
    pub fn default_policy(&self, project: &dom::ProjectId) -> dom::Policy {
        self.defaults.of(project)
    }

    /// The running room, starting it if needed.
    pub async fn get_or_start(&self, project: &dom::ProjectId, id: &dom::RoomId) -> Result<RoomHandle<E::Room>, EngineError> {
        let key = (project.clone(), id.clone());
        let mut rooms = self.rooms.lock().await;
        if let Some((_, handle)) = rooms.get(&key) {
            return Ok(handle.clone());
        }
        if !self.auto_create {
            return Err(EngineError::NotFound(format!("room {id} has not been created")));
        }
        {
            let mut ended = self.ended.lock().await;
            ended.retain(|_, until| *until > Instant::now());
            if ended.contains_key(&key) {
                return Err(EngineError::Domain(dom::DomainError::RoomEnded));
            }
        }
        // Nobody could join it: don't leave an empty room behind.
        drop(self.limits.take(project, Limit::Participants)?);
        self.start(&mut rooms, key, self.defaults.of(project)).await
    }

    /// Start room `id` with its own `policy` (Server API). A live room is a
    /// conflict; an ended one may start again at once.
    pub async fn create(&self, project: &dom::ProjectId, id: &dom::RoomId, policy: dom::Policy) -> Result<RoomHandle<E::Room>, EngineError> {
        let key = (project.clone(), id.clone());
        let mut rooms = self.rooms.lock().await;
        if rooms.get(&key).is_some_and(|(_, h)| !h.is_closed()) {
            return Err(EngineError::Conflict(format!("room {id} is live")));
        }
        self.ended.lock().await.remove(&key);
        self.start(&mut rooms, key, policy).await
    }

    async fn start(&self, rooms: &mut Entries<E::Room>, key: RoomKey, policy: dom::Policy) -> Result<RoomHandle<E::Room>, EngineError> {
        let permit = self.limits.take(&key.0, Limit::Rooms)?;
        let media = self.media.create_room().await?;
        let generation = self.generation.fetch_add(1, Ordering::Relaxed);
        let (project, id) = key.clone();
        let handle = room_actor::spawn(project, id, media, policy, self.timing, self.reaper(key.clone()), generation, room_actor::Services { egress: self.egress.clone(), events: self.events.clone(), limits: self.limits.clone(), permit });
        rooms.insert(key, (generation, handle.clone()));
        Ok(handle)
    }

    /// Forget a room handle that turned out to be closed (so the next call starts a fresh one).
    pub async fn forget(&self, handle: &RoomHandle<E::Room>) {
        let key = (handle.project.clone(), handle.id.clone());
        let mut rooms = self.rooms.lock().await;
        if rooms.get(&key).is_some_and(|(_, h)| h.is_closed()) {
            rooms.remove(&key);
        }
    }

    /// Every live room's handle.
    pub async fn handles(&self) -> Vec<RoomHandle<E::Room>> {
        self.rooms.lock().await.values().map(|(_, h)| h.clone()).collect()
    }

    /// The live rooms of `project`, the newest first.
    pub async fn of_project(&self, project: &dom::ProjectId) -> Vec<RoomHandle<E::Room>> {
        let mut rooms: Vec<_> = self.rooms.lock().await.iter().filter(|((p, _), (_, h))| p == project && !h.is_closed()).map(|(_, r)| r.clone()).collect();
        // Generations count up as rooms start.
        rooms.sort_unstable_by_key(|(generation, _)| std::cmp::Reverse(*generation));
        rooms.into_iter().map(|(_, h)| h).collect()
    }

    /// The live room `id` of `project`, if any (never starts one).
    pub async fn get(&self, project: &dom::ProjectId, id: &dom::RoomId) -> Option<RoomHandle<E::Room>> {
        self.rooms.lock().await.get(&(project.clone(), id.clone())).map(|(_, h)| h.clone())
    }

    /// Number of live rooms.
    pub async fn len(&self) -> usize {
        self.rooms.lock().await.len()
    }

    /// Whether no rooms are live.
    pub async fn is_empty(&self) -> bool {
        self.len().await == 0
    }

    fn reaper(&self, key: RoomKey) -> Reaper {
        let rooms = self.rooms.clone();
        let (rooms_e, ended) = (self.rooms.clone(), self.ended.clone());
        let ttl = ENDED_TTL.max(self.timing.resume_grace * 2);
        Reaper {
            key,
            end: Box::new(move |id, generation| {
                let (rooms, ended) = (rooms_e.clone(), ended.clone());
                Box::pin(async move {
                    let mut rooms = rooms.lock().await;
                    if rooms.get(&id).is_some_and(|(g, _)| *g == generation) {
                        rooms.remove(&id);
                    }
                    ended.lock().await.insert(id, Instant::now() + ttl);
                    true
                })
            }),
            remove: Box::new(move |id, generation| {
                let rooms = rooms.clone();
                Box::pin(async move {
                    let mut rooms = rooms.lock().await;
                    if rooms.get(&id).is_some_and(|(g, _)| *g == generation) {
                        rooms.remove(&id);
                        true
                    } else {
                        false
                    }
                })
            }),
        }
    }
}
