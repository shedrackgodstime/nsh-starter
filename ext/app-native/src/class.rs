//! The facade class TSX holds: the only translation surface between
//! TSX and the core, with a frozen, pinned member list (see `lib.rs`).
//!
//! Every method is a mechanical conversion — arguments in, one core
//! facade call, outcome out — delegated to the value‑only conversions
//! in `dto.rs`. No method sequences multiple core operations (the
//! core's lifecycles already sequence: atomic commit + delivery
//! enqueue), invents fallback values, or decides domain policy. The
//! `Application` handle is touched only in this impl; helpers never
//! receive it. New core variants arrive as exhaustive‑match arms in
//! `dto.rs`, never as new methods here.
//!
//! This file's responsibility is frozen, not its method count:
//! app-native is an application boundary adapter, not an application
//! extension — it exposes core capabilities and implements host ports,
//! and owns no domain behaviour, workflows, decisions, validation, or
//! independent application state. File separation alone does not hold
//! that line (a method per feature is how adapters become second
//! apps); the pinned‑member test in `lib.rs` forces every surface
//! addition through the decision: domain → core, platform → port,
//! shape → DTOs, presentation → TSX.

use std::rc::Rc;
use std::sync::Arc;

use app_core::Application;
use app_core::ports::NullScheduler;
use nsh_core::element::JsError;
use nsh_core::prelude::*;

use crate::dto::{IntentDto, OutcomeDto, SectionDto, SnapshotViewDto};
use crate::platform::LoopbackTransport;
use crate::platform::sqlite::SqliteStore;

/// The application facade TSX drives: snapshots out, intents in.
/// The core (`app-core`) owns all state and decisions; this class only
/// translates, and holds the one live `Application` instance.
#[class]
pub struct NativeApp {
    // Rc, like NSH instances themselves: the application and its
    // listeners live on the engine thread.
    app: Rc<Application<SqliteStore>>,
}

/// The durable store file: the app's data directory in production;
/// a unique temp file per instance under test (instance independence).
fn store_path() -> std::path::PathBuf {
    #[cfg(test)]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static CTR: AtomicU64 = AtomicU64::new(1);
        let n = CTR.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "app-native-class-test-{}-{n}.db",
            std::process::id()
        ))
    }
    #[cfg(not(test))]
    {
        nsh_core::data_dir()
            .map(|dir| dir.join("app.db"))
            .unwrap_or_else(|| std::env::temp_dir().join("app-native.db"))
    }
}

fn open_store() -> Arc<SqliteStore> {
    Arc::new(SqliteStore::open(&store_path()).expect("open sqlite store"))
}

// The impl block: exported docs live on the struct above (a doc
// comment here is a compile error in NSH — plain comments stay in Rust).
#[class]
impl NativeApp {
    /// Create the application with its host ports composed in.
    pub fn new() -> Self {
        Self {
            app: Rc::new(Application::with_store(
                open_store(),
                Arc::new(LoopbackTransport),
                Arc::new(NullScheduler),
            )),
        }
    }

    /// Finish composing the application before first use (async work
    /// such as opening a durable store belongs here, behind the core's
    /// ports). The proof slice composes synchronously in `new`.
    pub async fn initialize(this: Instance<Self>) -> Result<(), JsError> {
        this.with(|_| ());
        Ok(())
    }

    /// The current page‑ready snapshot of a section, tagged by section.
    pub fn snapshot(&self, section: SectionDto) -> Result<SnapshotViewDto, JsError> {
        Ok(SnapshotViewDto::from(&self.app.snapshot(section.into())))
    }

    /// Observe a section: the listener receives each new snapshot
    /// wholesale (posted, in order). The returned stop unsubscribes.
    /// There is no subscribe‑time replay — seed with `snapshot` first,
    /// exactly as `src/services/` mirrors do.
    pub fn on(&self, section: SectionDto, listener: Callback<SnapshotViewDto>) -> Stop {
        let app = Rc::clone(&self.app);
        let subscription = self.app.on(section.into(), move |snapshot| {
            listener.post(SnapshotViewDto::from(snapshot));
        });
        Stop::new(move || app.off(subscription))
    }

    /// Execute one typed intent in the core and return its outcome.
    /// A commit stays committed whatever delivery does later; sync
    /// outcomes report delivery separately.
    pub fn execute(&self, intent: IntentDto) -> Result<OutcomeDto, JsError> {
        Ok(OutcomeDto::from(self.app.execute(intent.into())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{PhaseDto, TaskDto};

    fn tasks_of(app: &NativeApp) -> (PhaseDto, Vec<TaskDto>, bool, u64) {
        match app.snapshot(SectionDto::Tasks).unwrap() {
            SnapshotViewDto::Tasks {
                phase,
                items,
                all_done,
                pending_delivery,
            } => (phase, items, all_done, pending_delivery),
            other => panic!("expected tasks view, got {other:?}"),
        }
    }

    #[test]
    fn intent_then_snapshot_round_trips_through_the_facade() {
        let app = NativeApp::new();
        assert_eq!(tasks_of(&app).0, PhaseDto::Empty);
        assert_eq!(
            app.execute(IntentDto::AddTask {
                title: "Via class".into()
            })
            .unwrap(),
            OutcomeDto::Committed
        );
        let (phase, items, _all_done, pending) = tasks_of(&app);
        assert_eq!(phase, PhaseDto::Ready);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Via class");
        assert_eq!(pending, 1);
    }

    #[test]
    fn blank_title_is_rejected_by_the_core_not_the_class() {
        let app = NativeApp::new();
        assert_eq!(
            app.execute(IntentDto::AddTask { title: "  ".into() })
                .unwrap(),
            OutcomeDto::Rejected {
                reason: "blank_title".into()
            }
        );
        assert!(tasks_of(&app).1.is_empty());
    }

    #[test]
    fn syncnow_acknowledges_pending_delivery() {
        let app = NativeApp::new();
        app.execute(IntentDto::AddTask {
            title: "Deliver me".into(),
        })
        .unwrap();
        assert_eq!(
            app.execute(IntentDto::SyncNow).unwrap(),
            OutcomeDto::Synced {
                acked: 1,
                still_pending: 0
            }
        );
        assert_eq!(tasks_of(&app).3, 0);
    }

    #[test]
    fn second_section_notes_round_trips_with_no_new_method() {
        // The genericity proof: a whole new section + intents landed by
        // adding core variants and DTO table rows only — this class
        // gained no methods (the pin test in lib.rs still passes).
        let app = NativeApp::new();
        assert_eq!(
            app.execute(IntentDto::AddNote {
                title: "Shopping".into(),
                body: "milk eggs bread".into(),
            })
            .unwrap(),
            OutcomeDto::Committed
        );
        match app.snapshot(SectionDto::Notes).unwrap() {
            SnapshotViewDto::Notes {
                items,
                total_words,
                pending_delivery,
                ..
            } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].word_count, 3);
                assert_eq!(total_words, 3);
                assert_eq!(pending_delivery, 1);
            }
            other => panic!("expected notes view, got {other:?}"),
        }
        assert!(tasks_of(&app).1.is_empty(), "sections stay independent");
    }

    #[test]
    fn instances_are_independent_adapter_holds_no_state_of_its_own() {
        // Boundary property: all state lives in each instance's core
        // application. A second instance must not observe the first's
        // mutations — there is no adapter-global/module state to leak.
        let first = NativeApp::new();
        let second = NativeApp::new();
        first
            .execute(IntentDto::AddTask {
                title: "Only in first".into(),
            })
            .unwrap();
        assert_eq!(tasks_of(&first).1.len(), 1);
        assert!(tasks_of(&second).1.is_empty());
    }

    #[test]
    fn unknown_task_rejection_is_the_cores_decision_converted() {
        // Boundary property: validation/lookup decisions are the core's;
        // the adapter only converts the typed outcome. If the rule ever
        // moves, this test's expectation moves with core, not with ext.
        let app = NativeApp::new();
        assert_eq!(
            app.execute(IntentDto::ToggleTask { id: 99 }).unwrap(),
            OutcomeDto::Rejected {
                reason: "task_not_found".into()
            }
        );
        assert_eq!(
            app.execute(IntentDto::RemoveNote { id: 99 }).unwrap(),
            OutcomeDto::Rejected {
                reason: "note_not_found".into()
            }
        );
    }
}
