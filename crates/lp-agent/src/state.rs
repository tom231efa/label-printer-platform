//! Local persistent state for the agent: restricted-permission credentials and an atomic
//! write-started journal that enforces irreversibility across disconnects and restarts.

use crate::{agent_error, agent_info, agent_warn, service::private_acl};
use anyhow::{Context, Result, bail, ensure};
use lp_agent_proto::{JobOutcome, RecentJobOutcome, TransportKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fmt, fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const CREDENTIALS_FILE: &str = "credentials.json";
const JOURNAL_FILE: &str = "write_journal.json";
const MAX_RETAINED_OUTCOMES: usize = 32;

/// Returns current Unix timestamp in seconds.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Resolves the default agent state directory from environment variables or OS conventions.
pub fn default_state_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("LP_AGENT_STATE_DIR")
        && !explicit.trim().is_empty()
    {
        return PathBuf::from(explicit);
    }
    #[cfg(windows)]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local).join("lp-agent");
        }
        PathBuf::from("lp-agent-state")
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join("lp-agent");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("lp-agent");
        }
        PathBuf::from("/var/lib/lp-agent")
    }
}

/// Enrolled agent credentials persisted with owner-only permissions.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCredentials {
    pub server_url: String,
    pub agent_id: String,
    pub agent_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ws_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_cert_path: Option<PathBuf>,
    #[serde(default)]
    pub allow_insecure_lan: bool,
}

impl fmt::Debug for StoredCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredCredentials")
            .field("server_url", &self.server_url)
            .field("agent_id", &self.agent_id)
            .field("agent_token", &"[REDACTED]")
            .field("ws_path", &self.ws_path)
            .field("ca_cert_path", &self.ca_cert_path)
            .field("allow_insecure_lan", &self.allow_insecure_lan)
            .finish()
    }
}

/// Manages local state files (`credentials.json` and `write_journal.json`).
#[derive(Debug, Clone)]
pub struct StateStore {
    dir: PathBuf,
}

impl StateStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn credentials_path(&self) -> PathBuf {
        self.dir.join(CREDENTIALS_FILE)
    }

    pub fn journal_path(&self) -> PathBuf {
        self.dir.join(JOURNAL_FILE)
    }

    /// Saves enrolled credentials atomically with strict `0600` permissions on Unix.
    pub fn save_credentials(&self, creds: &StoredCredentials) -> Result<()> {
        ensure_private_dir(&self.dir)?;
        let bytes = serde_json::to_vec_pretty(creds).context("序列化凭据失败")?;
        write_private_atomic(&self.credentials_path(), &bytes)
    }

    /// Loads enrolled credentials after verifying file permissions are not overly permissive.
    pub fn load_credentials(&self) -> Result<Option<StoredCredentials>> {
        let path = self.credentials_path();
        if fs::symlink_metadata(&path).is_err() {
            return Ok(None);
        }
        let result = (|| -> Result<StoredCredentials> {
            let bytes = private_acl::read_verified_private_file(&path)?;
            let creds: StoredCredentials =
                serde_json::from_slice(&bytes).context("解析凭据文件失败")?;
            ensure!(
                !creds.agent_id.trim().is_empty() && !creds.agent_token.trim().is_empty(),
                "凭据文件缺少有效令牌"
            );
            Ok(creds)
        })();
        match result {
            Ok(creds) => {
                agent_info!(
                    "state",
                    "凭据加载成功 agent_id={} server={} allow_insecure_lan={}",
                    creds.agent_id,
                    creds.server_url,
                    creds.allow_insecure_lan
                );
                Ok(Some(creds))
            }
            Err(err) => {
                agent_error!("state", "凭据加载失败 path={} reason={err}", path.display());
                Err(err)
            }
        }
    }

    /// Loads or creates a durable [`WriteJournal`] stored in `state_dir`.
    pub fn open_journal(&self) -> Result<WriteJournal> {
        ensure_private_dir(&self.dir)?;
        WriteJournal::open(self.journal_path())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JournalEntry {
    job_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transport: Option<TransportKind>,
    device_key: String,
    total_pages: usize,
    started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    outcome: Option<RecentJobOutcome>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct JournalFileData {
    entries: Vec<JournalEntry>,
}

/// Durable write-started record store written BEFORE sending byte 0 of any print job.
///
/// Prevents silent local replay of jobs that already crossed the hardware irreversibility boundary
/// and feeds `agent.hello.recent_outcomes` after reconnects.
pub struct WriteJournal {
    path: Option<PathBuf>,
    state: Mutex<JournalState>,
}

#[derive(Default)]
struct JournalState {
    entries: HashMap<String, JournalEntry>,
    order: Vec<String>,
}

impl WriteJournal {
    /// Creates an in-memory journal (for tests without disk persistence).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            state: Mutex::new(JournalState::default()),
        }
    }

    /// Opens or initializes a persistent journal file at `path`.
    pub fn open(path: PathBuf) -> Result<Self> {
        let mut state = JournalState::default();
        if fs::symlink_metadata(&path).is_ok() {
            let bytes = private_acl::read_verified_private_file(&path)?;
            let data: JournalFileData =
                serde_json::from_slice(&bytes).context("解析写入记录失败")?;
            for entry in data.entries {
                state.order.push(entry.job_id.clone());
                state.entries.insert(entry.job_id.clone(), entry);
            }
        }
        Ok(Self {
            path: Some(path),
            state: Mutex::new(state),
        })
    }

    /// Returns `true` if `job_id` has already crossed the write-started boundary locally.
    pub fn has_started(&self, job_id: &str) -> bool {
        self.state
            .lock()
            .expect("journal lock poisoned")
            .entries
            .contains_key(job_id)
    }

    /// Persists a `writing_started` marker BEFORE byte 0 is written to the printer.
    ///
    /// Fails if the same `job_id` has already been started locally, enforcing no-auto-retry.
    pub fn mark_writing_started(
        &self,
        job_id: &str,
        transport: TransportKind,
        device_key: &str,
        total_pages: usize,
    ) -> Result<()> {
        let mut guard = self.state.lock().expect("journal lock poisoned");
        if guard.entries.contains_key(job_id) {
            bail!("任务已写入过，禁止重复发送");
        }
        let entry = JournalEntry {
            job_id: job_id.to_owned(),
            transport: Some(transport),
            device_key: device_key.to_owned(),
            total_pages,
            started_at: unix_now(),
            outcome: None,
        };
        guard.order.push(job_id.to_owned());
        guard.entries.insert(job_id.to_owned(), entry);
        self.flush_locked(&mut guard)
    }

    /// Updates a started job's record with its terminal hardware observation.
    pub fn record_outcome(&self, mut outcome: RecentJobOutcome) -> Result<()> {
        let mut guard = self.state.lock().expect("journal lock poisoned");
        if let Some(entry) = guard.entries.get_mut(&outcome.job_id) {
            if outcome.transport.is_none() {
                outcome.transport = entry.transport;
            } else if entry.transport.is_none() {
                entry.transport = outcome.transport;
            }
            entry.outcome = Some(outcome);
        } else {
            let job_id = outcome.job_id.clone();
            let entry = JournalEntry {
                job_id: job_id.clone(),
                transport: outcome.transport,
                device_key: outcome.device_key.clone(),
                total_pages: outcome.total_pages,
                started_at: outcome.finished_at,
                outcome: Some(outcome),
            };
            guard.order.push(job_id.clone());
            guard.entries.insert(job_id, entry);
        }
        self.flush_locked(&mut guard)
    }

    /// Returns recent terminal outcomes (and interrupted prior-run writes as `Uncertain`) for
    /// `agent.hello.recent_outcomes`.
    pub fn recent_outcomes(&self) -> Vec<RecentJobOutcome> {
        let guard = self.state.lock().expect("journal lock poisoned");
        let mut out = Vec::new();
        for id in &guard.order {
            if let Some(entry) = guard.entries.get(id)
                && let Some(outcome) = &entry.outcome
            {
                let mut cloned = outcome.clone();
                if cloned.transport.is_none() {
                    cloned.transport = entry.transport;
                }
                out.push(cloned);
            }
        }
        out
    }

    /// Marks any still-open entries from a crashed/restarted previous process as `Uncertain`
    /// so the platform receives an explicit observation on reconnect.
    pub fn finalize_interrupted_on_startup(&self) -> Result<()> {
        let mut guard = self.state.lock().expect("journal lock poisoned");
        let mut finalized_count: usize = 0;
        let now = unix_now();
        for entry in guard.entries.values_mut() {
            if entry.outcome.is_none() {
                entry.outcome = Some(RecentJobOutcome {
                    job_id: entry.job_id.clone(),
                    transport: entry.transport,
                    device_key: entry.device_key.clone(),
                    outcome: JobOutcome::Uncertain,
                    confirmed_pages: 0,
                    transmitted_pages: Some(1),
                    total_pages: entry.total_pages,
                    message: Some("代理重启中断，请现场核对".into()),
                    final_raw_status_b64: None,
                    finished_at: now,
                });
                finalized_count += 1;
            }
        }
        if finalized_count > 0 {
            self.flush_locked(&mut guard)?;
            agent_warn!(
                "job",
                "启动恢复：将 {finalized_count} 个上次中断的作业标记为 uncertain"
            );
        }
        Ok(())
    }

    fn flush_locked(&self, guard: &mut JournalState) -> Result<()> {
        // Trim oldest completed records beyond retention cap while keeping active entries.
        while guard.order.len() > MAX_RETAINED_OUTCOMES {
            let Some(pos) = guard
                .order
                .iter()
                .position(|id| guard.entries.get(id).is_some_and(|e| e.outcome.is_some()))
            else {
                break;
            };
            let removed = guard.order.remove(pos);
            guard.entries.remove(&removed);
        }

        let Some(path) = &self.path else {
            return Ok(());
        };
        let data = JournalFileData {
            entries: guard
                .order
                .iter()
                .filter_map(|id| guard.entries.get(id).cloned())
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&data).context("序列化写入记录失败")?;
        write_private_atomic(path, &bytes)
    }
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    private_acl::ensure_private_state_dir(dir)
}

pub(crate) fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    private_acl::write_private_file_atomic(path, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_state_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lp-agent-{tag}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn credentials_redact_token_and_enforce_permissions() {
        let dir = temp_state_dir("creds");
        let store = StateStore::new(&dir);
        let creds = StoredCredentials {
            server_url: "https://labels.example.test".into(),
            agent_id: "ag_01".into(),
            agent_token: "super-secret-agent-token-value".into(),
            ws_path: Some("/api/agent/ws".into()),
            ca_cert_path: None,
            allow_insecure_lan: false,
        };

        let dbg = format!("{creds:?}");
        assert!(!dbg.contains("super-secret-agent-token-value"));
        assert!(dbg.contains("[REDACTED]"));

        store.save_credentials(&creds).unwrap();
        let loaded = store.load_credentials().unwrap().unwrap();
        assert_eq!(loaded, creds);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.credentials_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);

            fs::set_permissions(store.credentials_path(), fs::Permissions::from_mode(0o644))
                .unwrap();
            let err = store.load_credentials().unwrap_err();
            assert!(err.to_string().contains("权限过宽"));
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_journal_persists_blocks_duplicate_and_finalizes_interrupted() {
        let dir = temp_state_dir("journal");
        let store = StateStore::new(&dir);
        let journal = store.open_journal().unwrap();

        journal
            .mark_writing_started("job-1", TransportKind::Usb, "04f9-2086-sn-SIM01", 2)
            .unwrap();
        assert!(journal.has_started("job-1"));
        assert!(
            journal
                .mark_writing_started("job-1", TransportKind::Usb, "04f9-2086-sn-SIM01", 2)
                .is_err()
        );

        // Simulate restart before outcome was recorded.
        let reopened = store.open_journal().unwrap();
        assert!(reopened.has_started("job-1"));
        reopened.finalize_interrupted_on_startup().unwrap();
        let outcomes = reopened.recent_outcomes();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].job_id, "job-1");
        assert_eq!(outcomes[0].outcome, JobOutcome::Uncertain);

        let _ = fs::remove_dir_all(&dir);
    }
}
