//! The policy a room starts with when nobody gave it one: its project's
//! own, else the server's.

use std::fmt::Debug;
use std::sync::Arc;

use allez_domain::{Policy, ProjectId};

/// Projects' own default policies. They may change while the server runs: a
/// room keeps the one it started with.
pub trait ProjectPolicies: Send + Sync + Debug + 'static {
    /// `project`'s, whole; `None`: it has the server's.
    fn policy(&self, project: &ProjectId) -> Option<Policy>;
}

/// The server's default, and projects' own.
#[derive(Debug, Clone)]
pub(crate) struct Defaults {
    pub(crate) server: Policy,
    pub(crate) projects: Option<Arc<dyn ProjectPolicies>>,
}

impl Defaults {
    pub(crate) fn of(&self, project: &ProjectId) -> Policy {
        self.projects.as_ref().and_then(|p| p.policy(project)).unwrap_or_else(|| self.server.clone())
    }
}
