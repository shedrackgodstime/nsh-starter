# ext/ — the NSH adapter (one nshm crate per directory)

`ext/` adapts `crates/` (the app) to NSH. It is a translation layer and a
host, never a second application:

- It may: register NSH faces (components/modules/classes) in its
  `#[native_module]`; convert arguments, DTOs and outcomes between TSX
  and the core facade; implement the core's host ports (store, transport,
  scheduler, platform storage, notifications, push) with NSH/platform
  APIs; draw the few things that must be drawn natively in Rust.
- It must never: decide domain policy (no "after sign-in, also do X"
  sequencing beyond the single facade call it forwards), own domain
  state beyond holding the core `Application` handle, invent DTO fields
  or copy, or grow an `operations/`-style category of domain workflows.

Its own `[workspace]` (like every nshm crate) keeps it out of the
application workspace: `cargo test` in `crates/` never needs NSH.

Frozen adapter contract (see ../README.md):

> app-native is an application boundary adapter, not an application
> extension. Its responsibility is to expose application capabilities
> to the NSH runtime and implement host‑specific infrastructure ports.
> It must not own domain behaviour, application workflows, business
> decisions, or independent application state. All application
> behaviour remains owned by app-core.

File separation is not responsibility separation. Before adding any
adapter method, ask: domain operation → core; platform capability →
port here; new data shape → DTOs; presentation → TSX. A new method
needs a genuinely new core or host capability, never a feature‑specific
operation.

- The class surface is pinned and constant (`new`, `initialize`,
  `snapshot`, `on`, `execute` + platform modules). A pinned‑export test
  fails if the member list grows; features arrive as core enum variants,
  handled here by one exhaustive‑match arm each.
- The `Application` handle is touched only inside the class impl.
  Organizing helpers, if any, take core snapshot *values* and return
  DTOs — they never receive the handle, so they cannot sequence calls.
  There is no `operations/` category to delegate domain modules into.
- No per‑file line caps: UtmeLab's 450‑line cap demonstrably caused
  sharding into uninspected delegate modules instead of thinness.

UtmeLab's drift inventory → where each kind lives here, and what stops
its recreation in `ext/`:

| UtmeLab `ext/` drift site | Here it lives | Recreation is stopped by |
|---|---|---|
| `operations/{auth,onboarding,promo,subscription,syllabus,…}.rs` (per‑domain delegate workflows) | core `Intent` variants + rules (`crates/`); adapter gains one exhaustive match arm in `dto.rs` | generic `execute(intent)` surface — no per‑domain method exists to delegate from; facade exposes no granular verbs to sequence |
| `operations/class.rs` per‑domain `on_*`/`initial_*` pairs | generic `snapshot(section)`/`on(section, …)` | constant surface + pinned member test |
| `operations/runtime.rs` (`subscribe_section` copies, `spawn_pending`, tickers) | one generic subscription in `class.rs`; driving pending work is core `SyncNow` + scheduler port | core lifecycles sequence internally; ports are implemented in `platform/` |
| `operations/{notification,notifications}.rs` policy (when to prompt/resync) | core policy; `platform/` performs the OS request only | platform modules implement declared ports; they hold no `Application` handle (architecture test) |
| `operations/storage.rs`, `platform/auth_storage.rs` | `platform/` port implementations (legitimate host work) | same as above — capability mechanics belong here, decisions don't |
| `snapshots/` DTO population sprawl | `dto.rs`, **generated from frozen machinery**: core's generic `Snapshot<Item>`, one generic `snapshot_dto` conversion, `tagged_enum!` table for intent/outcome unions — features add table rows + item DTOs, not conversion code | exhaustive matches (compile errors on new core variants); dto cannot import the handle (architecture test) |
| `components/{payments,pdf*}.rs` | `components/` **only** for native‑drawn views (PDF surface, payment sheet) | decision logic stays core; a component that starts branching on domain outcomes is the smell, caught by review + inventory pin |
| `operations.rs` → `operations/` rename evading path‑based rules | n/a | **source‑inventory pin test** (`tests/architecture.rs`): any new/split `.rs` file in this crate fails until deliberately re‑pinned with a recorded decision |

Honest residual: nothing compiled prevents an agent from writing
multi‑call sequencing *inside* an existing class method body. What
remains is that the facade offers no granular verbs to sequence (only
snapshot/on/execute/off), helpers cannot obtain the handle, new modules
fail the inventory pin, and a fattened method is conspicuous in the one
file reviewers pin. That is a tripwire system, not a proof — the same
honesty applies to any design here.

Implemented so far (layer 2, `cargo test` green against NSH 0.12.0):
`lib.rs` registry + pinned‑surface test, `class.rs` facade (constant
pinned members, one core call per method), `dto.rs` value‑only
conversions, `platform/mod.rs` loopback transport behind the core's
port. Durable store/transport/scheduler implementations replace the
loopback pieces here later. See ../README.md.
