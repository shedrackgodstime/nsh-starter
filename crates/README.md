# crates/ — the application

This is the app. Everything domain lives here: state ownership, rules,
the sync/query/command lifecycles (via `app-model`, see root README),
persistence contracts, and the pure mapping from domain state to
presentation intent (`SectionView`-style enums with no widgets in them).

Rules, enforced by Cargo rather than by documents:

- No crate here may depend on `nsh-*`, any platform toolkit, or the
  adapter in `ext/`. If it needs a store, transport, clock, or scheduler,
  it defines a port (trait) and the host in `ext/` implements it.
- `cargo test` on this workspace must pass with no NSH toolchain, no
  display, and no network-dependent services (in-memory/SQLite adapters
  in tests prove logic; production adapters live in `ext/`).
- One crate per responsibility, added only when the first module needs
  it (e.g. a separate storage or client crate later) — never speculatively.

Frozen facade contract (see ../README.md):

- The facade surface is constant: sections (`snapshot`, `on`) and one
  typed `Intent` enum with `execute`. Features arrive as new enum
  variants + rules + tests here — never as new adapter methods.
- Snapshots are page‑ready: flat view‑models, derived facts (`can_submit`,
  phase, remaining time) precomputed by the pure `ui` mapping. If TSX
  would have to reshape or re‑derive a snapshot, this layer is incomplete
  — fix it here, not in TSX.
- Sequencing (commit → enqueue → deliver/retry, scheduling) lives in core
  lifecycles and calls host ports; hosts never sequence core calls.
- Intents are typed enums end‑to‑end (no stringly‑typed action names).

Implemented: `core/` delegates lifecycles to `app-model`'s spine —
store adapter (`store.rs`, in‑memory, staged‑clone transactions),
commands (`commands.rs`, sealed path via `Composition::execute`),
queries (`queries.rs` over the store, bootstrap‑published baseline),
facade (`app.rs`: snapshot/on/execute + guarded SyncNow) and pure
`ui` mapping through app‑model's `section_view`. Headless tests prove
commit+enqueue atomicity, rejection ownership, wholesale subscription,
derived facts, fail‑closed delivery retention, and restart recovery
over the same store. The durable SQLite adapter now lives in
`ext/app-native/src/platform/` behind the same generic facade; this
crate keeps the in‑memory adapter for tests. See ../README.md.
