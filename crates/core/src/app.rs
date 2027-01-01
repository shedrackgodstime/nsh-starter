//! The facade: the constant surface hosts drive, backed by app‑model.
//!
//! Sections are read through [`Application::snapshot`] and observed
//! through [`Application::on`]; mutations go through the one typed
//! [`Intent`] enum via [`Application::execute`]. Behind this surface,
//! `app-model`'s composition spine owns the lifecycles this crate used
//! to hand‑roll: bootstrap/scope, the sealed command path (validate →
//! atomic guard+commit+canonical delivery record → gated publication),
//! and guarded delivery (claim → attempt → ack/retry). This module is
//! wiring only: commands (`commands`), queries (`queries`), the store
//! adapter (`store`), and the pure presentation mapping (`ui`).
//!
//! Nothing here decides domain rules — validation and mutation live in
//! the `Command` impls; snapshot shaping lives in `ui`; sequencing
//! lives in the spine.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use app_model::command::{Command, CommandOutcome};
use app_model::composition::{Composition, CompositionStore, ScopeHandle};
use app_model::delivery::{AttemptOutcome, DeliveryPolicy, DeliveryStore, TransportOutcome};
use app_model::query::{ChangeBus, LocalSubscription, ObservableQuery, QueryManager};

use crate::commands::{AddNoteCmd, AddTaskCmd, RemoveNoteCmd, RemoveTaskCmd, ToggleTaskCmd};
use crate::ports::{Note, Scheduler, Task, Transport};
use crate::queries::{DomainSource, NotesQuery, SectionKey, TasksQuery};
use crate::store::{DomainRows, MemStore};
use crate::ui::{SectionView, notes_section, tasks_section};

/// A readable section of application state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionId {
    Tasks,
    Notes,
}

/// Everything a host may ask the application to do. Typed end‑to‑end:
/// no stringly‑typed action names cross this surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    AddTask {
        title: String,
    },
    ToggleTask {
        id: u64,
    },
    RemoveTask {
        id: u64,
    },
    AddNote {
        title: String,
        body: String,
    },
    RemoveNote {
        id: u64,
    },
    /// Attempt delivery of everything pending (host scheduler callback).
    SyncNow,
}

/// The typed result of an intent. A committed mutation stays committed
/// whatever delivery does afterwards; sync reports its own outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Committed,
    Rejected { reason: &'static str },
    Synced { acked: usize, still_pending: usize },
}

#[allow(dead_code)] // payloads are RAII handles: held for drop, never read
enum SubscriptionSlot {
    Tasks(LocalSubscription<Vec<Task>>),
    Notes(LocalSubscription<Vec<Note>>),
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// The application: app‑model's spine over the store adapter, plus the
/// host's transport/scheduler ports. One owner epoch per instance —
/// constructing a second over the same store fences this one (spine
/// semantics, inherited, not reimplemented).
pub struct Application<S = MemStore>
where
    S: CompositionStore + DeliveryStore + DomainRows + Send + Sync + 'static,
{
    composition: Arc<Composition<S, DomainSource<S>, SectionKey>>,
    store: Arc<S>,
    transport: Arc<dyn Transport>,
    scheduler: Arc<dyn Scheduler>,
    tasks: ObservableQuery<Vec<Task>>,
    notes: ObservableQuery<Vec<Note>>,
    handle: ScopeHandle,
    subscriptions: Mutex<HashMap<u64, SubscriptionSlot>>,
    next_subscription: Mutex<u64>,
    nonce: AtomicU64,
}

impl<S> Application<S>
where
    S: CompositionStore + DeliveryStore + DomainRows + Send + Sync + 'static,
{
    /// Compose over a supplied store adapter (restart/recovery, and
    /// the seam a durable platform store plugs into).
    pub fn with_store(
        store: Arc<S>,
        transport: Arc<dyn Transport>,
        scheduler: Arc<dyn Scheduler>,
    ) -> Self {
        let bus = ChangeBus::<SectionKey>::new();
        let source = Arc::new(DomainSource::new(Arc::clone(&store)));
        let queries = Arc::new(QueryManager::new(source, bus.clone()));
        let tasks = queries.observe(TasksQuery);
        let notes = queries.observe(NotesQuery);
        let composition = Arc::new(Composition::new(
            Arc::clone(&store),
            queries,
            bus,
            DeliveryPolicy { max_attempts: 5 },
        ));
        let handle = composition.begin_scope("local").expect("begin local scope");
        // Bootstrap (contract §6.1): load the local baseline into the
        // scoped queries and publish it once, then finish without a
        // remote snapshot (this host is local-only; readiness outcome
        // is Degraded/Blocked and never gates work).
        let arm = composition
            .begin_bootstrap(&handle, &["tasks", "notes"], &|outcomes| {
                if outcomes.iter().any(|(_, has)| *has) {
                    app_model::readiness::DataAvailability::KnownPresent
                } else {
                    app_model::readiness::DataAvailability::KnownEmpty
                }
            })
            .expect("begin bootstrap");
        let _ = composition.finish_bootstrap_without_remote(arm);
        Self {
            composition,
            store,
            transport,
            scheduler,
            tasks,
            notes,
            handle,
            subscriptions: Mutex::new(HashMap::new()),
            next_subscription: Mutex::new(1),
            nonce: AtomicU64::new(1),
        }
    }

    fn pending(&self) -> usize {
        self.store.pending_count(&self.handle.record_scope())
    }

    /// The current page‑ready snapshot of a section.
    pub fn snapshot(&self, section: SectionId) -> SectionView {
        match section {
            SectionId::Tasks => {
                SectionView::Tasks(tasks_section(&self.tasks.snapshot(), self.pending()))
            }
            SectionId::Notes => {
                SectionView::Notes(notes_section(&self.notes.snapshot(), self.pending()))
            }
        }
    }

    /// Observe a section: the listener receives each new snapshot
    /// wholesale (subscribe‑time replay is dropped — seed with
    /// `snapshot` first, as hosts do). Returns a subscription id for
    /// [`Self::off`]. Listeners run on the publishing thread (the NSH
    /// engine thread in a hosted app) and must not republish the same
    /// section synchronously — app‑model's documented contract.
    pub fn on(&self, section: SectionId, listener: impl Fn(&SectionView) + 'static) -> u64 {
        let mut next = self.next_subscription.lock().expect("poisoned");
        let id = *next;
        *next += 1;
        drop(next);
        let slot = match section {
            SectionId::Tasks => {
                let replay = Arc::new(AtomicBool::new(true));
                let store = Arc::clone(&self.store);
                let scope = self.handle.record_scope();
                let sub = self.tasks.subscribe_local(move |state| {
                    if replay.swap(false, Ordering::SeqCst) {
                        return; // subscribe-time replay; seed via snapshot()
                    }
                    let pending = store.pending_count(&scope);
                    listener(&SectionView::Tasks(tasks_section(state, pending)));
                });
                SubscriptionSlot::Tasks(sub)
            }
            SectionId::Notes => {
                let replay = Arc::new(AtomicBool::new(true));
                let store = Arc::clone(&self.store);
                let scope = self.handle.record_scope();
                let sub = self.notes.subscribe_local(move |state| {
                    if replay.swap(false, Ordering::SeqCst) {
                        return;
                    }
                    let pending = store.pending_count(&scope);
                    listener(&SectionView::Notes(notes_section(state, pending)));
                });
                SubscriptionSlot::Notes(sub)
            }
        };
        self.subscriptions
            .lock()
            .expect("poisoned")
            .insert(id, slot);
        id
    }

    /// Stop observing. Unknown ids are ignored.
    pub fn off(&self, subscription: u64) {
        self.subscriptions
            .lock()
            .expect("poisoned")
            .remove(&subscription);
    }

    /// Execute one typed intent.
    pub fn execute(&self, intent: Intent) -> Outcome {
        match intent {
            Intent::AddTask { title } => {
                let fingerprint = format!("add_task|{title}");
                self.run(
                    &AddTaskCmd {
                        title,
                        nonce: self.next_nonce(),
                        _tx: std::marker::PhantomData,
                    },
                    &fingerprint,
                    vec![SectionKey::Tasks],
                )
            }
            Intent::ToggleTask { id } => {
                let fingerprint = format!("toggle_task|{id}");
                self.run(
                    &ToggleTaskCmd {
                        id,
                        nonce: self.next_nonce(),
                        _tx: std::marker::PhantomData,
                    },
                    &fingerprint,
                    vec![SectionKey::Tasks],
                )
            }
            Intent::RemoveTask { id } => {
                let fingerprint = format!("remove_task|{id}");
                self.run(
                    &RemoveTaskCmd {
                        id,
                        nonce: self.next_nonce(),
                        _tx: std::marker::PhantomData,
                    },
                    &fingerprint,
                    vec![SectionKey::Tasks],
                )
            }
            Intent::AddNote { title, body } => {
                let fingerprint = format!("add_note|{title}|{body}");
                self.run(
                    &AddNoteCmd {
                        title,
                        body,
                        nonce: self.next_nonce(),
                        _tx: std::marker::PhantomData,
                    },
                    &fingerprint,
                    vec![SectionKey::Notes],
                )
            }
            Intent::RemoveNote { id } => {
                let fingerprint = format!("remove_note|{id}");
                self.run(
                    &RemoveNoteCmd {
                        id,
                        nonce: self.next_nonce(),
                        _tx: std::marker::PhantomData,
                    },
                    &fingerprint,
                    vec![SectionKey::Notes],
                )
            }
            Intent::SyncNow => self.sync_now(),
        }
    }

    fn next_nonce(&self) -> u64 {
        self.nonce.fetch_add(1, Ordering::SeqCst)
    }

    fn run<C>(&self, cmd: &C, fingerprint: &str, keys: Vec<SectionKey>) -> Outcome
    where
        C: Command<Tx = <S as CompositionStore>::Tx, Key = SectionKey, Input = ()>,
    {
        let outcome =
            self.composition
                .execute(cmd, &(), fingerprint, &self.handle, now_ms(), keys, None);
        match outcome {
            CommandOutcome::Committed { .. } => {
                self.scheduler.wake();
                Outcome::Committed
            }
            CommandOutcome::Rejected(rejection) => Outcome::Rejected {
                reason: rejection.code,
            },
            CommandOutcome::Failed(failure) => Outcome::Rejected {
                reason: failure.code,
            },
        }
    }

    /// Drain pending delivery through the guarded claim/attempt path.
    /// Transport failures are classified retryable by the spine's
    /// delivery lifecycle; committed work is never rolled back here.
    fn sync_now(&self) -> Outcome {
        let mut acked = 0;
        loop {
            let now = now_ms();
            let claim =
                match self
                    .composition
                    .claim_next_guarded(&self.handle, "facade", now, now + 60_000)
                {
                    Ok(Some(claim)) => claim,
                    _ => break,
                };
            let transport = Arc::clone(&self.transport);
            let attempt_now = now_ms();
            let outcome = self
                .composition
                .attempt_guarded(&claim, attempt_now, |intent| {
                    match transport.send(&intent.payload) {
                        Ok(()) => TransportOutcome::Applied,
                        Err(_) => TransportOutcome::Retryable {
                            code: "transport_failed",
                            next_attempt_at_ms: attempt_now + 1000,
                        },
                    }
                });
            match outcome {
                Ok(AttemptOutcome::Completed) => acked += 1,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        Outcome::Synced {
            acked,
            still_pending: self.pending(),
        }
    }
}

impl Application<MemStore> {
    /// Compose a fresh application over an empty in‑memory store.
    pub fn new(transport: Arc<dyn Transport>, scheduler: Arc<dyn Scheduler>) -> Self {
        Self::with_store(Arc::new(MemStore::new()), transport, scheduler)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::NullScheduler;
    use crate::ui::Phase;
    use std::sync::atomic::AtomicUsize;

    struct FakeTransport {
        fail: Mutex<bool>,
        sent: Mutex<Vec<String>>,
    }

    impl FakeTransport {
        fn new() -> Self {
            Self {
                fail: Mutex::new(false),
                sent: Mutex::new(Vec::new()),
            }
        }
        fn set_fail(&self, fail: bool) {
            *self.fail.lock().unwrap() = fail;
        }
    }

    impl Transport for FakeTransport {
        fn send(&self, payload: &str) -> Result<(), String> {
            if *self.fail.lock().unwrap() {
                return Err("offline".into());
            }
            self.sent.lock().unwrap().push(payload.to_owned());
            Ok(())
        }
    }

    struct CountingScheduler {
        wakes: AtomicUsize,
    }

    impl Scheduler for CountingScheduler {
        fn wake(&self) {
            self.wakes.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn rig() -> (Application, Arc<FakeTransport>, Arc<CountingScheduler>) {
        let transport = Arc::new(FakeTransport::new());
        let scheduler = Arc::new(CountingScheduler {
            wakes: AtomicUsize::new(0),
        });
        let app = Application::new(transport.clone(), scheduler.clone());
        (app, transport, scheduler)
    }

    fn tasks_of(app: &Application) -> crate::ui::SectionSnapshot {
        match app.snapshot(SectionId::Tasks) {
            SectionView::Tasks(s) => s,
            other => panic!("expected tasks view, got {other:?}"),
        }
    }

    fn notes_of(app: &Application) -> crate::ui::NotesSectionSnapshot {
        match app.snapshot(SectionId::Notes) {
            SectionView::Notes(s) => s,
            other => panic!("expected notes view, got {other:?}"),
        }
    }

    #[test]
    fn add_task_commits_locally_and_enqueues_delivery() {
        let (app, _t, sched) = rig();
        assert_eq!(tasks_of(&app).snapshot.phase, Phase::Empty);
        assert_eq!(
            app.execute(Intent::AddTask {
                title: "Write the facade".into()
            }),
            Outcome::Committed
        );
        let snap = tasks_of(&app);
        assert_eq!(snap.snapshot.phase, Phase::Ready);
        assert_eq!(snap.snapshot.items.len(), 1);
        assert_eq!(snap.snapshot.items[0].title, "Write the facade");
        assert_eq!(snap.snapshot.pending_delivery, 1);
        assert!(!snap.all_done);
        assert_eq!(
            sched.wakes.load(Ordering::SeqCst),
            1,
            "commit wakes scheduler once"
        );
    }

    #[test]
    fn blank_title_is_rejected_without_state_or_delivery() {
        let (app, _t, sched) = rig();
        assert_eq!(
            app.execute(Intent::AddTask { title: "  ".into() }),
            Outcome::Rejected {
                reason: "blank_title"
            }
        );
        let snap = tasks_of(&app);
        assert!(snap.snapshot.items.is_empty());
        assert_eq!(snap.snapshot.pending_delivery, 0);
        assert_eq!(sched.wakes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn delivery_failure_never_rolls_back_a_commit() {
        let (app, transport, _s) = rig();
        app.execute(Intent::AddTask {
            title: "Offline first".into(),
        });
        transport.set_fail(true);
        assert_eq!(
            app.execute(Intent::SyncNow),
            Outcome::Synced {
                acked: 0,
                still_pending: 1
            }
        );
        let snap = tasks_of(&app);
        assert_eq!(
            snap.snapshot.items.len(),
            1,
            "task survives failed delivery"
        );
        assert_eq!(snap.snapshot.pending_delivery, 1);
        transport.set_fail(false);
        // Spine semantics (fail‑closed): the started attempt's record is
        // retained Uncertain and is not silently reclaimed — retrying a
        // possibly‑applied send is an inspection/reconciliation decision
        // (idempotent reclaim is a standalone‑coordinator declaration),
        // never an automatic resend. The committed task is unaffected.
        assert_eq!(
            app.execute(Intent::SyncNow),
            Outcome::Synced {
                acked: 0,
                still_pending: 1
            }
        );
        assert_eq!(tasks_of(&app).snapshot.pending_delivery, 1);
        assert_eq!(tasks_of(&app).snapshot.items.len(), 1);
    }

    #[test]
    fn toggle_derives_all_done_in_the_snapshot() {
        let (app, _t, _s) = rig();
        app.execute(Intent::AddTask {
            title: "One".into(),
        });
        assert!(!tasks_of(&app).all_done);
        let id = tasks_of(&app).snapshot.items[0].id;
        assert_eq!(app.execute(Intent::ToggleTask { id }), Outcome::Committed);
        assert!(tasks_of(&app).all_done);
        assert_eq!(
            app.execute(Intent::ToggleTask { id: 99 }),
            Outcome::Rejected {
                reason: "task_not_found"
            }
        );
    }

    #[test]
    fn subscribers_receive_wholesale_snapshots_until_unsubscribed() {
        let (app, _t, _s) = rig();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let sub = app.on(SectionId::Tasks, move |snap| {
            if let SectionView::Tasks(s) = snap {
                sink.lock().unwrap().push(s.snapshot.items.len());
            }
        });
        app.execute(Intent::AddTask { title: "A".into() });
        app.execute(Intent::AddTask { title: "B".into() });
        app.off(sub);
        app.execute(Intent::AddTask { title: "C".into() });
        assert_eq!(*seen.lock().unwrap(), vec![1, 2]);
    }

    #[test]
    fn hosts_can_be_the_null_scheduler() {
        let app = Application::new(Arc::new(FakeTransport::new()), Arc::new(NullScheduler));
        assert_eq!(
            app.execute(Intent::AddTask {
                title: "Quiet".into()
            }),
            Outcome::Committed
        );
    }

    #[test]
    fn second_section_notes_derives_words_without_touching_tasks() {
        let (app, _t, _s) = rig();
        assert_eq!(
            app.execute(Intent::AddNote {
                title: "Shopping".into(),
                body: "milk eggs bread".into(),
            }),
            Outcome::Committed
        );
        let notes = notes_of(&app);
        assert_eq!(notes.snapshot.phase, Phase::Ready);
        assert_eq!(notes.snapshot.items.len(), 1);
        assert_eq!(notes.snapshot.items[0].word_count, 3);
        assert_eq!(notes.total_words, 3);
        assert_eq!(notes.snapshot.pending_delivery, 1);
        assert!(
            tasks_of(&app).snapshot.items.is_empty(),
            "sections stay independent"
        );
        assert_eq!(
            app.execute(Intent::RemoveNote { id: 99 }),
            Outcome::Rejected {
                reason: "note_not_found"
            }
        );
        let id = notes.snapshot.items[0].id;
        assert_eq!(app.execute(Intent::RemoveNote { id }), Outcome::Committed);
        assert_eq!(notes_of(&app).total_words, 0);
    }

    #[test]
    fn notes_listeners_only_receive_notes_views() {
        let (app, _t, _s) = rig();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let _sub = app.on(SectionId::Notes, move |view| {
            if let SectionView::Notes(s) = view {
                sink.lock().unwrap().push(s.total_words);
            }
        });
        app.execute(Intent::AddTask {
            title: "Not a note".into(),
        });
        app.execute(Intent::AddNote {
            title: "N".into(),
            body: "one two".into(),
        });
        assert_eq!(*seen.lock().unwrap(), vec![2]);
    }

    #[test]
    fn restart_over_same_store_recovers_tasks_and_pending() {
        // app-model spine semantics, inherited: a fresh Application over
        // the same store adopts the durable scope; committed tasks and
        // their pending delivery survive, and the new instance fences
        // the old one's epoch.
        let store = Arc::new(MemStore::new());
        let transport = Arc::new(FakeTransport::new());
        let scheduler = Arc::new(CountingScheduler {
            wakes: AtomicUsize::new(0),
        });
        {
            let app1 = Application::with_store(
                Arc::clone(&store),
                Arc::clone(&transport) as Arc<dyn Transport>,
                Arc::clone(&scheduler) as Arc<dyn Scheduler>,
            );
            assert_eq!(
                app1.execute(Intent::AddTask {
                    title: "Durable".into()
                }),
                Outcome::Committed
            );
        }
        let app2 = Application::with_store(store, transport, scheduler);
        let snap = tasks_of(&app2);
        assert_eq!(snap.snapshot.items.len(), 1);
        assert_eq!(snap.snapshot.items[0].title, "Durable");
        assert_eq!(snap.snapshot.pending_delivery, 1);
        assert_eq!(
            app2.execute(Intent::SyncNow),
            Outcome::Synced {
                acked: 1,
                still_pending: 0
            }
        );
    }
}
