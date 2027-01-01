//! Host‑port implementations for the proof slice.
//!
//! The core (`app-core`) defines the ports; this module is where a real
//! host plugs in platform machinery behind the same traits: durable
//! SQLite storage behind `Store`, the platform network stack behind
//! `Transport`, platform timers behind `Scheduler`. The slice below is
//! loopback‑grade (acknowledges everything) and exists so the adapter
//! composition is real end‑to‑end; durable/platform implementations
//! replace it here without touching the facade class or TSX.

pub mod sqlite;

use app_core::ports::Transport;

/// Loopback transport: acknowledges every payload immediately.
pub struct LoopbackTransport;

impl Transport for LoopbackTransport {
    fn send(&self, _payload: &str) -> Result<(), String> {
        Ok(())
    }
}
