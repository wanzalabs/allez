//! Per-connection token buckets. Only chat, state and layout
//! changes (`media.set_visibility`, `media.set_preference`) are limited
//! for now: a blanket limit would break joins in full rooms (one subscribe +
//! resume per remote track) until it is sized for that.

use std::time::Duration;

use tokio::time::Instant;

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    rate_per_sec: f64,
    burst: f64,
    last: Instant,
}

impl Bucket {
    fn new(rate_per_sec: f64, burst: f64) -> Self {
        Self { tokens: burst, rate_per_sec, burst, last: Instant::now() }
    }

    /// Take one token, or say how long until one is available.
    fn take(&mut self, now: Instant) -> Result<(), Duration> {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate_per_sec).min(self.burst);
        self.last = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((1.0 - self.tokens) / self.rate_per_sec))
        }
    }
}

/// Buckets of one connection.
#[derive(Debug)]
pub(crate) struct RateLimiter {
    chat: Bucket,
    state: Bucket,
    profile: Bucket,
    /// Generous: a 12-tile layout change is a burst of 12.
    layout: Bucket,
    /// `stats.report`: one per 2 s.
    stats: Bucket,
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self { chat: Bucket::new(2.0, 5.0), state: Bucket::new(10.0, 10.0), profile: Bucket::new(5.0, 5.0), layout: Bucket::new(20.0, 40.0), stats: Bucket::new(0.5, 1.0) }
    }
}

impl RateLimiter {
    /// `Err(retry_after)` when message type `t` is over its limit.
    pub(crate) fn check(&mut self, t: &str) -> Result<(), Duration> {
        let now = Instant::now();
        match t {
            "chat.send" => self.chat.take(now),
            "state.set" | "state.delete" => self.state.take(now),
            "participant.update" => self.profile.take(now),
            "media.set_visibility" | "media.set_preference" => self.layout.take(now),
            "stats.report" => self.stats.take(now),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::RateLimiter;

    #[tokio::test(start_paused = true)]
    async fn chat_bursts_then_refills() {
        let mut limiter = RateLimiter::default();
        for _ in 0..5 {
            limiter.check("chat.send").unwrap();
        }
        let wait = limiter.check("chat.send").unwrap_err();
        assert!(wait.as_millis() <= 500);
        assert!(limiter.check("media.subscribe").is_ok(), "joins are not limited");
        tokio::time::advance(wait).await;
        limiter.check("chat.send").unwrap();
    }
}
