//! Query definitions over the store adapter (app‑model `Query`).
//!
//! Each section is one query definition whose source reads decoded
//! domain rows from the store. `Ok(None)` is authoritatively empty
//! (app‑model's convention), so empty sections publish a known‑empty
//! state instead of pretending to load forever.

use std::sync::Arc;

use app_model::query::Query;

use crate::ports::{Note, Task};
use crate::store::DomainRows;

/// Change‑bus keys: one per section. The spine publishes these after
/// each commit; only dependent queries refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SectionKey {
    Tasks,
    Notes,
}

/// The query source: reads domain rows through the store.
pub struct DomainSource<S> {
    store: Arc<S>,
}

impl<S: DomainRows> DomainSource<S> {
    pub fn new(store: Arc<S>) -> Self {
        Self { store }
    }

    fn decode<T>(rows: Vec<(String, String)>) -> Vec<T>
    where
        T: serde::de::DeserializeOwned,
    {
        rows.into_iter()
            .filter_map(|(_, v)| serde_json::from_str(&v).ok())
            .collect()
    }

    pub fn tasks(&self) -> Vec<Task> {
        let mut tasks: Vec<Task> = Self::decode(self.store.rows("task:"));
        tasks.sort_by_key(|t| t.id);
        tasks
    }

    pub fn notes(&self) -> Vec<Note> {
        let mut notes: Vec<Note> = Self::decode(self.store.rows("note:"));
        notes.sort_by_key(|n| n.id);
        notes
    }
}

/// The tasks section query.
pub struct TasksQuery;

impl<S: DomainRows + Send + Sync + 'static> Query<DomainSource<S>, SectionKey> for TasksQuery {
    type Output = Vec<Task>;

    fn identity(&self) -> Option<&'static str> {
        Some("tasks")
    }

    fn dependencies(&self) -> Vec<SectionKey> {
        vec![SectionKey::Tasks]
    }

    fn execute(&self, source: &DomainSource<S>) -> Result<Option<Vec<Task>>, String> {
        let tasks = source.tasks();
        Ok((!tasks.is_empty()).then_some(tasks))
    }
}

/// The notes section query.
pub struct NotesQuery;

impl<S: DomainRows + Send + Sync + 'static> Query<DomainSource<S>, SectionKey> for NotesQuery {
    type Output = Vec<Note>;

    fn identity(&self) -> Option<&'static str> {
        Some("notes")
    }

    fn dependencies(&self) -> Vec<SectionKey> {
        vec![SectionKey::Notes]
    }

    fn execute(&self, source: &DomainSource<S>) -> Result<Option<Vec<Note>>, String> {
        let notes = source.notes();
        Ok((!notes.is_empty()).then_some(notes))
    }
}
