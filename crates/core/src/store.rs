//! In‑memory store adapter for app‑model's composition spine.
//!
//! One atomic domain backs everything the spine touches — scope head,
//! domain rows (`task:<id>`, `note:<id>`, `meta:next_id`), receipts,
//! and delivery records — implementing both `CompositionStore` and
//! `DeliveryStore` over a single staged‑clone transaction (the shape
//! app‑model's own sample adapters use): all staged writes commit
//! together or none do. This adapter proves lifecycle logic only
//! (app‑model contract §10 labelling); a durable SQLite adapter with
//! the same traits, in a platform host, is the production form.

use std::collections::BTreeMap;
use std::sync::Mutex;

use app_model::composition::{ComposedTx, CompositionStore, Receipt, ScopeHead};
use app_model::delivery::{DeliveryStore, DeliveryTx, GuardOutcome, RecordScope, StoredRecord};

/// The whole staged domain. Cloned per transaction (proof scale).
#[derive(Clone)]
struct Domain {
    head: ScopeHead,
    kv: BTreeMap<String, String>,
    receipts: BTreeMap<String, Receipt>,
    delivery: Vec<StoredRecord>,
}

impl Default for Domain {
    fn default() -> Self {
        Self {
            head: ScopeHead {
                namespace: None,
                generation: 0,
                owner_epoch: 0,
            },
            kv: BTreeMap::new(),
            receipts: BTreeMap::new(),
            delivery: Vec::new(),
        }
    }
}

/// The transaction view: staged writes commit all‑or‑nothing.
pub struct MemTx {
    staged: Domain,
}

fn section_prefix(section: &str) -> String {
    match section {
        "tasks" => "task".to_owned(),
        "notes" => "note".to_owned(),
        other => other.to_owned(),
    }
}

impl MemTx {
    fn guard_matches(&self, namespace: &str, generation: u64, epoch: u64) -> bool {
        self.staged.head.namespace.as_deref() == Some(namespace)
            && self.staged.head.generation == generation
            && (epoch == 0 || self.staged.head.owner_epoch == epoch)
    }

    fn insert_record(&mut self, record: StoredRecord) -> Result<(), ()> {
        if self.staged.delivery.iter().any(|r| {
            r.intent.operation_id == record.intent.operation_id
                && r.intent.scope == record.intent.scope
        }) {
            return Err(());
        }
        self.staged.delivery.push(record);
        Ok(())
    }

    fn replace_record(&mut self, record: StoredRecord) -> Result<(), ()> {
        let slot = self
            .staged
            .delivery
            .iter_mut()
            .find(|r| {
                r.intent.operation_id == record.intent.operation_id
                    && r.intent.scope == record.intent.scope
            })
            .ok_or(())?;
        *slot = record;
        Ok(())
    }

    fn remove_record(&mut self, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
        self.staged
            .delivery
            .retain(|r| !(r.intent.operation_id == operation_id && &r.intent.scope == scope));
        Ok(())
    }

    fn scope_matches(&self, scope: &RecordScope, epoch: Option<u64>) -> bool {
        match scope {
            RecordScope::Namespace {
                namespace,
                generation,
            } => self.guard_matches(namespace, *generation, epoch.unwrap_or(0)),
            RecordScope::Background { .. } => true,
        }
    }
}

impl ComposedTx for MemTx {
    fn scope_head(&self) -> ScopeHead {
        self.staged.head.clone()
    }

    fn claim_owner_epoch(&mut self) -> Result<u64, ()> {
        self.staged.head.owner_epoch += 1;
        Ok(self.staged.head.owner_epoch)
    }

    fn guard_scope(&mut self, expected: Option<&(String, u64, u64)>) -> Result<bool, ()> {
        Ok(match expected {
            None => true,
            Some((namespace, generation, epoch)) => {
                self.guard_matches(namespace, *generation, *epoch)
            }
        })
    }

    fn advance_scope(&mut self, namespace: Option<String>, owner_epoch: u64) -> Result<u64, ()> {
        self.staged.head.namespace = namespace;
        self.staged.head.generation += 1;
        if owner_epoch != 0 {
            self.staged.head.owner_epoch = owner_epoch;
        }
        Ok(self.staged.head.generation)
    }

    fn receipt(&self, operation_id: &str) -> Option<Receipt> {
        self.staged.receipts.get(operation_id).cloned()
    }

    fn put_receipt(&mut self, receipt: Receipt) -> Result<(), ()> {
        self.staged
            .receipts
            .insert(receipt.operation_id.clone(), receipt);
        Ok(())
    }

    fn insert_delivery(&mut self, record: StoredRecord) -> Result<(), ()> {
        self.insert_record(record)
    }

    fn delivery_records(&self) -> Vec<StoredRecord> {
        self.staged.delivery.clone()
    }

    fn delivery_replace(&mut self, record: StoredRecord) -> Result<(), ()> {
        self.replace_record(record)
    }

    fn delivery_remove(&mut self, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
        self.remove_record(operation_id, scope)
    }

    fn domain_get(&self, key: &str) -> Option<String> {
        self.staged.kv.get(key).cloned().filter(|v| !v.is_empty())
    }

    fn domain_put(&mut self, key: &str, value: &str) -> Result<(), ()> {
        self.staged.kv.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn apply_section(&mut self, section: &str, rows: &[(String, String)]) -> Result<(), ()> {
        let prefix = section_prefix(section);
        for (key, value) in rows {
            self.staged
                .kv
                .insert(format!("{prefix}:{key}"), value.clone());
        }
        Ok(())
    }
}

impl DeliveryTx for MemTx {
    fn records(&self) -> Vec<StoredRecord> {
        self.staged.delivery.clone()
    }

    fn insert(&mut self, record: StoredRecord) -> Result<(), ()> {
        self.insert_record(record)
    }

    fn replace(&mut self, record: StoredRecord) -> Result<(), ()> {
        self.replace_record(record)
    }

    fn remove(&mut self, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
        self.remove_record(operation_id, scope)
    }

    fn guard_scope(&mut self, scope: &RecordScope) -> Result<bool, ()> {
        Ok(self.scope_matches(scope, None))
    }

    fn guard_scope_typed(
        &mut self,
        scope: &RecordScope,
        owner_epoch: Option<u64>,
    ) -> Result<GuardOutcome, ()> {
        // Required override: the default fails closed when an epoch is
        // presented; the spine claims with one, so the epoch-aware
        // conditional write must be real here.
        Ok(if self.scope_matches(scope, owner_epoch) {
            GuardOutcome::Current
        } else {
            GuardOutcome::Stale
        })
    }
}

/// In‑memory store: one Mutex domain, staged‑clone transactions.
pub struct MemStore {
    domain: Mutex<Domain>,
}

/// Read side of a store adapter: domain rows + pending derivations.
/// Query sources and the facade read through this; a durable adapter
/// (SQLite in a platform host) implements it beside the app‑model
/// store traits, with the same semantics.
pub trait DomainRows: Send + Sync {
    fn rows(&self, prefix: &str) -> Vec<(String, String)>;
    fn pending_count(&self, scope: &RecordScope) -> usize;
}

impl MemStore {
    pub fn new() -> Self {
        Self {
            domain: Mutex::new(Domain::default()),
        }
    }
}

impl DomainRows for MemStore {
    fn rows(&self, prefix: &str) -> Vec<(String, String)> {
        let domain = self.domain.lock().unwrap_or_else(|e| e.into_inner());
        domain
            .kv
            .iter()
            .filter(|(k, v)| k.starts_with(prefix) && !v.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Uncompleted delivery records for a scope (pending derivations).
    fn pending_count(&self, scope: &RecordScope) -> usize {
        let domain = self.domain.lock().unwrap_or_else(|e| e.into_inner());
        domain
            .delivery
            .iter()
            .filter(|r| !r.completed && &r.intent.scope == scope)
            .count()
    }
}

impl Default for MemStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CompositionStore for MemStore {
    type Tx = MemTx;

    fn transact<T, F>(&self, f: F) -> Result<T, ()>
    where
        F: FnOnce(&mut Self::Tx) -> Result<T, ()>,
    {
        let mut guard = self.domain.lock().map_err(|_| ())?;
        let mut tx = MemTx {
            staged: guard.clone(),
        };
        let out = f(&mut tx)?;
        *guard = tx.staged;
        Ok(out)
    }

    fn scope_head(&self) -> Result<ScopeHead, ()> {
        Ok(self.domain.lock().map_err(|_| ())?.head.clone())
    }

    fn snapshot_sections(&self, sections: &[&str]) -> Vec<(String, Vec<(String, String)>)> {
        let domain = self.domain.lock().unwrap_or_else(|e| e.into_inner());
        sections
            .iter()
            .map(|section| {
                let prefix = format!("{}:", section_prefix(section));
                let rows = domain
                    .kv
                    .iter()
                    .filter(|(k, v)| k.starts_with(&prefix) && !v.is_empty())
                    .map(|(k, v)| (k[prefix.len()..].to_owned(), v.clone()))
                    .collect();
                ((*section).to_owned(), rows)
            })
            .collect()
    }
}

impl DeliveryStore for MemStore {
    type Tx = MemTx;

    fn transact<T, F>(&self, f: F) -> Result<T, ()>
    where
        F: FnOnce(&mut Self::Tx) -> Result<T, ()>,
    {
        CompositionStore::transact(self, f)
    }
}
