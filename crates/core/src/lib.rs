//! The application core: domain state, rules, and lifecycles.
//!
//! Lifecycles are delegated to `app-model` (its composition spine:
//! scoped bootstrap, sealed command path, guarded delivery, query
//! manager) — this crate adds only the domain wiring on top. The
//! facade is `app::Application` (constant surface: sections via
//! `snapshot`/`on`, one typed `Intent` enum + `execute`). Each intent
//! is one app‑model `Command` in `commands`; each section is one
//! app‑model `Query` in `queries`; `store` adapts the in‑memory domain
//! to app‑model's composition/delivery store traits; `ports` holds the
//! remaining host ports (transport payloads, scheduler); `ui` is the
//! pure presentation mapping, derived through app‑model's own
//! `section_view`.
//!
//! This crate never depends on NSH or any UI toolkit. The store
//! adapter is in‑memory proof‑grade (app‑model contract §10 labelling:
//! lifecycle logic only); a durable SQLite adapter behind the same
//! traits is the production host form. See ../../README.md.

mod commands;
mod queries;
mod store;

pub mod app;
pub mod ports;
pub mod ui;

pub use app::{Application, Intent, Outcome, SectionId};
pub use store::{DomainRows, MemStore};
