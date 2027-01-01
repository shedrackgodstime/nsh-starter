# src/pages/ — one page per file

Each file is one NavPage: its sections (rendered through `src/ui/`'s
status renderer), its forms and step order, its screen-local state
(a draft, an open dialog, a filter, the selected tab), and the intents
it forwards to `src/services/`.

Pages never: fetch or call the adapter directly, validate domain rules,
parse domain formats, mutate snapshot mirrors, or branch on snapshot
status (the ui-layer renderer owns that mapping). If a page needs a
decision the core hasn't made, the decision is added to the core's
presentation mapping — not invented here.

The first page (a Home section or two) is created when coding starts.
Frozen page contract (see ../../README.md): pages hold screen‑local
state only. Domain‑derived facts (all‑answered/can‑submit, session phase,
remaining time) arrive precomputed in the snapshot — a page that finds
itself computing one is reporting a missing core mapping, which is fixed
in `crates/core`'s pure `ui` layer, never locally.

Implemented so far: `Notes.tsx` (renders the notes snapshot wholesale,
forwards add/remove intents; derives nothing). Unverified until
`nsh check` on a CLI machine. See ../../README.md.
