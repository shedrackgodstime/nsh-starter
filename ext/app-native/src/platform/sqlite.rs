//! Durable SQLite store adapter (host port implementation).
//!
//! Adapted from app‑model's composition SQLite sample: one connection
//! per transaction, `BEGIN IMMEDIATE` + WAL/`synchronous=FULL` +
//! busy timeout, atomic conditional writes on the scope head row
//! (§5.3 mechanism: conditional write under the writer lock). One
//! database backs everything: scope head, domain `kv`, bootstrap
//! `sections`, receipts, and delivery records — the same atomic
//! domain `CompositionStore` + `DeliveryStore` require.
//!
//! Fresh databases only: the schema is created current (no legacy
//! migrations yet — add them loudly when an older file must open).

use std::path::{Path, PathBuf};

use app_core::DomainRows;
use app_model::composition::{ComposedTx, CompositionStore, Receipt, ScopeHead};
use app_model::delivery::{
    DeliveryIntent, DeliveryStore, DeliveryTx, GuardOutcome, RecordScope, StoredRecord,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scope_head (id INTEGER PRIMARY KEY CHECK (id = 1),
  namespace TEXT, generation INTEGER NOT NULL, owner_epoch INTEGER NOT NULL DEFAULT 0);
INSERT OR IGNORE INTO scope_head (id, namespace, generation, owner_epoch) VALUES (1, NULL, 0, 0);
CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS sections (section TEXT NOT NULL, k TEXT NOT NULL, v TEXT NOT NULL,
  PRIMARY KEY (section, k));
CREATE TABLE IF NOT EXISTS receipts (
  operation_id TEXT PRIMARY KEY, command TEXT NOT NULL,
  request_fingerprint TEXT NOT NULL, outcome_enqueued INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS delivery_records (
  operation_id TEXT PRIMARY KEY,
  scope_kind TEXT NOT NULL, namespace TEXT, generation INTEGER, scope_lane TEXT,
  command TEXT NOT NULL, payload TEXT NOT NULL, created_at_ms INTEGER NOT NULL,
  ordering_lane TEXT, sequence INTEGER NOT NULL UNIQUE,
  claim_token TEXT, claim_worker TEXT, claim_expires_at_ms INTEGER,
  attempt_count INTEGER NOT NULL, next_attempt_at_ms INTEGER NOT NULL,
  completed INTEGER NOT NULL, terminal_code TEXT, terminal_exhausted INTEGER,
  user_actionable_code TEXT, last_outcome_code TEXT,
  claim_started INTEGER NOT NULL DEFAULT 0, external_certainty TEXT NOT NULL DEFAULT 'not_started',
  uncertain_since_ms INTEGER, last_reconcile_evidence_ref TEXT, started_reclaim TEXT NOT NULL DEFAULT 'retain', terminal_kind TEXT, last_claim_worker TEXT);
";

fn reopen(path: &Path) -> Result<Connection, ()> {
    let conn = Connection::open(path).map_err(|_| ())?;
    conn.pragma_update(None, "journal_mode", "WAL")
        .map_err(|_| ())?;
    conn.pragma_update(None, "synchronous", "FULL")
        .map_err(|_| ())?;
    conn.pragma_update(None, "busy_timeout", 10000)
        .map_err(|_| ())?;
    conn.execute_batch(SCHEMA).map_err(|_| ())?;
    Ok(conn)
}

fn read_head(conn: &Connection) -> ScopeHead {
    let (ns, generation, owner_epoch): (Option<String>, i64, i64) = conn
        .query_row(
            "SELECT namespace, generation, owner_epoch FROM scope_head WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    ScopeHead {
        namespace: ns,
        generation: generation as u64,
        owner_epoch: owner_epoch as u64,
    }
}

/// Durable store over one SQLite file. Clone is cheap (path only);
/// every transaction opens its own connection, like the sample.
#[derive(Clone)]
pub struct SqliteStore {
    path: PathBuf,
}

impl SqliteStore {
    pub fn open(path: &Path) -> Result<Self, ()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| ())?;
        }
        let _ = reopen(path)?;
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    fn conn(&self) -> Result<Connection, ()> {
        reopen(&self.path)
    }
}

impl DomainRows for SqliteStore {
    fn rows(&self, prefix: &str) -> Vec<(String, String)> {
        let conn = self.conn().expect("open store for rows");
        let mut stmt = conn
            .prepare("SELECT k, v FROM kv WHERE k LIKE ?1 AND v <> '' ORDER BY k")
            .unwrap();
        let like = format!("{prefix}%");
        stmt.query_map(params![like], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .unwrap()
        .filter_map(Result::ok)
        .collect()
    }

    fn pending_count(&self, scope: &RecordScope) -> usize {
        let conn = self.conn().expect("open store for pending count");
        let (kind, ns, generation, lane) = scope_columns(scope);
        conn.query_row(
            "SELECT COUNT(*) FROM delivery_records WHERE completed = 0 \
             AND scope_kind = ?1 AND IFNULL(namespace,'') = IFNULL(?2,'') \
             AND IFNULL(generation,-1) = IFNULL(?3,-1) AND IFNULL(scope_lane,'') = IFNULL(?4,'')",
            params![kind, ns, generation, lane],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as usize
    }
}

pub struct SqlTx {
    conn: Connection,
}

impl ComposedTx for SqlTx {
    fn scope_head(&self) -> ScopeHead {
        read_head(&self.conn)
    }

    fn claim_owner_epoch(&mut self) -> Result<u64, ()> {
        self.conn
            .execute(
                "UPDATE scope_head SET owner_epoch = owner_epoch + 1 WHERE id = 1",
                [],
            )
            .map_err(|_| ())?;
        Ok(read_head(&self.conn).owner_epoch)
    }

    fn guard_scope(&mut self, expected: Option<&(String, u64, u64)>) -> Result<bool, ()> {
        let Some((ns, generation, owner_epoch)) = expected else {
            return Ok(true);
        };
        let changed = self
            .conn
            .execute(
                "UPDATE scope_head SET generation = generation \
                 WHERE id = 1 AND namespace = ?1 AND generation = ?2 \
                 AND (?3 = 0 OR owner_epoch = ?3)",
                params![ns, *generation as i64, *owner_epoch as i64],
            )
            .map_err(|_| ())?;
        Ok(changed == 1)
    }

    fn advance_scope(&mut self, namespace: Option<String>, owner_epoch: u64) -> Result<u64, ()> {
        self.conn
            .execute(
                "UPDATE scope_head SET namespace = ?1, generation = generation + 1, \
                 owner_epoch = CASE WHEN ?2 > 0 THEN ?2 ELSE owner_epoch END WHERE id = 1",
                params![namespace, owner_epoch as i64],
            )
            .map_err(|_| ())?;
        Ok(read_head(&self.conn).generation)
    }

    fn receipt(&self, operation_id: &str) -> Option<Receipt> {
        self.conn
            .query_row(
                "SELECT operation_id, command, request_fingerprint, outcome_enqueued, created_at_ms \
                 FROM receipts WHERE operation_id = ?1",
                params![operation_id],
                |r| {
                    Ok(Receipt {
                        operation_id: r.get(0)?,
                        command: r.get(1)?,
                        request_fingerprint: r.get(2)?,
                        outcome_enqueued: r.get::<_, i64>(3)? != 0,
                        created_at_ms: r.get(4)?,
                    })
                },
            )
            .optional()
            .unwrap()
    }

    fn put_receipt(&mut self, receipt: Receipt) -> Result<(), ()> {
        self.conn
            .execute(
                "INSERT INTO receipts(operation_id,command,request_fingerprint,outcome_enqueued,created_at_ms) \
                 VALUES(?1,?2,?3,?4,?5)",
                params![
                    receipt.operation_id,
                    receipt.command,
                    receipt.request_fingerprint,
                    receipt.outcome_enqueued as i64,
                    receipt.created_at_ms
                ],
            )
            .map_err(|_| ())?;
        Ok(())
    }

    fn insert_delivery(&mut self, record: StoredRecord) -> Result<(), ()> {
        insert_record(&self.conn, &record)
    }

    fn delivery_records(&self) -> Vec<StoredRecord> {
        decode_all(&self.conn)
    }

    fn delivery_replace(&mut self, record: StoredRecord) -> Result<(), ()> {
        replace_record(&self.conn, &record)
    }

    fn delivery_remove(&mut self, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
        delete_record(&self.conn, operation_id, scope)
    }

    fn domain_get(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT v FROM kv WHERE k = ?1 AND v <> ''",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .unwrap()
    }

    fn domain_put(&mut self, key: &str, value: &str) -> Result<(), ()> {
        self.conn
            .execute(
                "INSERT INTO kv(k,v) VALUES(?1,?2) ON CONFLICT(k) DO UPDATE SET v=excluded.v",
                params![key, value],
            )
            .map_err(|_| ())?;
        Ok(())
    }

    fn apply_section(&mut self, section: &str, rows: &[(String, String)]) -> Result<(), ()> {
        for (k, v) in rows {
            self.conn
                .execute(
                    "INSERT INTO sections(section,k,v) VALUES(?1,?2,?3) \
                     ON CONFLICT(section,k) DO UPDATE SET v=excluded.v",
                    params![section, k, v],
                )
                .map_err(|_| ())?;
        }
        Ok(())
    }
}

impl CompositionStore for SqliteStore {
    type Tx = SqlTx;

    fn transact<T, F>(&self, f: F) -> Result<T, ()>
    where
        F: FnOnce(&mut Self::Tx) -> Result<T, ()>,
    {
        let conn = self.conn()?;
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|_| ())?;
        let mut tx = SqlTx { conn };
        match f(&mut tx) {
            Ok(v) => {
                tx.conn.execute_batch("COMMIT").map_err(|_| ())?;
                Ok(v)
            }
            Err(e) => {
                let _ = tx.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn scope_head(&self) -> Result<ScopeHead, ()> {
        Ok(read_head(&self.conn()?))
    }

    fn snapshot_sections(&self, sections: &[&str]) -> Vec<(String, Vec<(String, String)>)> {
        let conn = self.conn().expect("open store for snapshot");
        conn.execute_batch("BEGIN").unwrap();
        let mut out = Vec::new();
        for section in sections {
            let mut stmt = conn
                .prepare("SELECT k, v FROM sections WHERE section = ?1 ORDER BY k")
                .unwrap();
            let rows = stmt
                .query_map(params![section], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                })
                .unwrap();
            let collected: Vec<(String, String)> = rows.filter_map(Result::ok).collect();
            out.push(((*section).to_string(), collected));
        }
        let _ = conn.execute_batch("COMMIT");
        out
    }
}

pub struct SqlDelivTx {
    conn: Connection,
}

impl DeliveryTx for SqlDelivTx {
    fn guard_scope(&mut self, scope: &RecordScope) -> Result<bool, ()> {
        match scope {
            RecordScope::Namespace {
                namespace,
                generation,
            } => {
                let changed = self
                    .conn
                    .execute(
                        "UPDATE scope_head SET generation = generation \
                         WHERE id = 1 AND namespace = ?1 AND generation = ?2",
                        params![namespace, *generation as i64],
                    )
                    .map_err(|_| ())?;
                Ok(changed == 1)
            }
            RecordScope::Background { .. } => Ok(true),
        }
    }

    fn guard_scope_typed(
        &mut self,
        scope: &RecordScope,
        owner_epoch: Option<u64>,
    ) -> Result<GuardOutcome, ()> {
        let current = self.guard_scope(scope)?;
        if !current {
            return Ok(GuardOutcome::Stale);
        }
        if let (RecordScope::Namespace { .. }, Some(epoch)) = (scope, owner_epoch)
            && epoch > 0
        {
            let head_epoch: i64 = self
                .conn
                .query_row("SELECT owner_epoch FROM scope_head WHERE id = 1", [], |r| r.get(0))
                .map_err(|_| ())?;
            if head_epoch != epoch as i64 {
                return Ok(GuardOutcome::Stale);
            }
        }
        Ok(GuardOutcome::Current)
    }

    fn records(&self) -> Vec<StoredRecord> {
        decode_all(&self.conn)
    }

    fn insert(&mut self, record: StoredRecord) -> Result<(), ()> {
        insert_record(&self.conn, &record)
    }

    fn replace(&mut self, record: StoredRecord) -> Result<(), ()> {
        replace_record(&self.conn, &record)
    }

    fn remove(&mut self, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
        delete_record(&self.conn, operation_id, scope)
    }
}

impl DeliveryStore for SqliteStore {
    type Tx = SqlDelivTx;

    fn transact<T, F>(&self, f: F) -> Result<T, ()>
    where
        F: FnOnce(&mut Self::Tx) -> Result<T, ()>,
    {
        let conn = self.conn()?;
        conn.execute_batch("BEGIN IMMEDIATE").map_err(|_| ())?;
        let mut tx = SqlDelivTx { conn };
        match f(&mut tx) {
            Ok(v) => {
                tx.conn.execute_batch("COMMIT").map_err(|_| ())?;
                Ok(v)
            }
            Err(e) => {
                let _ = tx.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }
}

// ---- delivery record codec (adapted from app-model's sample adapter) ----

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn scope_columns(scope: &RecordScope) -> (String, Option<String>, Option<i64>, Option<String>) {
    match scope {
        RecordScope::Namespace {
            namespace,
            generation,
        } => (
            "namespace".to_string(),
            Some(namespace.clone()),
            Some(*generation as i64),
            None,
        ),
        RecordScope::Background { lane } => {
            ("background".to_string(), None, None, Some(lane.clone()))
        }
    }
}

fn decode_scope(
    kind: String,
    namespace: Option<String>,
    generation: Option<i64>,
    lane: Option<String>,
) -> RecordScope {
    if kind == "namespace" {
        RecordScope::namespace(
            namespace.unwrap_or_default(),
            generation.unwrap_or(0) as u64,
        )
    } else {
        RecordScope::background(lane.unwrap_or_default())
    }
}

fn decode_record(row: &Row) -> rusqlite::Result<StoredRecord> {
    let scope = decode_scope(row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?);
    let terminal_code: Option<String> = row.get(16)?;
    let terminal_exhausted: Option<i64> = row.get(17)?;
    let user_code: Option<String> = row.get(18)?;
    let last_code: Option<String> = row.get(19)?;
    let claim_token: Option<String> = row.get(10)?;
    let claim_worker: Option<String> = row.get(11)?;
    let claim_expires: Option<i64> = row.get(12)?;
    let claim_started_flag = row.get::<_, i64>(20)? != 0;
    let decoded_terminal_kind: Option<app_model::delivery::TerminalKind> = {
        let raw_kind: Option<String> = row.get(25).unwrap_or(None);
        match raw_kind.as_deref() {
            Some("budget") => Some(app_model::delivery::TerminalKind::BudgetExhausted),
            Some("transport") => Some(app_model::delivery::TerminalKind::TransportTerminal),
            Some("definitive") => Some(app_model::delivery::TerminalKind::DefinitivelyNotApplied),
            Some(_) => return Err(rusqlite::Error::InvalidQuery),
            None => {
                if terminal_code.is_some() {
                    Some(if terminal_exhausted.unwrap_or(0) != 0 {
                        app_model::delivery::TerminalKind::BudgetExhausted
                    } else {
                        app_model::delivery::TerminalKind::TransportTerminal
                    })
                } else {
                    None
                }
            }
        }
    };
    Ok(StoredRecord {
        intent: DeliveryIntent {
            operation_id: row.get(0)?,
            scope,
            command: row.get(5)?,
            payload: row.get(6)?,
            created_at_ms: row.get(7)?,
            ordering_lane: row.get(8)?,
            started_reclaim: {
                let raw: String = row.get(24)?;
                if let Some(rest) = raw.strip_prefix("idem:") {
                    match rest.rsplit_once('@') {
                        Some((authority, version)) => {
                            app_model::delivery::StartedReclaimPolicy::IdempotentDeclared {
                                authority_id: authority.to_string(),
                                declaration_version: version
                                    .parse()
                                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                            }
                        }
                        None => return Err(rusqlite::Error::InvalidQuery),
                    }
                } else if raw == "retain" {
                    app_model::delivery::StartedReclaimPolicy::RetainUncertain
                } else {
                    return Err(rusqlite::Error::InvalidQuery);
                }
            },
        },
        sequence: row.get::<_, i64>(9)? as u64,
        claim: claim_token.map(|token| app_model::delivery::ClaimInfo {
            claim_token: token,
            worker_id: claim_worker.unwrap_or_default(),
            expires_at_ms: claim_expires.unwrap_or(0),
            started: claim_started_flag,
        }),
        attempt_count: row.get::<_, i64>(13)? as u64,
        next_attempt_at_ms: row.get(14)?,
        completed: row.get::<_, i64>(15)? != 0,
        terminal: terminal_code.map(|code| app_model::delivery::TerminalInfo {
            code: leak(code),
            exhausted: terminal_exhausted.unwrap_or(0) != 0,
            kind: decoded_terminal_kind.expect("terminal row must decode a terminal kind"),
        }),
        user_actionable_code: user_code.map(leak),
        last_outcome_code: last_code.map(leak),
        certainty: match row.get::<_, String>(21)?.as_str() {
            "not_started" => app_model::delivery::ExternalCertainty::NotStarted,
            "uncertain" => app_model::delivery::ExternalCertainty::Uncertain,
            "certain_applied" => app_model::delivery::ExternalCertainty::CertainApplied,
            "certain_not_applied" => app_model::delivery::ExternalCertainty::CertainNotApplied,
            _other => return Err(rusqlite::Error::InvalidQuery),
        },
        uncertain_since_ms: row.get(22)?,
        last_reconcile_evidence_ref: row.get(23)?,
        last_claim_worker: row.get(26)?,
    })
}

const DELIVERY_COLS: &str = "operation_id, scope_kind, namespace, generation, scope_lane, \
    command, payload, created_at_ms, ordering_lane, sequence, \
    claim_token, claim_worker, claim_expires_at_ms, attempt_count, \
    next_attempt_at_ms, completed, terminal_code, terminal_exhausted, \
    user_actionable_code, last_outcome_code, claim_started, external_certainty, \
    uncertain_since_ms, last_reconcile_evidence_ref, started_reclaim, terminal_kind, last_claim_worker";

fn decode_all(conn: &Connection) -> Vec<StoredRecord> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {DELIVERY_COLS} FROM delivery_records ORDER BY sequence"
        ))
        .unwrap();
    let rows = stmt.query_map([], decode_record).unwrap();
    rows.collect::<Result<Vec<_>, _>>()
        .expect("delivery_records decode failed: corrupt or unknown enum value")
}

#[allow(clippy::type_complexity)]
fn record_params(
    r: &StoredRecord,
) -> (
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<String>,
    String,
    String,
    i64,
    Option<String>,
    i64,
    Option<String>,
    Option<String>,
    Option<i64>,
    i64,
    i64,
    i64,
    Option<String>,
    Option<i64>,
    Option<String>,
    Option<String>,
    i64,
    String,
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
) {
    let (kind, ns, generation_value, lane) = scope_columns(&r.intent.scope);
    (
        r.intent.operation_id.clone(),
        kind,
        ns,
        generation_value,
        lane,
        r.intent.command.clone(),
        r.intent.payload.clone(),
        r.intent.created_at_ms,
        r.intent.ordering_lane.clone(),
        r.sequence as i64,
        r.claim.as_ref().map(|c| c.claim_token.clone()),
        r.claim.as_ref().map(|c| c.worker_id.clone()),
        r.claim.as_ref().map(|c| c.expires_at_ms),
        r.attempt_count as i64,
        r.next_attempt_at_ms,
        r.completed as i64,
        r.terminal.as_ref().map(|t| t.code.to_string()),
        r.terminal.as_ref().map(|t| t.exhausted as i64),
        r.user_actionable_code.map(str::to_string),
        r.last_outcome_code.map(str::to_string),
        r.claim.as_ref().map(|c| c.started as i64).unwrap_or(0),
        match r.certainty {
            app_model::delivery::ExternalCertainty::NotStarted => "not_started",
            app_model::delivery::ExternalCertainty::Uncertain => "uncertain",
            app_model::delivery::ExternalCertainty::CertainApplied => "certain_applied",
            app_model::delivery::ExternalCertainty::CertainNotApplied => "certain_not_applied",
        }
        .to_string(),
        r.uncertain_since_ms,
        r.last_reconcile_evidence_ref.clone(),
        match &r.intent.started_reclaim {
            app_model::delivery::StartedReclaimPolicy::RetainUncertain => "retain".to_string(),
            app_model::delivery::StartedReclaimPolicy::IdempotentDeclared {
                authority_id,
                declaration_version,
            } => {
                format!("idem:{authority_id}@{declaration_version}")
            }
        },
        r.terminal.as_ref().map(|t| {
            match t.kind {
                app_model::delivery::TerminalKind::BudgetExhausted => "budget",
                app_model::delivery::TerminalKind::TransportTerminal => "transport",
                app_model::delivery::TerminalKind::DefinitivelyNotApplied => "definitive",
            }
            .to_string()
        }),
        r.last_claim_worker.clone(),
    )
}

fn insert_record(conn: &Connection, r: &StoredRecord) -> Result<(), ()> {
    let p = record_params(r);
    conn.execute(
        &format!("INSERT INTO delivery_records ({DELIVERY_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27)"),
        params![p.0,p.1,p.2,p.3,p.4,p.5,p.6,p.7,p.8,p.9,p.10,p.11,p.12,p.13,p.14,p.15,p.16,p.17,p.18,p.19,p.20,p.21,p.22,p.23,p.24,p.25,p.26],
    )
    .map_err(|_| ())?;
    Ok(())
}

fn replace_record(conn: &Connection, r: &StoredRecord) -> Result<(), ()> {
    let p = record_params(r);
    let changed = conn
        .execute(
            "UPDATE delivery_records SET scope_kind=?2,namespace=?3,generation=?4,scope_lane=?5,\
             command=?6,payload=?7,created_at_ms=?8,ordering_lane=?9,sequence=?10,\
             claim_token=?11,claim_worker=?12,claim_expires_at_ms=?13,attempt_count=?14,\
             next_attempt_at_ms=?15,completed=?16,terminal_code=?17,terminal_exhausted=?18,\
             user_actionable_code=?19,last_outcome_code=?20,claim_started=?21,external_certainty=?22,uncertain_since_ms=?23,last_reconcile_evidence_ref=?24,started_reclaim=?25,terminal_kind=?26,last_claim_worker=?27 WHERE operation_id=?1",
            params![p.0,p.1,p.2,p.3,p.4,p.5,p.6,p.7,p.8,p.9,p.10,p.11,p.12,p.13,p.14,p.15,p.16,p.17,p.18,p.19,p.20,p.21,p.22,p.23,p.24,p.25,p.26],
        )
        .map_err(|_| ())?;
    if changed == 0 {
        return Err(());
    }
    Ok(())
}

fn delete_record(conn: &Connection, operation_id: &str, scope: &RecordScope) -> Result<(), ()> {
    let (kind, ns, generation_value, lane) = scope_columns(scope);
    conn.execute(
        "DELETE FROM delivery_records WHERE operation_id=?1 AND scope_kind=?2 \
         AND IFNULL(namespace,'')=IFNULL(?3,'') AND IFNULL(generation,-1)=IFNULL(?4,-1) \
         AND IFNULL(scope_lane,'')=IFNULL(?5,'')",
        params![operation_id, kind, ns, generation_value, lane],
    )
    .map_err(|_| ())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::ports::{NullScheduler, Transport};
    use app_core::{Application, Intent, Outcome, SectionId};
    use std::sync::Arc;

    struct OkTransport;
    impl Transport for OkTransport {
        fn send(&self, _payload: &str) -> Result<(), String> {
            Ok(())
        }
    }

    fn temp_path(tag: &str) -> PathBuf {
        static CTR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = CTR.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "app-native-sqlite-{tag}-{}-{n}.db",
            std::process::id()
        ))
    }

    #[test]
    fn durable_restart_recovers_tasks_and_pending_delivery() {
        let path = temp_path("restart");
        {
            let store = Arc::new(SqliteStore::open(&path).unwrap());
            let app =
                Application::with_store(store, Arc::new(OkTransport), Arc::new(NullScheduler));
            assert_eq!(
                app.execute(Intent::AddTask {
                    title: "Durable".into()
                }),
                Outcome::Committed
            );
        }
        // Reopen the same file: committed task + pending delivery survive
        // process restart (new store object, new spine instance).
        let store = Arc::new(SqliteStore::open(&path).unwrap());
        let app = Application::with_store(store, Arc::new(OkTransport), Arc::new(NullScheduler));
        match app.snapshot(SectionId::Tasks) {
            app_core::ui::SectionView::Tasks(s) => {
                assert_eq!(s.snapshot.items.len(), 1);
                assert_eq!(s.snapshot.items[0].title, "Durable");
                assert_eq!(s.snapshot.pending_delivery, 1);
            }
            other => panic!("expected tasks view, got {other:?}"),
        }
        assert_eq!(
            app.execute(Intent::SyncNow),
            Outcome::Synced {
                acked: 1,
                still_pending: 0
            }
        );
        let _ = std::fs::remove_file(&path);
    }
}
