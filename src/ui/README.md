# src/ui/ — the app's styled layer

Built before pages (Coding Guides). Wraps `nsh/base` primitives into the
app's own controls — each taking `variant`, `size`, states and slots,
never raw colors or radii — styled with semantic theme tokens only
(`bg-primary`, `text-muted-foreground`; raw hex/palette classes belong
nowhere in the app).

Also lives here: the single status renderer (a DataSlot-style component)
that branches on the core's presentation enum (`SectionView` and friends
from `crates/core`'s pure ui mapping) and renders skeleton/content/empty/
unavailable accordingly. Pages consume this renderer; they never branch
on domain or snapshot status themselves.

Placeholder — no code yet, by design. See ../../README.md.
