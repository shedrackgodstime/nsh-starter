# nsh-starter — project skeleton (no code yet)

Status: **layers 1–2 proven; layer 3 written, awaiting CLI proof.**
`crates/core` holds a tested facade slice (`cargo test`, no NSH);
`ext/app-native` holds the real `#[class]` adapter against published
NSH 0.12.0 (`cargo test` + pinned‑surface + architecture tests). A
second section (Notes) was added end‑to‑end through the intended path
(core variant + DTO table rows + TSX page; no new class methods) as the
genericity proof. `src/` TSX is written but unverified until
`nsh check/test` runs via GitHub Actions (see "Proving layer 3" below).
See the frozen contract below.

## The three layers

```text
crates/   THE APP. Pure Rust domain/state (query, command, sync, storage
          contracts). No NSH dependency, ever — testable with plain cargo,
          no NSH toolchain, no display. Like nsh-core itself, this layer
          stays valid by what it is not allowed to link.

ext/      NSH ADAPTER on top of crates/. Exists only to translate between
          NSH (components/classes/modules, generated TS types) and the core
          facade, and to implement the core's host ports with platform APIs
          (SQLite store, transport, scheduler, notifications…). Decides
          nothing about the domain.

src/      TSX PRESENTATION on top of ext/. Renders core snapshots, captures
          user intent, holds screen-local state (drafts, dialogs, filters).
          Branches on presentation state only — never on domain state.
```

Dependency arrows (compile-time facts, not conventions):

```text
src/ (TSX) ──imports──▶ ext specifier (app-native, generated types)
ext/ ──depends──▶ crates/core facade + nsh-core/nsh-base
crates/ ──depends──▶ (nothing NSH; host ports are traits it defines)
```

One owner per piece of state (NSH mixed-mode rule): Rust core owns domain
state and returns read-only `Signal` accessors or listener-fed mirrors;
TSX writes only through intent calls. Each subdirectory's README states
what may and must never live in it.

## Directory map

| Path | Contains (later) | Never contains |
|---|---|---|
| `App.tsx` | entry shell: `mount(Window …)`, root stacks only | page logic, data fetching |
| `src/ui/` | app styled layer over `nsh/base` (variant/size/states/slots) + the one status renderer | domain branching, colors as literals |
| `src/services/` | TS seam to ext: snapshot mirrors (seeded, replaced wholesale), intent functions | domain rules, direct ext imports elsewhere |
| `src/pages/` | one page (NavPage) per file; forms, steps, screen-local state | validation that must not drift, mutations of mirrors |
| `src/components/` | shared presentational pieces used by several pages | fetching, domain decisions |
| `crates/core/` | the application: facade, ports (traits), domain state/rules, pure presentation mapping | NSH imports, widgets, platform code |
| `ext/app-native/src/lib.rs` | `#[native_module]` registry — the only door to TSX | logic |
| `ext/…/src/class.rs` | the one `#[class]` facade: snapshot accessors + intent methods | workflow/policy decisions |
| `ext/…/src/components/` | only things drawn in Rust: native platform views, GPU/per-frame surfaces | screens, domain components |
| `ext/…/src/platform/` | host-port implementations: store, transport, scheduler, storage, connectivity, push | app sections, domain enum matching |

## Integration points (decided at coding time, not now)

- `app-model` (sibling project, public at
  `github.com/shedrackgodstime/app-model`): the reusable state core,
  consumed as a git dependency pinned by rev (`0202e16…`, verified
  resolving; crates.io 0.3.0 is yanked). Adopted in Exp 3: `crates/core`
  delegates lifecycles to app‑model's composition spine (store adapter,
  commands, queries; facade wiring only) with `ext`/TSX unchanged. The
  store adapter is in‑memory (lifecycle‑logic proof per app‑model §10
  labelling); a durable SQLite adapter behind the same traits is
  platform work.
- NSH version: `ext/app-native` pins published `0.12.0` from crates.io
  (path deps on a checkout remain the alternative when tracking `main`;
  all `nsh-*` crates from one source, at the CLI's version).
- `.nsh/` (generated types/tsconfig) appears with the first real `nsh`
  command on a machine that has the CLI; it is git-ignored, never edited.

## Review protocol

Read the README in each directory before approving the tree. When code
starts, it starts layer by layer: `crates/` proofs (`cargo test`, no NSH)
→ adapter (`cargo check`) → TSX (`nsh check/test/run` where the CLI
exists). No layer is written before the one below it is proven.

## Proving layer 3 (GitHub Actions)

This environment has no `nsh` CLI and cannot install one (Termux), so
the TSX layer is proven via `.github/workflows/layer3-nsh.yml`:

1. `git init` + commit + push this repo to GitHub (your remote/creds).
2. Actions tab → **nsh-layer3** → Run workflow (or push to `main`).
3. The `rust` job re‑proves layers 1–2; the `nsh` job installs NSH via
   the official `native-shell/setup-nsh@v1` action on `ubuntu-24.04`
   (glibc 2.39 + GTK 4.14+), then runs `nsh check` (TSX against
   declarations generated from the Rust adapter) and headless
   `nsh test` (`App.test.tsx`: press → intent → core snapshot back in
   TSX). Green there proves the runtime join that cannot be proven here.

## Frozen layer contract (agreed 2026‑12‑30, from tracing NSH + UtmeLab)

Traced lessons folded in: NSH enforces boundaries by linkability (core
depends on no platform/JS; app crates depend on `nsh-core` only; TSX
imports only registered native modules). UtmeLab's grep‑over‑paths script
decayed: a 450‑line per‑file cap measurably *caused* sharding into
delegate modules (its class sat at 448–450 lines while `operations/`
grew outside the rules), and TSX grew session logic where core snapshots
were not page‑ready. Therefore this contract is structural, not scripted:

- **Core facade has a constant surface**: sections (`snapshot(section)`,
  `on(section, listener)`), one typed `Intent` enum + `execute(intent)`
  (never stringly‑typed actions), typed outcomes. Sequencing, scheduling
  and retry live inside core lifecycles (atomic commit + delivery‑intent
  enqueue in one transaction); the core calls host ports, hosts implement
  ports. Snapshots are **page‑ready**: flat view‑models with derived
  facts (`can_submit`, phase) already computed by the pure `ui` mapping —
  TSX is never the place to reshape or re‑derive them.
- **The adapter's responsibility is frozen — not its method count.**
  > app-native is an application boundary adapter, not an application
  > extension. Its responsibility is to expose application capabilities
  > to the NSH runtime and implement host‑specific infrastructure ports.
  > It must not own domain behaviour, application workflows, business
  > decisions, or independent application state. All application
  > behaviour remains owned by app-core.

  File separation (`class.rs`/`dto.rs`) is **not** responsibility
  separation: a method per feature is how an adapter becomes a second
  app. A new method is justified only by a genuinely new core
  capability or host capability — decide per addition: domain operation
  → core; platform capability → port in `ext/`; new data shape → DTOs;
  presentation behaviour → TSX. The current surface (`new`,
  `initialize`, `snapshot`, `on`, `execute`, plus `#[module]` platform
  functions) is pinned by test as a *tripwire* forcing that decision
  deliberately, not as an objective of five forever. The `Application`
  handle is touched only inside the class impl; organizing helpers are
  **value‑only conversions** (core values in, DTOs out) and never
  receive the handle, so delegate modules cannot sequence core calls.
  No `operations/` category, and **no per‑file line caps** (caps cause
  sharding, not thinness). New core variants break ext's exhaustive
  matches — one mechanical arm per feature, compile‑forced.
  The growing side (`dto.rs`) is generated from frozen machinery, not
  hand‑written per feature: core's generic `Snapshot<Item>` shape, the
  adapter's one generic `snapshot_dto` conversion, and a `tagged_enum!`
  macro that expands DTO unions from a variant table. A feature adds
  table rows + an item DTO (vocabulary data); conversion code is reused,
  never rewritten. `class.rs` stays static/generic; `dto.rs` grows only
  as data.
  Implementing a platform capability is allowed (e.g. performing the
  OS notification request); implementing application behaviour with it
  is not (deciding *when* a notification should fire is core policy).
- **TSX mirrors are replace‑wholesale only**: seeded from a real snapshot,
  replaced when the adapter reports a new one; APIs return
  snapshot‑or‑error (no `undefined` fallback that invites local mutation).
  Pages render through `src/ui/`'s status renderer and hold screen‑local
  state only (drafts, dialogs, filters, tabs).
- **Proof order per feature**: core `cargo test` (rule + projections,
  headless) → adapter `cargo check` + pin test → TSX `nsh check/test`.
  UI‑only changes after that never recompile Rust (hot update); core
  changes pay compile once, at capability time.
