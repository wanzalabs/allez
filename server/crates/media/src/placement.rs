//! Which worker (CPU core) serves whom.
#![cfg_attr(not(feature = "mediasoup"), allow(dead_code))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Streams to viewers a worker takes before a room spreads to another:
/// mediasoup's own advice for one core.
pub(crate) const FULL: usize = 500;

/// The worker for a room's next viewer. `loads` is what every worker sends;
/// `mine` are those the room is on, its home first, and `full` what one
/// takes. Filling one before going
/// to the next keeps small rooms on one core, where nothing is copied.
pub(crate) fn for_viewer(loads: &[usize], mine: &[usize], full: usize) -> usize {
    if let Some(&room_left) = mine.iter().find(|&&w| loads[w] < full) {
        return room_left;
    }
    let least = |workers: &mut dyn Iterator<Item = usize>| workers.min_by_key(|&w| loads[w]);
    let (all, own) = (least(&mut (0..loads.len())).unwrap_or(0), least(&mut mine.iter().copied()).unwrap_or(0));
    // Copying the room's tracks to one more worker has to be worth it.
    if loads[all] + full / 10 < loads[own] { all } else { own }
}

/// The worker for a new room: the least busy, taking turns when several are.
pub(crate) fn for_room(loads: &[usize], turn: usize) -> usize {
    let n = loads.len();
    (0..n).map(|i| (turn + i) % n).min_by_key(|&w| loads[w]).unwrap_or(0)
}

/// One viewer connection's share of a worker. It counts for as many streams
/// as it's expected to receive from the start, so that a crowd joining at
/// once doesn't all go to the same worker.
#[derive(Debug)]
pub(crate) struct Seat {
    load: Arc<AtomicUsize>,
    held: AtomicUsize,
    used: AtomicUsize,
}

/// One stream of a seat.
#[derive(Debug)]
pub(crate) struct Stream(Arc<Seat>);

impl Seat {
    pub(crate) fn new(load: &Arc<AtomicUsize>, expected: usize) -> Arc<Self> {
        load.fetch_add(expected, Ordering::Relaxed);
        Arc::new(Self { load: load.clone(), held: AtomicUsize::new(expected), used: AtomicUsize::new(0) })
    }

    pub(crate) fn stream(self: &Arc<Self>) -> Stream {
        if self.used.fetch_add(1, Ordering::Relaxed) >= self.held.load(Ordering::Relaxed) {
            self.held.fetch_add(1, Ordering::Relaxed);
            self.load.fetch_add(1, Ordering::Relaxed);
        }
        Stream(self.clone())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.used.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.load.fetch_sub(*self.held.get_mut(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_fills_a_worker_before_the_next() {
        assert_eq!(for_viewer(&[499, 0, 0], &[0], FULL), 0);
        assert_eq!(for_viewer(&[500, 20, 10], &[0], FULL), 2, "the least busy");
        assert_eq!(for_viewer(&[500, 0, 40], &[0, 2], FULL), 2, "one it's already on");
    }

    #[test]
    fn when_all_are_full_it_evens_out() {
        assert_eq!(for_viewer(&[900, 700, 800], &[0, 1, 2], FULL), 1);
        assert_eq!(for_viewer(&[900, 600], &[0], FULL), 1, "much less busy");
        assert_eq!(for_viewer(&[640, 600], &[0], FULL), 0, "not worth a copy");
        assert_eq!(for_viewer(&[10_000], &[0], FULL), 0, "one worker takes everyone");
    }

    #[test]
    fn rooms_take_turns_among_the_least_busy() {
        assert_eq!((0..4).map(|turn| for_room(&[0, 0, 0], turn)).collect::<Vec<_>>(), [0, 1, 2, 0]);
        assert_eq!(for_room(&[5, 9, 3], 0), 2);
    }

    #[test]
    fn a_seat_counts_from_the_start_and_until_it_ends() {
        let load = Arc::new(AtomicUsize::new(0));
        let now = || load.load(Ordering::Relaxed);
        let seat = Seat::new(&load, 2);
        assert_eq!(now(), 2);
        let streams = [seat.stream(), seat.stream(), seat.stream()];
        assert_eq!(now(), 3, "one more than expected");
        drop(streams);
        let _again = seat.stream();
        assert_eq!(now(), 3);
        drop((_again, seat));
        assert_eq!(now(), 0);
    }
}
