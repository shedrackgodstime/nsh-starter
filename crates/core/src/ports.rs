//! Host ports the core needs but does not implement itself.
//!
//! Lifecycles (query, command, delivery, composition) come from
//! `app-model`; this core adds only the *domain* and the wiring:
//! domain entities, the store adapter (`store`), commands, queries,
//! and the facade. What a host supplies is transport (payloads out)
//! and scheduling wakeups — persistence itself is the store adapter
//! behind app‑model's store traits (in‑memory here; SQLite in a
//! platform host later, behind the same traits).

use serde::{Deserialize, Serialize};

/// One task in the proof slice's domain. Serialized as a domain row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

/// One note in the proof slice's second section. Serialized as a row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
}

/// Transport port: deliver one committed payload (the canonical JSON
/// the delivering command enqueued). `Err` means the delivery attempt
/// is retryable; app‑model's delivery lifecycle owns retry policy and
/// classification — a failure here never rolls back the local commit.
pub trait Transport: Send + Sync {
    fn send(&self, payload: &str) -> Result<(), String>;
}

/// Scheduler port: the facade wakes the host after each commit that
/// enqueues delivery work; the host drives `Intent::SyncNow` back in
/// (timers, connectivity regain, platform background work…).
pub trait Scheduler: Send + Sync {
    fn wake(&self);
}

/// No‑op scheduler for tests that don't observe wakeups.
pub struct NullScheduler;

impl Scheduler for NullScheduler {
    fn wake(&self) {}
}
