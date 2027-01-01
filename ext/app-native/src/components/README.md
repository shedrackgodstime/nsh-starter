# ext/…/src/components/ — only what must be drawn in Rust

One file per component, registered in `lib.rs`. A component belongs here
only if it is: a native platform view (PDF surface, web view, camera,
system pickers…), a GPU/per-frame surface (chart, editor surface), or a
hard interaction TSX cannot follow at frame rate.

Ordinary screens, cards, lists and forms are TSX (`src/`). If a component
here starts containing domain branching, the branching moves to the
core's presentation mapping and this directory keeps only rendering.

Placeholder — no code yet, by design. See ../../../../README.md.
