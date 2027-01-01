# ext/…/src/platform/ — host-port implementations

The core (`crates/core`) defines ports as traits; this directory
implements them with NSH/platform APIs:

- store — the durable SQLite-backed implementation of the core's
  transaction/store port (same atomic domain for composition + delivery)
- transport — HTTP/WebSocket over the platform network stack, reporting
  typed outcomes to the core (no retry policy here; the core decides)
- scheduler/clock — timers and wakeups the core's delivery/lifecycle
  coordination asks for
- system storage, connectivity, files, local notifications, push binding

Generic capability plumbing only: this directory knows platforms, not app
sections. Application meaning (which section a notification belongs to,
when to prompt) is core policy, supplied through the ports.

Implemented so far: `LoopbackTransport` (acknowledges every record) in
`mod.rs`, proving the port wiring end‑to‑end. Durable SQLite store,
platform‑stack transport, and real scheduler/timers are pending behind
the same traits. See ../../../../README.md.
