//! Value‑only conversions between core types and TS faces — mostly
//! generated from frozen machinery, so features add data, not code.
//!
//! Frozen machinery (write once, every feature reuses):
//!   - `tagged_enum!` declares a tagged DTO union from a table.
//!   - `snapshot_dto` converts the core's generic `Snapshot<Item>`
//!     for any item DTO via one item‑conversion function.
//!
//! Per feature, the only hand‑written additions are vocabulary: one
//! table row per intent/outcome variant, one item DTO struct, one
//! item conversion closure. No function here receives the
//! `Application` handle, so this module cannot sequence core calls —
//! that confinement is what keeps helpers from becoming a delegate
//! layer. Exhaustive matches are the other tripwire: a new core
//! variant is a compile error here until handled.

use app_core::ui::{Phase as CorePhase, SectionView as CoreView, Snapshot as CoreSnapshot};
use app_core::{Intent as CoreIntent, Outcome as CoreOutcome, SectionId as CoreSectionId};
use nsh_core::element::JsValue;
use nsh_core::prelude::*;

/// Declares a tagged DTO union from a variant table.
/// Struct variants take `{ field: Type }` payloads; unit variants stand alone.
macro_rules! tagged_enum {
    (
        tag = $tag:literal,
        $(#[$enum_meta:meta])*
        enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident
                $( { $( $(#[$field_meta:meta])* $field:ident : $field_ty:ty ),+ $(,)? } )?
            ),+ $(,)?
        }
    ) => {
        #[derive(Debug, Clone, PartialEq, JsObject)]
        #[prop(tag = $tag, exact)]
        $(#[$enum_meta])*
        pub enum $name {
            $( $(#[$variant_meta])* $variant $( { $( $(#[$field_meta])* $field: $field_ty ),+ } )? ),+
        }
    };
}

/// A readable section of application state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum SectionDto {
    /// The tasks section.
    Tasks,
    /// The notes section.
    Notes,
}

impl From<SectionDto> for CoreSectionId {
    fn from(section: SectionDto) -> Self {
        match section {
            SectionDto::Tasks => CoreSectionId::Tasks,
            SectionDto::Notes => CoreSectionId::Notes,
        }
    }
}

tagged_enum! {
    tag = "kind",
    /// An intent, as TS sends it: one tagged union, converted exhaustively
    /// to the core's typed `Intent` (never stringly‑typed actions).
    enum IntentDto {
        /// Add a task with this title.
        AddTask {
            /// The task title (blank titles are rejected by the core).
            title: String
        },
        /// Flip a task's done state.
        ToggleTask {
            /// The task id.
            id: u64
        },
        /// Remove a task.
        RemoveTask {
            /// The task id.
            id: u64
        },
        /// Add a note.
        AddNote {
            /// The note title (blank titles are rejected by the core).
            title: String,
            /// The note body.
            body: String
        },
        /// Remove a note.
        RemoveNote {
            /// The note id.
            id: u64
        },
        /// Attempt delivery of everything pending.
        SyncNow
    }
}

impl From<IntentDto> for CoreIntent {
    fn from(intent: IntentDto) -> Self {
        match intent {
            IntentDto::AddTask { title } => CoreIntent::AddTask { title },
            IntentDto::ToggleTask { id } => CoreIntent::ToggleTask { id },
            IntentDto::RemoveTask { id } => CoreIntent::RemoveTask { id },
            IntentDto::AddNote { title, body } => CoreIntent::AddNote { title, body },
            IntentDto::RemoveNote { id } => CoreIntent::RemoveNote { id },
            IntentDto::SyncNow => CoreIntent::SyncNow,
        }
    }
}

tagged_enum! {
    tag = "kind",
    /// The typed result of an intent, as TS receives it.
    enum OutcomeDto {
        /// Committed locally; delivery may still be pending.
        Committed,
        /// Refused by the core; nothing changed.
        Rejected {
            /// Machine‑readable reason (e.g. `blank_title`).
            reason: String
        },
        /// A delivery attempt finished.
        Synced {
            /// Records acknowledged by transport in this attempt.
            acked: u64,
            /// Records still waiting for delivery.
            still_pending: u64
        }
    }
}

impl From<CoreOutcome> for OutcomeDto {
    fn from(outcome: CoreOutcome) -> Self {
        match outcome {
            CoreOutcome::Committed => OutcomeDto::Committed,
            CoreOutcome::Rejected { reason } => OutcomeDto::Rejected {
                reason: reason.to_owned(),
            },
            CoreOutcome::Synced {
                acked,
                still_pending,
            } => OutcomeDto::Synced {
                acked: acked as u64,
                still_pending: still_pending as u64,
            },
        }
    }
}

/// Whether a section has anything to show yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PropEnum)]
pub enum PhaseDto {
    /// No items yet.
    Empty,
    /// Items are present.
    Ready,
}

impl From<CorePhase> for PhaseDto {
    fn from(phase: CorePhase) -> Self {
        match phase {
            CorePhase::Empty => PhaseDto::Empty,
            CorePhase::Ready => PhaseDto::Ready,
        }
    }
}

/// One task row, ready to render.
#[derive(Debug, Clone, PartialEq, JsObject)]
#[non_exhaustive]
pub struct TaskDto {
    /// The task id.
    pub id: u64,
    /// The task title.
    pub title: String,
    /// Whether the task is done.
    pub done: bool,
}

/// One note row, ready to render.
#[derive(Debug, Clone, PartialEq, JsObject)]
#[non_exhaustive]
pub struct NoteDto {
    /// The note id.
    pub id: u64,
    /// The note title.
    pub title: String,
    /// The note body.
    pub body: String,
    /// Words in the body (derived by the core).
    pub word_count: u64,
}

/// The generic snapshot face, for any item DTO. Generated conversions
/// (`snapshot_dto`) produce this for every section uniformly.
#[derive(Debug, Clone, PartialEq, JsObject)]
#[non_exhaustive]
pub struct SnapshotDto<I: JsValue> {
    /// Empty or ready.
    pub phase: PhaseDto,
    /// The section's items.
    pub items: Vec<I>,
    /// Committed mutations not yet acknowledged by transport.
    pub pending_delivery: u64,
}

/// The frozen generic conversion: core generic snapshot + one item
/// conversion → DTO snapshot, for any section. Features reuse this;
/// they never hand‑write a per‑section snapshot conversion again.
pub fn snapshot_dto<I: JsValue, C>(
    snapshot: &CoreSnapshot<C>,
    convert: fn(&C) -> I,
) -> SnapshotDto<I> {
    SnapshotDto {
        phase: PhaseDto::from(snapshot.phase),
        items: snapshot.items.iter().map(convert).collect(),
        pending_delivery: snapshot.pending_delivery as u64,
    }
}

tagged_enum! {
    tag = "section",
    /// A section's page‑ready snapshot, tagged by section. Each variant
    /// carries that section's generic snapshot fields plus its derived
    /// facts, flattened by the frozen generic conversion.
    enum SnapshotViewDto {
        /// The tasks section snapshot.
        Tasks {
            /// Empty or ready.
            phase: PhaseDto,
            /// The tasks.
            items: Vec<TaskDto>,
            /// Every task is done (false when empty).
            all_done: bool,
            /// Committed mutations not yet acknowledged by transport.
            pending_delivery: u64
        },
        /// The notes section snapshot.
        Notes {
            /// Empty or ready.
            phase: PhaseDto,
            /// The notes.
            items: Vec<NoteDto>,
            /// Total words across all note bodies (core‑derived).
            total_words: u64,
            /// Committed mutations not yet acknowledged by transport.
            pending_delivery: u64
        }
    }
}

impl From<&CoreView> for SnapshotViewDto {
    fn from(view: &CoreView) -> Self {
        match view {
            CoreView::Tasks(tasks) => {
                let generic = snapshot_dto(&tasks.snapshot, |item| TaskDto {
                    id: item.id,
                    title: item.title.clone(),
                    done: item.done,
                });
                SnapshotViewDto::Tasks {
                    phase: generic.phase,
                    items: generic.items,
                    all_done: tasks.all_done,
                    pending_delivery: generic.pending_delivery,
                }
            }
            CoreView::Notes(notes) => {
                let generic = snapshot_dto(&notes.snapshot, |item| NoteDto {
                    id: item.id,
                    title: item.title.clone(),
                    body: item.body.clone(),
                    word_count: item.word_count,
                });
                SnapshotViewDto::Notes {
                    phase: generic.phase,
                    items: generic.items,
                    total_words: notes.total_words,
                    pending_delivery: generic.pending_delivery,
                }
            }
        }
    }
}
