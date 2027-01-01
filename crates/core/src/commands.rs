//! Domain commands for app‑model's sealed write path.
//!
//! Each intent is one `Command`: validation (no tx access), keys
//! (which section republishes), and `mutate` (the atomic local commit
//! and delivery enqueue, inside the spine's transaction). Operation ids
//! carry a facade‑issued nonce so identical requests are distinct
//! operations; receipts/dedup are the spine's, not reimplemented here.

use app_model::command::{Command, CommandFailure, CommandId, Mutation, MutationError, Rejection};
use app_model::composition::ComposedTx;

use std::marker::PhantomData;

use crate::ports::{Note, Task};
use crate::queries::SectionKey;

fn next_id<Tx: ComposedTx>(tx: &Tx) -> u64 {
    tx.domain_get("meta:next_id")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
}

fn store_next_id<Tx: ComposedTx>(tx: &mut Tx, id: u64) -> Result<(), MutationError> {
    tx.domain_put("meta:next_id", &id.to_string()).map_err(|_| {
        MutationError::Failed(CommandFailure::local_commit(
            CommandId("meta"),
            "domain_put_failed",
        ))
    })
}

fn failed(command: CommandId, code: &'static str) -> MutationError {
    MutationError::Failed(CommandFailure::local_commit(command, code))
}

fn put_json<Tx: ComposedTx, T: serde::Serialize>(
    tx: &mut Tx,
    command: CommandId,
    key: String,
    value: &T,
) -> Result<String, MutationError> {
    let json = serde_json::to_string(value).map_err(|_| failed(command, "encode_failed"))?;
    tx.domain_put(&key, &json)
        .map_err(|_| failed(command, "domain_put_failed"))?;
    Ok(json)
}

/// Add a task. Blank titles are rejected by `validate` before any tx.
pub struct AddTaskCmd<Tx> {
    pub title: String,
    pub nonce: u64,
    pub _tx: PhantomData<Tx>,
}

impl<Tx: ComposedTx> Command for AddTaskCmd<Tx> {
    type Input = ();
    type Tx = Tx;
    type Key = SectionKey;

    fn id(&self) -> CommandId {
        CommandId("add_task")
    }

    fn operation_id(&self, _input: &()) -> String {
        format!("add_task:{}", self.nonce)
    }

    fn validate(&self, _input: &()) -> Result<(), Rejection> {
        if self.title.trim().is_empty() {
            return Err(Rejection::actionable(self.id(), "blank_title"));
        }
        Ok(())
    }

    fn keys(&self, _input: &()) -> Vec<SectionKey> {
        vec![SectionKey::Tasks]
    }

    fn mutate(&self, _input: &(), m: &mut Mutation<'_, Tx>) -> Result<(), MutationError> {
        let id = next_id(m.tx());
        let task = Task {
            id,
            title: self.title.trim().to_owned(),
            done: false,
        };
        let payload = put_json(m.tx(), self.id(), format!("task:{id}"), &task)?;
        store_next_id(m.tx(), id + 1)?;
        m.enqueue_delivery(payload).map_err(MutationError::Failed)?;
        Ok(())
    }
}

/// Flip a task's done state.
pub struct ToggleTaskCmd<Tx> {
    pub id: u64,
    pub nonce: u64,
    pub _tx: PhantomData<Tx>,
}

impl<Tx: ComposedTx> Command for ToggleTaskCmd<Tx> {
    type Input = ();
    type Tx = Tx;
    type Key = SectionKey;

    fn id(&self) -> CommandId {
        CommandId("toggle_task")
    }

    fn operation_id(&self, _input: &()) -> String {
        format!("toggle_task:{}", self.nonce)
    }

    fn validate(&self, _input: &()) -> Result<(), Rejection> {
        Ok(())
    }

    fn keys(&self, _input: &()) -> Vec<SectionKey> {
        vec![SectionKey::Tasks]
    }

    fn mutate(&self, _input: &(), m: &mut Mutation<'_, Tx>) -> Result<(), MutationError> {
        let row = m
            .tx()
            .domain_get(&format!("task:{}", self.id))
            .ok_or_else(|| MutationError::rejection(self.id(), "task_not_found"))?;
        let mut task: Task =
            serde_json::from_str(&row).map_err(|_| failed(self.id(), "corrupt_task"))?;
        task.done = !task.done;
        let payload = put_json(m.tx(), self.id(), format!("task:{}", self.id), &task)?;
        m.enqueue_delivery(payload).map_err(MutationError::Failed)?;
        Ok(())
    }
}

/// Remove a task (tombstone row; queries skip empty values).
pub struct RemoveTaskCmd<Tx> {
    pub id: u64,
    pub nonce: u64,
    pub _tx: PhantomData<Tx>,
}

impl<Tx: ComposedTx> Command for RemoveTaskCmd<Tx> {
    type Input = ();
    type Tx = Tx;
    type Key = SectionKey;

    fn id(&self) -> CommandId {
        CommandId("remove_task")
    }

    fn operation_id(&self, _input: &()) -> String {
        format!("remove_task:{}", self.nonce)
    }

    fn validate(&self, _input: &()) -> Result<(), Rejection> {
        Ok(())
    }

    fn keys(&self, _input: &()) -> Vec<SectionKey> {
        vec![SectionKey::Tasks]
    }

    fn mutate(&self, _input: &(), m: &mut Mutation<'_, Tx>) -> Result<(), MutationError> {
        if m.tx().domain_get(&format!("task:{}", self.id)).is_none() {
            return Err(MutationError::rejection(self.id(), "task_not_found"));
        }
        m.tx()
            .domain_put(&format!("task:{}", self.id), "")
            .map_err(|_| failed(self.id(), "domain_put_failed"))?;
        m.enqueue_delivery(format!("{{\"remove_task\":{}}}", self.id))
            .map_err(MutationError::Failed)?;
        Ok(())
    }
}

/// Add a note. Blank titles are rejected by `validate` before any tx.
pub struct AddNoteCmd<Tx> {
    pub title: String,
    pub body: String,
    pub nonce: u64,
    pub _tx: PhantomData<Tx>,
}

impl<Tx: ComposedTx> Command for AddNoteCmd<Tx> {
    type Input = ();
    type Tx = Tx;
    type Key = SectionKey;

    fn id(&self) -> CommandId {
        CommandId("add_note")
    }

    fn operation_id(&self, _input: &()) -> String {
        format!("add_note:{}", self.nonce)
    }

    fn validate(&self, _input: &()) -> Result<(), Rejection> {
        if self.title.trim().is_empty() {
            return Err(Rejection::actionable(self.id(), "blank_title"));
        }
        Ok(())
    }

    fn keys(&self, _input: &()) -> Vec<SectionKey> {
        vec![SectionKey::Notes]
    }

    fn mutate(&self, _input: &(), m: &mut Mutation<'_, Tx>) -> Result<(), MutationError> {
        let id = next_id(m.tx());
        let note = Note {
            id,
            title: self.title.trim().to_owned(),
            body: self.body.clone(),
        };
        let payload = put_json(m.tx(), self.id(), format!("note:{id}"), &note)?;
        store_next_id(m.tx(), id + 1)?;
        m.enqueue_delivery(payload).map_err(MutationError::Failed)?;
        Ok(())
    }
}

/// Remove a note (tombstone row; queries skip empty values).
pub struct RemoveNoteCmd<Tx> {
    pub id: u64,
    pub nonce: u64,
    pub _tx: PhantomData<Tx>,
}

impl<Tx: ComposedTx> Command for RemoveNoteCmd<Tx> {
    type Input = ();
    type Tx = Tx;
    type Key = SectionKey;

    fn id(&self) -> CommandId {
        CommandId("remove_note")
    }

    fn operation_id(&self, _input: &()) -> String {
        format!("remove_note:{}", self.nonce)
    }

    fn validate(&self, _input: &()) -> Result<(), Rejection> {
        Ok(())
    }

    fn keys(&self, _input: &()) -> Vec<SectionKey> {
        vec![SectionKey::Notes]
    }

    fn mutate(&self, _input: &(), m: &mut Mutation<'_, Tx>) -> Result<(), MutationError> {
        if m.tx().domain_get(&format!("note:{}", self.id)).is_none() {
            return Err(MutationError::rejection(self.id(), "note_not_found"));
        }
        m.tx()
            .domain_put(&format!("note:{}", self.id), "")
            .map_err(|_| failed(self.id(), "domain_put_failed"))?;
        m.enqueue_delivery(format!("{{\"remove_note\":{}}}", self.id))
            .map_err(MutationError::Failed)?;
        Ok(())
    }
}
