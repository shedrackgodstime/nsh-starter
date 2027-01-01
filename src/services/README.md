# src/services/ — the TS seam to the Rust core

The only place that talks to `ext/`:

- `native.ts` is the sole importer of the `app-native` specifier.
  Everything else imports services.
- Snapshot mirrors: accessors returned by the adapter's `#[class]`
  (read-only `Signal`s per NSH's mixed-mode rule), or listener-fed mirrors
  for per-instance state. Mirrors are seeded from a real core snapshot and
  replaced wholesale when the adapter reports a new one — never mutated
  locally, never fabricated with literals.
- Intent functions (`signIn`, `submit…`, `refresh…`): validate nothing,
  decide nothing; they forward user intent to the adapter and surface the
  core's typed outcome to the caller.

Pages hold screen-local state (drafts, dialogs, filters, tabs). Domain
state has exactly one writer — the core — and this directory is its only
view. Frozen mirror contract (see ../../README.md):

- Core snapshots are page‑ready (flat, derived facts precomputed), so
  mirroring is wholesale replacement only: seed once, replace on report.
  No reshaping, no re‑deriving (no local `can_submit`, no projection
  maps built here).
- Intent APIs return snapshot‑or‑error — never an `undefined`/fallback
  path that would invite local mutation of a mirror. A failed intent
  changes nothing locally; the next snapshot is the truth.
- Page phase/state that is domain‑derived (e.g. session phase) comes from
  the snapshot, not from a parallel TS state machine.

Implemented: `native.ts` seeds/replaces both mirrors from adapter
reports and forwards typed intents (add/toggle/remove task, add/remove
note, sync). Unverified until `nsh check` on a CLI machine. See
../../README.md.
