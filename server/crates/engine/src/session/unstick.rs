//! Trial-up: after congestion mediasoup's downlink estimate can
//! stall low and stop probing, leaving a viewer on a low layer long after
//! the link recovered. When the priority subscription sits below the layer
//! it may have and the estimate stays flat, ask mediasoup to assume enough
//! for one layer more, briefly, capped at that layer. If the estimate holds
//! afterwards the viewer stays up; if not, wait twice as long next time.

use std::time::Duration;

use tokio::time::Instant;

/// Trial-up settings.
#[derive(Debug, Clone, Copy)]
pub struct TrialConfig {
    /// How long a viewer must be stuck before the first trial.
    pub wait: Duration,
    /// The longest wait (it doubles after each failed trial).
    pub max_wait: Duration,
    /// How long a trial holds the floor.
    pub length: Duration,
    /// How long after the floor goes the estimate is judged.
    pub judge_after: Duration,
}

impl Default for TrialConfig {
    fn default() -> Self {
        Self { wait: Duration::from_secs(10), max_wait: Duration::from_secs(60), length: Duration::from_secs(3), judge_after: Duration::from_secs(2) }
    }
}

/// The estimate counts as still climbing if it rises this much.
const CLIMBING: f64 = 1.1;

/// The floor asks this much over what one more layer needs.
const FLOOR_MARGIN: f64 = 1.15;

/// The wait after a trial that held: climb the next layer soon.
const CHAIN: Duration = Duration::from_secs(2);

/// A trial worked if the estimate keeps this share of the floor.
const HELD: f64 = 0.85;

/// A subscription that could take one layer more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub consumer: String,
    /// The layer mediasoup forwards now.
    pub layer: u8,
    /// Measured rates of that layer and the next.
    pub rate: u64,
    pub next_rate: u64,
}

/// What the session must do.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Floor the downlink at `floor` and cap `consumer` at `layer`.
    Start { consumer: String, layer: u8, floor: u64 },
    /// Remove the floor and `consumer`'s trial cap.
    Release { consumer: String },
}

#[derive(Debug)]
struct Trial {
    consumer: String,
    floor: u64,
    started: Instant,
    released: Option<Instant>,
}

/// One viewer connection's trial-up state.
#[derive(Debug)]
pub struct Unstick {
    cfg: TrialConfig,
    wait: Duration,
    /// Since when, and from which estimate, the candidate has been stuck.
    stuck: Option<(Instant, u64)>,
    trial: Option<Trial>,
}

impl Unstick {
    pub fn new(cfg: TrialConfig) -> Self {
        Self { cfg, wait: cfg.wait, stuck: None, trial: None }
    }

    /// The consumer under trial, if any.
    pub fn on_trial(&self) -> Option<&str> {
        self.trial.as_ref().filter(|t| t.released.is_none()).map(|t| t.consumer.as_str())
    }

    /// Call once per tick with the estimate and the subscription that
    /// could go up (`None`: nothing to do, e.g. at its cap or no video).
    pub fn step(&mut self, now: Instant, estimate: Option<u64>, candidate: Option<Candidate>) -> Action {
        if let Some(trial) = &mut self.trial {
            match trial.released {
                None if now - trial.started >= self.cfg.length => {
                    trial.released = Some(now);
                    return Action::Release { consumer: trial.consumer.clone() };
                }
                Some(at) if now - at >= self.cfg.judge_after => {
                    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let held = estimate.is_some_and(|e| e >= (trial.floor as f64 * HELD) as u64);
                    // Held: the link takes more; try the next layer soon.
                    self.wait = if held { CHAIN } else { (self.wait.max(self.cfg.wait) * 2).min(self.cfg.max_wait) };
                    tracing::debug!(floor = trial.floor, ?estimate, held, next_wait = ?self.wait, "trial judged");
                    self.trial = None;
                    self.stuck = None;
                }
                _ => {}
            }
            return Action::None;
        }
        let (Some(estimate), Some(c)) = (estimate, candidate) else {
            self.stuck = None;
            return Action::None;
        };
        let (since, from) = *self.stuck.get_or_insert((now, estimate));
        #[allow(clippy::cast_precision_loss)]
        if estimate as f64 > from as f64 * CLIMBING {
            // Climbing on its own: let mediasoup get there.
            self.stuck = Some((now, estimate));
            return Action::None;
        }
        if now - since < self.wait {
            return Action::None;
        }
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let floor = ((estimate.max(c.rate) - c.rate + c.next_rate) as f64 * FLOOR_MARGIN).round() as u64;
        self.trial = Some(Trial { consumer: c.consumer.clone(), floor, started: now, released: None });
        Action::Start { consumer: c.consumer, layer: c.layer + 1, floor }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);

    fn cand() -> Candidate {
        Candidate { consumer: "c".into(), layer: 0, rate: 100_000, next_rate: 200_000 }
    }

    /// Steps once a second; returns the actions that weren't `None`.
    fn run(u: &mut Unstick, t: &mut Instant, secs: u64, estimate: u64, c: Option<&Candidate>) -> Vec<Action> {
        let mut out = vec![];
        for _ in 0..secs {
            let a = u.step(*t, Some(estimate), c.cloned());
            if a != Action::None {
                out.push(a);
            }
            *t += S;
        }
        out
    }

    #[test]
    fn a_flat_estimate_gets_a_trial_one_layer_up() {
        let mut u = Unstick::new(TrialConfig::default());
        let mut t = Instant::now();
        assert_eq!(run(&mut u, &mut t, 10, 150_000, Some(&cand())), [], "within the wait");
        let a = run(&mut u, &mut t, 1, 150_000, Some(&cand()));
        // (150 k - 100 k + 200 k) × 1.15
        assert_eq!(a, [Action::Start { consumer: "c".into(), layer: 1, floor: 287_500 }]);
        assert_eq!(u.on_trial(), Some("c"));
        let a = run(&mut u, &mut t, 3, 150_000, Some(&cand()));
        assert_eq!(a, [Action::Release { consumer: "c".into() }], "after the trial length");
        assert_eq!(u.on_trial(), None);
    }

    #[test]
    fn failed_trials_back_off_and_a_held_one_chains() {
        let mut u = Unstick::new(TrialConfig::default());
        let mut t = Instant::now();
        // stuck 10 s, trial 3 s, judged 2 s later: failed.
        assert_eq!(run(&mut u, &mut t, 16, 150_000, Some(&cand())).len(), 2);
        assert_eq!(run(&mut u, &mut t, 20, 150_000, Some(&cand())), [], "the wait doubled to 20 s");
        assert_eq!(run(&mut u, &mut t, 6, 150_000, Some(&cand())).len(), 2);
        // Next trial after 40 s; this one holds (the link is back).
        assert_eq!(run(&mut u, &mut t, 40, 150_000, Some(&cand())), []);
        assert_eq!(run(&mut u, &mut t, 4, 150_000, Some(&cand())).len(), 2);
        let _ = run(&mut u, &mut t, 2, 400_000, Some(&cand()));
        assert_eq!(run(&mut u, &mut t, 2, 400_000, Some(&cand())), [], "held: the next layer after 2 s");
        assert_eq!(run(&mut u, &mut t, 1, 400_000, Some(&cand())).len(), 1);
    }

    #[test]
    fn a_climbing_estimate_or_no_candidate_never_trials() {
        let mut u = Unstick::new(TrialConfig::default());
        let mut t = Instant::now();
        let mut e = 150_000;
        for _ in 0..30 {
            e = e * 12 / 10;
            assert_eq!(u.step(t, Some(e), Some(cand())), Action::None);
            t += S;
        }
        assert_eq!(run(&mut u, &mut t, 30, 150_000, None), []);
    }
}
