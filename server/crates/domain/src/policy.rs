//! Room policy: limits and rules a room enforces.

use crate::access::Role;
use crate::types::Limits;

/// Rules for shared room state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatePolicy {
    /// Roles that may write any key (others need `state:write:<key>`).
    pub writers: Vec<Role>,
    /// Max serialized size of one value.
    pub max_value_bytes: usize,
    /// Max number of keys.
    pub max_keys: usize,
    /// Max serialized size of all values together.
    pub max_total_bytes: usize,
}

impl Default for StatePolicy {
    fn default() -> Self {
        Self { writers: vec![Role::Host], max_value_bytes: 8 * 1024, max_keys: 32, max_total_bytes: 32 * 1024 }
    }
}

/// Rules for chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPolicy {
    /// Messages included in a join snapshot.
    pub tail: usize,
    /// Messages kept in memory for `chat.history`.
    pub keep: usize,
    /// Recent `client_msg_id`s remembered per user (idempotent retries).
    pub dedupe_per_user: usize,
}

impl Default for ChatPolicy {
    fn default() -> Self {
        Self { tail: 50, keep: 500, dedupe_per_user: 64 }
    }
}

/// Who may ask or be asked to co-host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CohostMode {
    /// Nobody can become a co-host.
    Closed,
    /// Only holders of `invite` can invite; audience cannot request.
    InviteOnly,
    /// Audience may request; holders of `invite` may invite and answer.
    RequestApprove,
    /// Requests are accepted automatically.
    Open,
}

/// Co-hosting rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CohostPolicy {
    /// Who may ask.
    pub mode: CohostMode,
    /// How long an invitation stays pending.
    pub invite_timeout_ms: u64,
    /// Maximum participants with the co-host role.
    pub max_cohosts: usize,
}

impl Default for CohostPolicy {
    fn default() -> Self {
        Self { mode: CohostMode::RequestApprove, invite_timeout_ms: 60_000, max_cohosts: 12 }
    }
}

/// Whom an automatic recording has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Recorded {
    /// Everyone publishing.
    #[default]
    Everyone,
    /// The hosts only, without co-hosts.
    Hosts,
}

/// The room records itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordingPolicy {
    /// Who is in it.
    pub who: Recorded,
    /// The layout's name; `None`: the room's scene.
    pub layout: Option<String>,
    /// `None`: the first camera's.
    pub orientation: Option<crate::types::Orientation>,
    /// Record declared data topics beside it.
    pub include_data: bool,
}

/// Everything a room enforces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    /// Capacity limits.
    pub limits: Limits,
    /// Shared state rules.
    pub state: StatePolicy,
    /// Chat rules.
    pub chat: ChatPolicy,
    /// Co-hosting rules.
    pub cohost: CohostPolicy,
    /// Declared data topics.
    pub data: crate::data::DataPolicy,
    /// How long the room may stay empty before it closes; `None`: the
    /// server's default.
    pub empty_timeout_ms: Option<u64>,
    /// Record every live; `None`: only when asked to.
    pub recording: Option<RecordingPolicy>,
}
