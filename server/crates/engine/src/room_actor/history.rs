//! Recent broadcast frames, so a resuming client can receive what it missed
//! (a diff) instead of a full snapshot. Each frame remembers who could
//! receive it, so a diff never leaks a targeted frame (e.g. an invitation)
//! to someone who couldn't have seen it live.

use std::collections::VecDeque;

use allez_domain::UserId;

#[derive(Debug)]
struct Entry {
    rev: u64,
    frame: String,
    /// `None` = everyone.
    audience: Option<Vec<UserId>>,
}

/// Ring buffer of revision-bearing broadcasts.
#[derive(Debug)]
pub(crate) struct History {
    entries: VecDeque<Entry>,
    capacity: usize,
}

impl History {
    pub(crate) fn new(capacity: usize) -> Self {
        Self { entries: VecDeque::with_capacity(capacity.min(1024)), capacity }
    }

    pub(crate) fn push(&mut self, rev: u64, frame: String, audience: Option<Vec<UserId>>) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry { rev, frame, audience });
    }

    /// Frames after `since` that `reader` was allowed to receive, if the
    /// buffer still covers every revision in `(since, current]`. `None`
    /// means "send a snapshot instead".
    pub(crate) fn since(&self, since: u64, current: u64, reader: &UserId) -> Option<Vec<&str>> {
        if since > current {
            return None;
        }
        if since == current {
            return Some(vec![]);
        }
        let oldest = self.entries.front()?.rev;
        if oldest > since + 1 {
            return None;
        }
        Some(
            self.entries
                .iter()
                .filter(|e| e.rev > since && e.audience.as_ref().is_none_or(|a| a.contains(reader)))
                .map(|e| e.frame.as_str())
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn diff_only_when_fully_covered_and_only_for_the_audience() {
        let mut h = History::new(3);
        for rev in 1..=5 {
            let audience = (rev == 4).then(|| vec!["alice".into()]);
            h.push(rev, format!("f{rev}"), audience);
        }
        // Buffer holds revs 3, 4, 5; rev 4 is only for alice.
        assert_eq!(h.since(2, 5, &"alice".into()), Some(vec!["f3", "f4", "f5"]));
        assert_eq!(h.since(2, 5, &"bob".into()), Some(vec!["f3", "f5"]));
        assert_eq!(h.since(5, 5, &"bob".into()), Some(vec![]));
        assert_eq!(h.since(1, 5, &"bob".into()), None, "rev 2 was evicted");
        assert_eq!(h.since(9, 5, &"bob".into()), None, "client ahead of server: snapshot");
    }
}
