//! Pure presentation mapping: domain state → page‑ready snapshots.
//!
//! Everything a page needs to render — flat items, derived facts
//! (`all_done`, `pending_delivery`, phase) — is computed here, in the
//! core, and tested without a screen. TSX receives these snapshots
//! wholesale and never reshapes or re‑derives them. No widgets, no
//! copy, no platform types.
//!
//! [`Snapshot`] is the frozen, reusable shape every section is built
//! from: sections differ in their item view type and derived facts,
//! never in the snapshot mechanics. The adapter's DTO conversion is
//! written once against this generic shape (see `ext/app-native`), so
//! new sections reuse it instead of hand‑writing new conversions.

use app_model::query::QueryState;
use app_model::ui::{SectionView as RenderIntent, section_view};

use crate::ports::{Note, Task};

/// Whether a section has anything to show yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Empty,
    Ready,
}

/// The frozen generic snapshot every section is built from:
/// page‑ready items, phase derived from emptiness, and the count of
/// committed-but-undelivered work. Domain sections embed this and add
/// only their own derived facts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot<Item> {
    pub phase: Phase,
    pub items: Vec<Item>,
    /// Committed mutations not yet acknowledged by transport.
    pub pending_delivery: usize,
}

impl<Item> Snapshot<Item> {
    pub fn new(items: Vec<Item>, pending_delivery: usize) -> Self {
        let phase = if items.is_empty() {
            Phase::Empty
        } else {
            Phase::Ready
        };
        Self {
            phase,
            items,
            pending_delivery,
        }
    }
}

/// One row of the tasks section, ready to render.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskView {
    pub id: u64,
    pub title: String,
    pub done: bool,
}

/// The page‑ready snapshot of the tasks section: the generic snapshot
/// of task views plus this section's derived fact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionSnapshot {
    pub snapshot: Snapshot<TaskView>,
    /// Every item is done (derived; false when empty).
    pub all_done: bool,
}

/// One note row, ready to render, with its derived word count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteView {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub word_count: u64,
}

/// The page‑ready snapshot of the notes section: generic snapshot
/// plus this section's derived total.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotesSectionSnapshot {
    pub snapshot: Snapshot<NoteView>,
    pub total_words: u64,
}

/// Every section's page‑ready view, tagged by section. The adapter's
/// DTO union mirrors this enum variant for variant (exhaustive).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SectionView {
    Tasks(SectionSnapshot),
    Notes(NotesSectionSnapshot),
}

/// Map persisted notes + outbox into the section snapshot. Pure.
pub fn notes_snapshot(notes: &[Note], pending_delivery: usize) -> NotesSectionSnapshot {
    let items: Vec<NoteView> = notes
        .iter()
        .map(|note| NoteView {
            id: note.id,
            title: note.title.clone(),
            body: note.body.clone(),
            word_count: note.body.split_whitespace().count() as u64,
        })
        .collect();
    let total_words = items.iter().map(|item| item.word_count).sum();
    NotesSectionSnapshot {
        snapshot: Snapshot::new(items, pending_delivery),
        total_words,
    }
}

/// Phase via app‑model's own render mapping (`section_view`), so the
/// presentation decision is app‑model's, not reinvented here. Falls
/// back to item presence only for states the mapping leaves open.
fn phase_of<T>(state: &QueryState<T>, has_items: bool) -> Phase {
    match section_view(state) {
        RenderIntent::Content {
            data_present: true, ..
        } => Phase::Ready,
        _ if has_items => Phase::Ready,
        _ => Phase::Empty,
    }
}

/// Page‑ready tasks snapshot from a live query state.
pub fn tasks_section(state: &QueryState<Vec<Task>>, pending_delivery: usize) -> SectionSnapshot {
    let items = state.data.as_deref().unwrap_or(&[]);
    let mut snapshot = tasks_snapshot(items, pending_delivery);
    snapshot.snapshot.phase = phase_of(state, !items.is_empty());
    snapshot
}

/// Page‑ready notes snapshot from a live query state.
pub fn notes_section(
    state: &QueryState<Vec<Note>>,
    pending_delivery: usize,
) -> NotesSectionSnapshot {
    let items = state.data.as_deref().unwrap_or(&[]);
    let mut snapshot = notes_snapshot(items, pending_delivery);
    snapshot.snapshot.phase = phase_of(state, !items.is_empty());
    snapshot
}

/// Map persisted tasks + outbox into the section snapshot. Pure.
pub fn tasks_snapshot(tasks: &[Task], pending_delivery: usize) -> SectionSnapshot {
    let items: Vec<TaskView> = tasks
        .iter()
        .map(|task| TaskView {
            id: task.id,
            title: task.title.clone(),
            done: task.done,
        })
        .collect();
    let all_done = !items.is_empty() && items.iter().all(|item| item.done);
    SectionSnapshot {
        snapshot: Snapshot::new(items, pending_delivery),
        all_done,
    }
}
