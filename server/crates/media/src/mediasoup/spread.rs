//! A room on several workers. A mediasoup worker is one thread,
//! so a room with one router stops growing when that core is busy. Hosts,
//! recordings and speaker detection stay on the room's home; viewers past
//! what its worker takes get a router on another, and the tracks they watch
//! are piped there, once each.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use ::mediasoup::prelude::*;
use ::mediasoup::router::PipeProducerToRouterError;

use super::{codecs, RtcNetwork};
use crate::placement::{self, Seat};
use crate::MediaError;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn failed<E: std::fmt::Display>(what: &'static str) -> impl Fn(E) -> MediaError {
    move |e| MediaError::Engine(format!("{what}: {e}"))
}

/// A worker, the port all its clients share, and the streams it sends.
struct Slot {
    worker: Worker,
    server: WebRtcServer,
    load: Arc<AtomicUsize>,
}

/// Every worker of this server.
pub(super) struct Pool {
    slots: Vec<Slot>,
    turn: AtomicUsize,
    /// Streams a worker takes before rooms spread.
    full: usize,
    _manager: WorkerManager,
}

impl Pool {
    pub(super) async fn start(workers: usize, network: &RtcNetwork, full: usize) -> Result<Self, MediaError> {
        let manager = WorkerManager::new();
        let mut slots = Vec::with_capacity(workers.max(1));
        for _ in 0..workers.max(1) {
            let worker = manager.create_worker(WorkerSettings::default()).await.map_err(failed("create worker"))?;
            let listen = ListenInfo {
                protocol: Protocol::Udp,
                ip: network.listen_ip,
                announced_address: network.announced_address.clone(),
                expose_internal_ip: false,
                port: None,
                port_range: Some(network.ports.clone()),
                flags: None,
                send_buffer_size: None,
                recv_buffer_size: None,
            };
            let server = worker.create_webrtc_server(WebRtcServerOptions::new(WebRtcServerListenInfos::new(listen))).await.map_err(failed("media port (one per worker)"))?;
            slots.push(Slot { worker, server, load: Arc::default() });
        }
        tracing::info!(workers = slots.len(), "mediasoup workers started");
        Ok(Self { slots, turn: AtomicUsize::new(0), full, _manager: manager })
    }

    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    fn loads(&self) -> Vec<usize> {
        self.slots.iter().map(|s| s.load.load(Ordering::Relaxed)).collect()
    }

    async fn place(&self, slot: usize) -> Result<Place, MediaError> {
        let router = self.slots[slot].worker.create_router(RouterOptions::new(codecs())).await.map_err(failed("create router"))?;
        let direct = router.create_direct_transport(DirectTransportOptions::default()).await.map_err(failed("create direct transport"))?;
        Ok(Place { slot, router, direct, tracks: Mutex::default(), topics: Mutex::default(), bringing: tokio::sync::Mutex::default() })
    }
}

/// The room on one worker. Away from home it lasts as long as a viewer is
/// there, and what was brought closes with it.
pub(super) struct Place {
    slot: usize,
    pub(super) router: Router,
    /// Where our code sends and receives data channel messages.
    pub(super) direct: DirectTransport,
    /// Tracks piped here.
    tracks: Mutex<HashMap<ProducerId, Producer>>,
    /// Our data producers here, by the id of the home's.
    topics: Mutex<HashMap<DataProducerId, DataProducer>>,
    /// One at a time: a track is piped once, however many ask for it.
    bringing: tokio::sync::Mutex<()>,
}

/// A room: its home, and the other workers it's on.
pub(super) struct Spread {
    pool: Arc<Pool>,
    pub(super) home: Arc<Place>,
    others: Mutex<Vec<Weak<Place>>>,
    growing: tokio::sync::Mutex<()>,
    /// Tracks published now: what a viewer is expected to receive.
    pub(super) published: Arc<AtomicUsize>,
}

impl std::fmt::Debug for Spread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spread").field("home", &self.home.slot).field("others", &lock(&self.others).len()).finish_non_exhaustive()
    }
}

impl Spread {
    pub(super) async fn new(pool: Arc<Pool>) -> Result<Self, MediaError> {
        let slot = placement::for_room(&pool.loads(), pool.turn.fetch_add(1, Ordering::Relaxed));
        let home = Arc::new(pool.place(slot).await?);
        Ok(Self { pool, home, others: Mutex::default(), growing: tokio::sync::Mutex::default(), published: Arc::default() })
    }

    fn elsewhere(&self) -> Vec<Arc<Place>> {
        let mut others = lock(&self.others);
        others.retain(|p| p.strong_count() > 0);
        others.iter().filter_map(Weak::upgrade).collect()
    }

    /// The port clients of `place` connect to.
    pub(super) fn server(&self, place: &Place) -> WebRtcServer {
        self.pool.slots[place.slot].server.clone()
    }

    /// A place for one who publishes: the home, where it's one connection
    /// without viewers' streams.
    pub(super) fn publisher(&self) -> (Arc<Place>, Arc<Seat>) {
        (self.home.clone(), Seat::new(&self.pool.slots[self.home.slot].load, 0))
    }

    /// A place for one more viewer.
    pub(super) async fn viewer(&self) -> Result<(Arc<Place>, Arc<Seat>), MediaError> {
        let _growing = self.growing.lock().await;
        let places: Vec<Arc<Place>> = std::iter::once(self.home.clone()).chain(self.elsewhere()).collect();
        let slot = placement::for_viewer(&self.pool.loads(), &places.iter().map(|p| p.slot).collect::<Vec<_>>(), self.pool.full);
        let place = match places.into_iter().find(|p| p.slot == slot) {
            Some(place) => place,
            None => {
                let place = Arc::new(self.pool.place(slot).await?);
                lock(&self.others).push(Arc::downgrade(&place));
                tracing::info!(worker = slot, "room spreads to another worker");
                place
            }
        };
        let seat = Seat::new(&self.pool.slots[slot].load, self.published.load(Ordering::Relaxed).max(1));
        Ok((place, seat))
    }

    /// Have track `id` at `place`.
    pub(super) async fn bring_track(&self, place: &Place, id: ProducerId) -> Result<(), MediaError> {
        if place.slot == self.home.slot || place.has(id) {
            return Ok(());
        }
        let _bringing = place.bringing.lock().await;
        if place.has(id) {
            return Ok(());
        }
        let mut options = PipeToRouterOptions::new(place.router.clone());
        // Workers talk over loopback UDP, and a burst can overrun a socket.
        options.enable_rtx = true;
        let pipe = self.home.router.pipe_producer_to_router(id, options).await.map_err(|e| match e {
            PipeProducerToRouterError::ProducerNotFound(id) => MediaError::NotFound(id.to_string()),
            e => MediaError::Engine(format!("pipe track: {e}")),
        })?;
        // It closes with the track, or here, whichever is first.
        let mut tracks = lock(&place.tracks);
        tracks.retain(|_, copy| !copy.closed());
        tracks.insert(id, pipe.pipe_producer.into_inner());
        Ok(())
    }

    /// The data producer at `place` that says what the home's `id` says.
    /// Not piped: a pipe loses which subscribers a message is for.
    pub(super) async fn bring_topic(&self, place: &Place, id: DataProducerId) -> Result<DataProducerId, MediaError> {
        if place.slot == self.home.slot {
            return Ok(id);
        }
        let there = |place: &Place| lock(&place.topics).get(&id).map(DataProducer::id);
        if let Some(there) = there(place) {
            return Ok(there);
        }
        let _bringing = place.bringing.lock().await;
        if let Some(there) = there(place) {
            return Ok(there);
        }
        let topic = place.direct.produce_data(DataProducerOptions::new_direct()).await.map_err(failed("direct data producer"))?;
        let there = topic.id();
        lock(&place.topics).insert(id, topic);
        Ok(there)
    }

    /// The home's data producer `id` at every other place that has it.
    pub(super) fn topics(&self, id: DataProducerId) -> Vec<DataProducer> {
        self.elsewhere().iter().filter_map(|p| lock(&p.topics).get(&id).cloned()).collect()
    }
}

impl Place {
    fn has(&self, id: ProducerId) -> bool {
        lock(&self.tracks).get(&id).is_some_and(|copy| !copy.closed())
    }
}

#[cfg(test)]
#[path = "spread_tests.rs"]
mod tests;
