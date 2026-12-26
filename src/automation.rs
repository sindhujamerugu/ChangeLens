//! Intelligent GitHub automation: audited HMAC-SHA256 webhook verification,
//! reliable atomic persistence, startup job recovery, split rate limiting,
//! fail-closed API authentication, and bounded background job execution.
//!
//! Security invariants:
//! - Webhook secrets and optional admin tokens are held in `Zeroizing<String>`
//!   and are never serialized, logged, or returned in any HTTP response.
//! - Cryptographic verification uses audited `hmac` + `sha2` + `subtle` crates
//!   (no custom cryptographic algorithms).
//! - Webhooks fail closed (`503`) when `GITHUB_WEBHOOK_SECRET` is unset.
//! - Invalid-signature floods are tracked in a separate per-source bucket so
//!   they cannot exhaust the valid webhook delivery budget.
//! - `X-GitHub-Delivery` IDs are recorded only after signature verification,
//!   header validation, and payload parsing all succeed.
//! - Non-loopback server binds refuse to start without `CHANGELENS_ADMIN_TOKEN`.
//! - Background jobs run existing read-only `git2` + `pipeline::analyze` inside
//!   `tokio::task::spawn_blocking` and never execute arbitrary repository code.

use crate::github::{self, GitHubError, GitHubState};
use crate::pipeline::{self, AnalyzeRequest};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, RwLock, Semaphore, mpsc};
use zeroize::Zeroizing;

type HmacSha256 = Hmac<Sha256>;

const DEFAULT_STORE_PATH: &str = ".changelens-cache/automation-state.json";
const MAX_STORED_DELIVERIES: usize = 2048;
const MAX_STORED_JOBS: usize = 200;
const DEFAULT_MAX_ATTEMPTS: u32 = 3;
const DEFAULT_RATE_LIMIT_PER_MIN: usize = 120;
const DEFAULT_INVALID_SIG_LIMIT_PER_MIN: usize = 30;
const MAX_RATE_LIMIT_KEYS: usize = 1024;
const ZERO_SHA: &str = "0000000000000000000000000000000000000000";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

// ---------------------------------------------------------------------------
// Audited HMAC-SHA-256 verification (hmac + sha2 + subtle)
// ---------------------------------------------------------------------------

pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    // HMAC accepts keys of any length; `new_from_slice` cannot fail for HmacSha256.
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC-SHA256 accepts any key size");
    mac.update(message);
    let out = mac.finalize().into_bytes();
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&out);
    bytes
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = [0u8; 32];
    for i in 0..32 {
        let hi = hex_nibble(bytes[2 * i])?;
        let lo = hex_nibble(bytes[2 * i + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Constant-time comparison of two secret byte slices of arbitrary length.
pub fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

/// Verify GitHub's `X-Hub-Signature-256: sha256=<hex>` header using audited
/// `hmac` + `sha2` + `subtle::ConstantTimeEq`.
pub fn verify_webhook_signature(secret: &str, payload: &[u8], signature_header: &str) -> bool {
    let Some(hex_sig) = signature_header.trim().strip_prefix("sha256=") else {
        return false;
    };
    let Some(provided) = hex_decode_32(hex_sig) else {
        return false;
    };
    let expected = hmac_sha256(secret.as_bytes(), payload);
    bool::from(expected.ct_eq(&provided))
}

pub fn format_webhook_signature(secret: &str, payload: &[u8]) -> String {
    format!(
        "sha256={}",
        hex_encode(&hmac_sha256(secret.as_bytes(), payload))
    )
}

// ---------------------------------------------------------------------------
// Data model & persistent state (JSON schema preserved from Phase 5)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobResultSummary {
    pub risk_v1_score: Option<u8>,
    pub risk_v1_level: String,
    pub risk_v2_score: Option<u8>,
    pub risk_v2_category: String,
    pub guardrail_applied: Option<String>,
    pub confidence_pct: Option<u8>,
    pub confidence_band: String,
    pub changed_files: usize,
    pub changed_functions: usize,
    pub direct_impacted: usize,
    pub indirect_impacted: usize,
    pub resolved_call_sites: usize,
    pub internal_unresolved_call_sites: usize,
    pub unsupported_call_sites: usize,
    pub external_call_sites: usize,
    pub unsupported_files: usize,
    pub syntax_error_files: usize,
    pub summary_explanation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisJob {
    pub id: String,
    pub repo_key: String,
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub event_type: String,
    pub pr_number: Option<u64>,
    pub base_sha: String,
    pub target_sha: String,
    pub delivery_id: Option<String>,
    pub status: JobStatus,
    pub attempts: u32,
    pub max_attempts: u32,
    pub created_at_secs: u64,
    pub started_at_secs: Option<u64>,
    pub finished_at_secs: Option<u64>,
    pub error: Option<String>,
    pub result_summary: Option<JobResultSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitoredRepo {
    pub owner: String,
    pub repo: String,
    pub full_name: String,
    pub repo_key: String,
    pub html_url: String,
    pub enabled: bool,
    /// Empty means monitor all branches; non-empty monitors listed branches only.
    pub monitored_branches: Vec<String>,
    pub connected_by: Option<String>,
    pub connected_at_secs: u64,
    pub last_event_at_secs: Option<u64>,
    pub last_delivery_id: Option<String>,
    pub last_analyzed_sha: Option<String>,
    pub last_job_status: Option<JobStatus>,
    pub last_job_id: Option<String>,
    pub last_risk_score: Option<u8>,
    pub last_risk_category: Option<String>,
    pub last_confidence_pct: Option<u8>,
    pub last_confidence_band: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedAutomationData {
    repos: BTreeMap<String, MonitoredRepo>,
    deliveries: BTreeMap<String, u64>,
    jobs: BTreeMap<String, AnalysisJob>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutomationStatusDto {
    pub webhook_configured: bool,
    pub auth_required: bool,
    pub persistence_healthy: bool,
    pub persistence_error: Option<String>,
    pub monitored_repo_count: usize,
    pub enabled_repo_count: usize,
    pub pending_jobs: usize,
    pub running_jobs: usize,
    pub completed_jobs: usize,
    pub failed_jobs: usize,
    pub cancelled_jobs: usize,
    pub tracked_deliveries: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    pub requeued_pending: usize,
    pub recovered_running: usize,
    pub marked_failed: usize,
}

#[derive(Clone)]
pub struct AutomationConfig {
    /// Zeroized on drop; never logged, serialized, or returned in responses.
    webhook_secret: Option<Zeroizing<String>>,
    /// Zeroized on drop; required for non-loopback binds or when `require_auth = true`.
    admin_token: Option<Zeroizing<String>>,
    pub require_auth: bool,
    pub store_path: PathBuf,
    pub persist_to_disk: bool,
    pub rate_limit_per_min: usize,
    pub invalid_sig_limit_per_min: usize,
    pub max_concurrency: usize,
    pub max_attempts: u32,
}

impl AutomationConfig {
    pub fn from_env(max_concurrency: usize) -> Self {
        let webhook_secret = std::env::var("GITHUB_WEBHOOK_SECRET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(Zeroizing::new);
        let admin_token = std::env::var("CHANGELENS_ADMIN_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(Zeroizing::new);
        let require_auth = admin_token.is_some();
        let store_path = std::env::var("CHANGELENS_AUTOMATION_STORE")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_STORE_PATH));
        let rate_limit_per_min = std::env::var("CHANGELENS_WEBHOOK_RATE_LIMIT_PER_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_RATE_LIMIT_PER_MIN)
            .max(1);
        let invalid_sig_limit_per_min =
            std::env::var("CHANGELENS_WEBHOOK_INVALID_SIG_LIMIT_PER_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_INVALID_SIG_LIMIT_PER_MIN)
                .max(1);
        AutomationConfig {
            webhook_secret,
            admin_token,
            require_auth,
            store_path,
            persist_to_disk: true,
            rate_limit_per_min,
            invalid_sig_limit_per_min,
            max_concurrency: max_concurrency.max(1),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
        }
    }

    pub fn for_testing(webhook_secret: Option<String>, store_path: Option<PathBuf>) -> Self {
        let persist = store_path.is_some();
        AutomationConfig {
            webhook_secret: webhook_secret.map(Zeroizing::new),
            admin_token: None,
            require_auth: false,
            store_path: store_path.unwrap_or_else(|| PathBuf::from(DEFAULT_STORE_PATH)),
            persist_to_disk: persist,
            rate_limit_per_min: 1000,
            invalid_sig_limit_per_min: 30,
            max_concurrency: 2,
            max_attempts: 2,
        }
    }

    pub fn with_admin_token(mut self, token: impl Into<String>) -> Self {
        self.admin_token = Some(Zeroizing::new(token.into()));
        self.require_auth = true;
        self
    }

    pub fn with_rate_limits(mut self, valid_per_min: usize, invalid_per_min: usize) -> Self {
        self.rate_limit_per_min = valid_per_min.max(1);
        self.invalid_sig_limit_per_min = invalid_per_min.max(1);
        self
    }

    pub fn webhook_configured(&self) -> bool {
        self.webhook_secret.is_some()
    }

    pub fn admin_token_configured(&self) -> bool {
        self.admin_token.is_some()
    }
}

#[derive(Debug)]
struct RateWindow {
    window_start_secs: u64,
    count: usize,
}

#[derive(Debug, Default)]
struct SplitRateLimiter {
    valid_window: Option<RateWindow>,
    invalid_by_source: BTreeMap<String, RateWindow>,
}

impl SplitRateLimiter {
    fn check_invalid_blocked(&mut self, source: &str, limit: usize, now: u64) -> bool {
        if let Some(win) = self.invalid_by_source.get(source)
            && now.saturating_sub(win.window_start_secs) < 60
            && win.count >= limit
        {
            return true;
        }
        false
    }

    fn record_invalid(&mut self, source: &str, now: u64) {
        if self.invalid_by_source.len() >= MAX_RATE_LIMIT_KEYS
            && !self.invalid_by_source.contains_key(source)
        {
            self.invalid_by_source
                .retain(|_, w| now.saturating_sub(w.window_start_secs) < 60);
            if self.invalid_by_source.len() >= MAX_RATE_LIMIT_KEYS
                && let Some(oldest) = self.invalid_by_source.keys().next().cloned()
            {
                self.invalid_by_source.remove(&oldest);
            }
        }
        let win = self
            .invalid_by_source
            .entry(source.to_string())
            .or_insert(RateWindow {
                window_start_secs: now,
                count: 0,
            });
        if now.saturating_sub(win.window_start_secs) >= 60 {
            win.window_start_secs = now;
            win.count = 0;
        }
        win.count += 1;
    }

    fn allow_valid(&mut self, limit: usize, now: u64) -> bool {
        let win = self.valid_window.get_or_insert(RateWindow {
            window_start_secs: now,
            count: 0,
        });
        if now.saturating_sub(win.window_start_secs) >= 60 {
            win.window_start_secs = now;
            win.count = 0;
        }
        if win.count >= limit {
            return false;
        }
        win.count += 1;
        true
    }
}

#[derive(Clone)]
pub struct AutomationState {
    config: Arc<AutomationConfig>,
    data: Arc<RwLock<PersistedAutomationData>>,
    cancel_flags: Arc<RwLock<BTreeMap<String, Arc<AtomicBool>>>>,
    in_flight_ids: Arc<RwLock<BTreeSet<String>>>,
    rate_limiter: Arc<Mutex<SplitRateLimiter>>,
    persist_lock: Arc<Mutex<()>>,
    last_persist_error: Arc<RwLock<Option<String>>>,
    job_tx: Arc<Mutex<Option<mpsc::Sender<String>>>>,
    worker_sem: Arc<Semaphore>,
}

impl AutomationState {
    pub fn new(config: AutomationConfig) -> Self {
        let (loaded, load_err) = if config.persist_to_disk {
            match load_store(&config.store_path) {
                Ok(d) => (d, None),
                Err(msg) => {
                    eprintln!("[automation] persistence load warning: {msg}");
                    (PersistedAutomationData::default(), Some(msg))
                }
            }
        } else {
            (PersistedAutomationData::default(), None)
        };
        let worker_sem = Arc::new(Semaphore::new(config.max_concurrency.max(1)));
        AutomationState {
            config: Arc::new(config),
            data: Arc::new(RwLock::new(loaded)),
            cancel_flags: Arc::new(RwLock::new(BTreeMap::new())),
            in_flight_ids: Arc::new(RwLock::new(BTreeSet::new())),
            rate_limiter: Arc::new(Mutex::new(SplitRateLimiter::default())),
            persist_lock: Arc::new(Mutex::new(())),
            last_persist_error: Arc::new(RwLock::new(load_err)),
            job_tx: Arc::new(Mutex::new(None)),
            worker_sem,
        }
    }

    pub fn auth_required(&self) -> bool {
        self.config.require_auth
    }

    pub fn verify_admin_token(&self, provided_token: &str) -> bool {
        let Some(ref expected) = self.config.admin_token else {
            return false;
        };
        ct_eq_bytes(expected.as_bytes(), provided_token.as_bytes())
    }

    /// Ensure the background queue dispatcher task is started (idempotent).
    pub async fn ensure_worker_started(&self, github: GitHubState) {
        let mut guard = self.job_tx.lock().await;
        if guard.is_some() {
            return;
        }
        let (tx, mut rx) = mpsc::channel::<String>(256);
        *guard = Some(tx);
        drop(guard);

        let state = self.clone();
        tokio::spawn(async move {
            while let Some(job_id) = rx.recv().await {
                // Skip if already actively executing in another task.
                {
                    let mut inflight = state.in_flight_ids.write().await;
                    if !inflight.insert(job_id.clone()) {
                        continue;
                    }
                }
                let Ok(permit) = state.worker_sem.clone().acquire_owned().await else {
                    state.in_flight_ids.write().await.remove(&job_id);
                    break;
                };
                let st = state.clone();
                let gh = github.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    execute_job(&st, &gh, &job_id).await;
                    st.in_flight_ids.write().await.remove(&job_id);
                });
            }
        });
    }

    /// Startup recovery sweep: idempotently validates and re-dispatches persisted
    /// `Pending` jobs and safely recovers interrupted `Running` jobs without
    /// duplicating execution or losing attempt counts.
    pub async fn recover_jobs_on_startup(&self, github: GitHubState) -> RecoveryReport {
        let mut report = RecoveryReport {
            requeued_pending: 0,
            recovered_running: 0,
            marked_failed: 0,
        };
        let mut to_dispatch: Vec<String> = Vec::new();
        let inflight_snapshot = self.in_flight_ids.read().await.clone();

        let (dirty, snapshot) = {
            let mut data = self.data.write().await;
            let mut modified = false;
            let now = now_secs();
            let job_ids: Vec<String> = data.jobs.keys().cloned().collect();
            for id in job_ids {
                if inflight_snapshot.contains(&id) {
                    continue;
                }
                let mut update_repo: Option<(String, JobStatus, Option<String>)> = None;
                if let Some(job) = data.jobs.get_mut(&id) {
                    match job.status {
                        JobStatus::Pending | JobStatus::Running => {
                            let valid = github::validate_repo_segment(&job.owner, "owner").is_ok()
                                && github::validate_repo_segment(&job.repo, "repo").is_ok()
                                && github::validate_branch_name(&job.branch).is_ok()
                                && github::validate_commit_sha(&job.base_sha, "base_sha").is_ok()
                                && github::validate_commit_sha(&job.target_sha, "target_sha")
                                    .is_ok();
                            if !valid {
                                job.status = JobStatus::Failed;
                                job.finished_at_secs = Some(now);
                                job.error = Some(
                                    "Job failed startup validation: invalid repository, branch, or SHA."
                                        .to_string(),
                                );
                                report.marked_failed += 1;
                                modified = true;
                                update_repo = Some((
                                    job.repo_key.clone(),
                                    JobStatus::Failed,
                                    job.error.clone(),
                                ));
                            } else if job.status == JobStatus::Running {
                                if job.attempts >= job.max_attempts.max(1) {
                                    job.status = JobStatus::Failed;
                                    job.finished_at_secs = Some(now);
                                    job.error = Some(
                                        "Interrupted by server restart after reaching retry limit."
                                            .to_string(),
                                    );
                                    report.marked_failed += 1;
                                    modified = true;
                                    update_repo = Some((
                                        job.repo_key.clone(),
                                        JobStatus::Failed,
                                        job.error.clone(),
                                    ));
                                } else {
                                    job.status = JobStatus::Pending;
                                    job.started_at_secs = None;
                                    job.error = None;
                                    report.recovered_running += 1;
                                    modified = true;
                                    to_dispatch.push(id.clone());
                                    update_repo =
                                        Some((job.repo_key.clone(), JobStatus::Pending, None));
                                }
                            } else {
                                // Eligible Pending job.
                                report.requeued_pending += 1;
                                to_dispatch.push(id.clone());
                            }
                        }
                        JobStatus::Completed | JobStatus::Failed | JobStatus::Cancelled => {}
                    }
                }
                if let Some((rk, st, err)) = update_repo
                    && let Some(mon) = data.repos.get_mut(&rk)
                    && mon.last_job_id.as_deref() == Some(id.as_str())
                {
                    mon.last_job_status = Some(st);
                    if err.is_some() {
                        mon.last_error = err;
                    }
                }
            }
            (modified, if modified { Some(data.clone()) } else { None })
        };

        if dirty && let Some(snap) = snapshot {
            let _ = self.save_snapshot(snap).await;
        }

        if !to_dispatch.is_empty() {
            self.ensure_worker_started(github).await;
            let mut flags = self.cancel_flags.write().await;
            for id in &to_dispatch {
                flags
                    .entry(id.clone())
                    .or_insert_with(|| Arc::new(AtomicBool::new(false)));
            }
            drop(flags);

            if let Some(tx) = self.job_tx.lock().await.as_ref() {
                for id in to_dispatch {
                    let _ = tx.send(id).await;
                }
            }
        }

        report
    }

    pub fn webhook_configured(&self) -> bool {
        self.config.webhook_configured()
    }

    pub fn verify_signature(&self, payload: &[u8], signature_header: &str) -> Result<bool, ()> {
        let Some(ref secret) = self.config.webhook_secret else {
            return Err(());
        };
        Ok(verify_webhook_signature(secret, payload, signature_header))
    }

    /// Check whether this source is currently blocked due to too many invalid signatures.
    pub async fn is_invalid_sig_blocked(&self, source: &str) -> bool {
        let now = now_secs();
        let mut lim = self.rate_limiter.lock().await;
        lim.check_invalid_blocked(source, self.config.invalid_sig_limit_per_min, now)
    }

    /// Record an invalid HMAC signature attempt in its isolated per-source bucket.
    pub async fn record_invalid_signature(&self, source: &str) {
        let now = now_secs();
        let mut lim = self.rate_limiter.lock().await;
        lim.record_invalid(source, now);
    }

    /// Separate rate-limit bucket for authenticated (valid-signature) deliveries.
    pub async fn allow_valid_delivery(&self) -> bool {
        let now = now_secs();
        let mut lim = self.rate_limiter.lock().await;
        lim.allow_valid(self.config.rate_limit_per_min, now)
    }

    pub async fn status_dto(&self) -> AutomationStatusDto {
        let data = self.data.read().await;
        let last_err = self.last_persist_error.read().await.clone();
        let mut pending = 0;
        let mut running = 0;
        let mut completed = 0;
        let mut failed = 0;
        let mut cancelled = 0;
        for j in data.jobs.values() {
            match j.status {
                JobStatus::Pending => pending += 1,
                JobStatus::Running => running += 1,
                JobStatus::Completed => completed += 1,
                JobStatus::Failed => failed += 1,
                JobStatus::Cancelled => cancelled += 1,
            }
        }
        AutomationStatusDto {
            webhook_configured: self.config.webhook_configured(),
            auth_required: self.config.require_auth,
            persistence_healthy: last_err.is_none(),
            persistence_error: last_err,
            monitored_repo_count: data.repos.len(),
            enabled_repo_count: data.repos.values().filter(|r| r.enabled).count(),
            pending_jobs: pending,
            running_jobs: running,
            completed_jobs: completed,
            failed_jobs: failed,
            cancelled_jobs: cancelled,
            tracked_deliveries: data.deliveries.len(),
        }
    }

    pub async fn list_repos(&self) -> Vec<MonitoredRepo> {
        let data = self.data.read().await;
        let mut out: Vec<MonitoredRepo> = data.repos.values().cloned().collect();
        out.sort_by(|a, b| a.repo_key.cmp(&b.repo_key));
        out
    }

    pub async fn connect_repo(
        &self,
        owner: String,
        repo: String,
        enabled: bool,
        monitored_branches: Vec<String>,
        connected_by: Option<String>,
    ) -> Result<MonitoredRepo, String> {
        github::validate_repo_segment(&owner, "owner").map_err(|e| format!("{e:?}"))?;
        github::validate_repo_segment(&repo, "repo").map_err(|e| format!("{e:?}"))?;
        let mut cleaned_branches = BTreeSet::new();
        for b in monitored_branches {
            let trimmed = b.trim();
            if trimmed.is_empty() {
                continue;
            }
            github::validate_branch_name(trimmed).map_err(|e| format!("{e:?}"))?;
            cleaned_branches.insert(trimmed.to_string());
        }

        let repo_key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            repo.to_ascii_lowercase()
        );
        let (entry, snapshot) = {
            let mut data = self.data.write().await;
            let entry = data
                .repos
                .entry(repo_key.clone())
                .and_modify(|existing| {
                    existing.enabled = enabled;
                    existing.monitored_branches = cleaned_branches.iter().cloned().collect();
                    if connected_by.is_some() {
                        existing.connected_by = connected_by.clone();
                    }
                })
                .or_insert_with(|| MonitoredRepo {
                    owner: owner.clone(),
                    repo: repo.clone(),
                    full_name: format!("{owner}/{repo}"),
                    repo_key: repo_key.clone(),
                    html_url: format!("https://github.com/{owner}/{repo}"),
                    enabled,
                    monitored_branches: cleaned_branches.into_iter().collect(),
                    connected_by,
                    connected_at_secs: now_secs(),
                    last_event_at_secs: None,
                    last_delivery_id: None,
                    last_analyzed_sha: None,
                    last_job_status: None,
                    last_job_id: None,
                    last_risk_score: None,
                    last_risk_category: None,
                    last_confidence_pct: None,
                    last_confidence_band: None,
                    last_error: None,
                })
                .clone();
            (entry, data.clone())
        };
        self.save_snapshot(snapshot).await?;
        Ok(entry)
    }

    pub async fn update_repo(
        &self,
        owner: &str,
        repo: &str,
        enabled: Option<bool>,
        monitored_branches: Option<Vec<String>>,
    ) -> Result<Option<MonitoredRepo>, String> {
        let repo_key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            repo.to_ascii_lowercase()
        );
        let cleaned = if let Some(branches) = monitored_branches {
            let mut set = BTreeSet::new();
            for b in branches {
                let t = b.trim();
                if t.is_empty() {
                    continue;
                }
                github::validate_branch_name(t).map_err(|e| format!("{e:?}"))?;
                set.insert(t.to_string());
            }
            Some(set.into_iter().collect::<Vec<_>>())
        } else {
            None
        };

        let (cloned, snapshot) = {
            let mut data = self.data.write().await;
            let Some(entry) = data.repos.get_mut(&repo_key) else {
                return Ok(None);
            };
            if let Some(en) = enabled {
                entry.enabled = en;
            }
            if let Some(br) = cleaned {
                entry.monitored_branches = br;
            }
            let c = entry.clone();
            (c, data.clone())
        };
        self.save_snapshot(snapshot).await?;
        Ok(Some(cloned))
    }

    pub async fn disconnect_repo(&self, owner: &str, repo: &str) -> Result<bool, String> {
        let repo_key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            repo.to_ascii_lowercase()
        );
        let (removed, snapshot) = {
            let mut data = self.data.write().await;
            let rem = data.repos.remove(&repo_key).is_some();
            (rem, if rem { Some(data.clone()) } else { None })
        };
        if let Some(snap) = snapshot {
            self.save_snapshot(snap).await?;
        }
        Ok(removed)
    }

    /// Read-only duplicate delivery check (does not consume the delivery ID).
    pub async fn is_duplicate_delivery(&self, delivery_id: &str) -> bool {
        self.data.read().await.deliveries.contains_key(delivery_id)
    }

    /// Record a delivery ID only AFTER signature, headers, and payload validated.
    pub async fn record_delivery(&self, delivery_id: &str) -> bool {
        let (inserted, snapshot) = {
            let mut data = self.data.write().await;
            if data.deliveries.contains_key(delivery_id) {
                return false;
            }
            let now = now_secs();
            data.deliveries.insert(delivery_id.to_string(), now);
            if data.deliveries.len() > MAX_STORED_DELIVERIES {
                let mut by_age: Vec<(u64, String)> = data
                    .deliveries
                    .iter()
                    .map(|(k, &ts)| (ts, k.clone()))
                    .collect();
                by_age.sort();
                let to_drop = data.deliveries.len().saturating_sub(MAX_STORED_DELIVERIES);
                for (_, k) in by_age.into_iter().take(to_drop) {
                    data.deliveries.remove(&k);
                }
            }
            (true, data.clone())
        };
        let _ = self.save_snapshot(snapshot).await;
        inserted
    }

    /// Enqueue a background analysis job, preventing duplicate Pending/Running/Completed
    /// jobs for the same `(repo_key, base_sha, target_sha)`.
    #[allow(clippy::too_many_arguments)]
    pub async fn enqueue_job(
        &self,
        github: GitHubState,
        owner: &str,
        repo: &str,
        branch: &str,
        event_type: &str,
        pr_number: Option<u64>,
        base_sha: &str,
        target_sha: &str,
        delivery_id: Option<String>,
        auto_dispatch: bool,
    ) -> Result<(AnalysisJob, bool), String> {
        github::validate_repo_segment(owner, "owner").map_err(|e| format!("{e:?}"))?;
        github::validate_repo_segment(repo, "repo").map_err(|e| format!("{e:?}"))?;
        github::validate_branch_name(branch).map_err(|e| format!("{e:?}"))?;
        github::validate_commit_sha(base_sha, "base_sha").map_err(|e| format!("{e:?}"))?;
        github::validate_commit_sha(target_sha, "target_sha").map_err(|e| format!("{e:?}"))?;

        let repo_key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            repo.to_ascii_lowercase()
        );
        let (job, job_id, snapshot) = {
            let mut data = self.data.write().await;

            // Idempotency check: prevent duplicate active/completed jobs for the exact same diff.
            if let Some(existing) = data.jobs.values().find(|j| {
                j.repo_key == repo_key
                    && j.base_sha == base_sha
                    && j.target_sha == target_sha
                    && matches!(
                        j.status,
                        JobStatus::Pending | JobStatus::Running | JobStatus::Completed
                    )
            }) {
                return Ok((existing.clone(), false));
            }

            let job_id = random_hex_id();
            let now = now_secs();
            let job = AnalysisJob {
                id: job_id.clone(),
                repo_key: repo_key.clone(),
                owner: owner.to_string(),
                repo: repo.to_string(),
                branch: branch.to_string(),
                event_type: event_type.to_string(),
                pr_number,
                base_sha: base_sha.to_string(),
                target_sha: target_sha.to_string(),
                delivery_id: delivery_id.clone(),
                status: JobStatus::Pending,
                attempts: 0,
                max_attempts: self.config.max_attempts,
                created_at_secs: now,
                started_at_secs: None,
                finished_at_secs: None,
                error: None,
                result_summary: None,
            };
            data.jobs.insert(job_id.clone(), job.clone());

            if let Some(mon) = data.repos.get_mut(&repo_key) {
                mon.last_event_at_secs = Some(now);
                if delivery_id.is_some() {
                    mon.last_delivery_id = delivery_id;
                }
                mon.last_job_id = Some(job_id.clone());
                mon.last_job_status = Some(JobStatus::Pending);
            }

            if data.jobs.len() > MAX_STORED_JOBS {
                let mut by_age: Vec<(u64, String)> = data
                    .jobs
                    .iter()
                    .filter(|(_, j)| !matches!(j.status, JobStatus::Pending | JobStatus::Running))
                    .map(|(k, j)| (j.created_at_secs, k.clone()))
                    .collect();
                by_age.sort();
                let to_drop = data.jobs.len().saturating_sub(MAX_STORED_JOBS);
                for (_, k) in by_age.into_iter().take(to_drop) {
                    data.jobs.remove(&k);
                }
            }
            (job, job_id, data.clone())
        };

        // Persist outside the RwLock write guard so disk I/O never blocks readers.
        self.save_snapshot(snapshot).await?;

        self.cancel_flags
            .write()
            .await
            .insert(job_id.clone(), Arc::new(AtomicBool::new(false)));

        if auto_dispatch {
            self.ensure_worker_started(github).await;
            if let Some(tx) = self.job_tx.lock().await.as_ref() {
                let _ = tx.send(job_id).await;
            }
        }

        Ok((job, true))
    }

    pub async fn get_repo(&self, owner: &str, repo: &str) -> Option<MonitoredRepo> {
        let key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            repo.to_ascii_lowercase()
        );
        self.data.read().await.repos.get(&key).cloned()
    }

    pub async fn list_jobs(
        &self,
        repo_filter: Option<&str>,
        status_filter: Option<JobStatus>,
    ) -> Vec<AnalysisJob> {
        let key_filter = repo_filter.map(|s| s.to_ascii_lowercase());
        let data = self.data.read().await;
        let mut out: Vec<AnalysisJob> = data
            .jobs
            .values()
            .filter(|j| {
                if let Some(ref kf) = key_filter
                    && j.repo_key != *kf
                {
                    return false;
                }
                if let Some(sf) = status_filter
                    && j.status != sf
                {
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            b.created_at_secs
                .cmp(&a.created_at_secs)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub async fn get_job(&self, id: &str) -> Option<AnalysisJob> {
        self.data.read().await.jobs.get(id).cloned()
    }

    pub async fn cancel_job(&self, id: &str) -> Result<Option<AnalysisJob>, String> {
        if let Some(flag) = self.cancel_flags.read().await.get(id) {
            flag.store(true, Ordering::SeqCst);
        }
        let (cloned, snapshot) = {
            let mut data = self.data.write().await;
            let (cloned, repo_key, changed) = {
                let Some(job) = data.jobs.get_mut(id) else {
                    return Ok(None);
                };
                if matches!(job.status, JobStatus::Pending | JobStatus::Running) {
                    job.status = JobStatus::Cancelled;
                    job.finished_at_secs = Some(now_secs());
                    job.error = Some("Cancelled by user.".to_string());
                    (job.clone(), job.repo_key.clone(), true)
                } else {
                    (job.clone(), job.repo_key.clone(), false)
                }
            };
            let snap = if changed {
                if let Some(mon) = data.repos.get_mut(&repo_key)
                    && mon.last_job_id.as_deref() == Some(id)
                {
                    mon.last_job_status = Some(JobStatus::Cancelled);
                }
                Some(data.clone())
            } else {
                None
            };
            (cloned, snap)
        };
        if let Some(snap) = snapshot {
            self.save_snapshot(snap).await?;
        }
        Ok(Some(cloned))
    }

    pub async fn retry_job(
        &self,
        github: GitHubState,
        id: &str,
    ) -> Result<Option<AnalysisJob>, String> {
        let (cloned, snapshot) = {
            let mut data = self.data.write().await;
            let (cloned, repo_key, requeued) = {
                let Some(job) = data.jobs.get_mut(id) else {
                    return Ok(None);
                };
                if !matches!(job.status, JobStatus::Failed | JobStatus::Cancelled) {
                    (job.clone(), job.repo_key.clone(), false)
                } else {
                    job.status = JobStatus::Pending;
                    job.error = None;
                    job.started_at_secs = None;
                    job.finished_at_secs = None;
                    (job.clone(), job.repo_key.clone(), true)
                }
            };
            if !requeued {
                return Ok(Some(cloned));
            }
            if let Some(mon) = data.repos.get_mut(&repo_key) {
                mon.last_job_id = Some(id.to_string());
                mon.last_job_status = Some(JobStatus::Pending);
            }
            (cloned, data.clone())
        };

        self.save_snapshot(snapshot).await?;

        self.cancel_flags
            .write()
            .await
            .insert(id.to_string(), Arc::new(AtomicBool::new(false)));
        self.ensure_worker_started(github).await;
        if let Some(tx) = self.job_tx.lock().await.as_ref() {
            let _ = tx.send(id.to_string()).await;
        }
        Ok(Some(cloned))
    }

    pub fn branch_matches(repo: &MonitoredRepo, branch: &str) -> bool {
        if repo.monitored_branches.is_empty() {
            return true;
        }
        repo.monitored_branches.iter().any(|b| b == branch)
    }

    /// Persist a cloned snapshot **outside** the `RwLock` write guard,
    /// serialized by `persist_lock` so writes never race or lose updates.
    async fn save_snapshot(&self, snapshot: PersistedAutomationData) -> Result<(), String> {
        if !self.config.persist_to_disk {
            return Ok(());
        }
        let _guard = self.persist_lock.lock().await;
        let path = self.config.store_path.clone();
        let res = tokio::task::spawn_blocking(move || atomic_write_store(&path, &snapshot))
            .await
            .map_err(|e| format!("Persistence task join error: {e}"))
            .and_then(|r| r);

        match &res {
            Ok(()) => {
                *self.last_persist_error.write().await = None;
            }
            Err(msg) => {
                eprintln!("[automation] persistence write error: {msg}");
                *self.last_persist_error.write().await = Some(msg.clone());
            }
        }
        res
    }
}

fn atomic_write_store(path: &Path, data: &PersistedAutomationData) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create store directory: {e}"))?;
    }
    let json =
        serde_json::to_vec_pretty(data).map_err(|e| format!("Failed to serialize store: {e}"))?;
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.{seq}.tmp"));

    let write_res = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&json)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("Failed to write temp store file: {e}"));
    }

    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            // On Windows, rename over an existing file can fail if briefly read-locked.
            if path.exists() {
                let _ = std::fs::remove_file(path);
                if std::fs::rename(&tmp, path).is_ok() {
                    return Ok(());
                }
            }
            let _ = std::fs::remove_file(&tmp);
            Err(format!(
                "Failed to atomically replace store file: {first_err}"
            ))
        }
    }
}

fn load_store(path: &Path) -> Result<PersistedAutomationData, String> {
    if !path.exists() {
        return Ok(PersistedAutomationData::default());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Failed to read store file: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Failed to parse store JSON: {e}"))
}

// ---------------------------------------------------------------------------
// Webhook payload parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedWebhookEvent {
    Ping,
    Ignored {
        reason: String,
    },
    Analyze {
        owner: String,
        repo: String,
        branch: String,
        event_type: String,
        pr_number: Option<u64>,
        base_sha: String,
        target_sha: String,
    },
}

#[derive(Debug, Deserialize)]
struct WebhookRepository {
    name: Option<String>,
    owner: Option<WebhookOwner>,
    full_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WebhookOwner {
    login: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PushPayload {
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    before: Option<String>,
    after: Option<String>,
    #[serde(default)]
    deleted: bool,
    repository: Option<WebhookRepository>,
}

#[derive(Debug, Deserialize)]
struct PullRequestPayload {
    action: Option<String>,
    number: Option<u64>,
    repository: Option<WebhookRepository>,
    pull_request: Option<WebhookPr>,
}

#[derive(Debug, Deserialize)]
struct WebhookPr {
    base: Option<WebhookPrRef>,
    head: Option<WebhookPrRef>,
}

#[derive(Debug, Deserialize)]
struct WebhookPrRef {
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    sha: Option<String>,
}

fn extract_owner_repo(r: &WebhookRepository) -> Result<(String, String), String> {
    if let Some(ref full) = r.full_name
        && let Some((o, n)) = full.split_once('/')
    {
        github::validate_repo_segment(o, "owner").map_err(|_| "Invalid repository owner.")?;
        github::validate_repo_segment(n, "repo").map_err(|_| "Invalid repository name.")?;
        return Ok((o.to_string(), n.to_string()));
    }
    let owner = r
        .owner
        .as_ref()
        .and_then(|o| o.login.as_deref().or(o.name.as_deref()))
        .ok_or_else(|| "Missing repository owner.".to_string())?;
    let name = r
        .name
        .as_deref()
        .ok_or_else(|| "Missing repository name.".to_string())?;
    github::validate_repo_segment(owner, "owner").map_err(|_| "Invalid repository owner.")?;
    github::validate_repo_segment(name, "repo").map_err(|_| "Invalid repository name.")?;
    Ok((owner.to_string(), name.to_string()))
}

pub fn parse_webhook_event(event: &str, payload: &[u8]) -> Result<ParsedWebhookEvent, String> {
    match event {
        "ping" => Ok(ParsedWebhookEvent::Ping),
        "push" => {
            let p: PushPayload = serde_json::from_slice(payload)
                .map_err(|_| "Invalid push webhook JSON payload.".to_string())?;
            if p.deleted {
                return Ok(ParsedWebhookEvent::Ignored {
                    reason: "Branch deletion event ignored.".to_string(),
                });
            }
            let repo = p
                .repository
                .as_ref()
                .ok_or_else(|| "Missing repository metadata.".to_string())?;
            let (owner, name) = extract_owner_repo(repo)?;
            let git_ref = p.git_ref.as_deref().unwrap_or_default();
            let Some(branch) = git_ref.strip_prefix("refs/heads/") else {
                return Ok(ParsedWebhookEvent::Ignored {
                    reason: "Non-branch ref push ignored.".to_string(),
                });
            };
            github::validate_branch_name(branch).map_err(|_| "Invalid branch name.")?;
            let before = p.before.unwrap_or_default();
            let after = p.after.unwrap_or_default();
            if before == ZERO_SHA || after == ZERO_SHA || before.is_empty() || after.is_empty() {
                return Ok(ParsedWebhookEvent::Ignored {
                    reason: "Initial branch creation or deletion SHA ignored.".to_string(),
                });
            }
            github::validate_commit_sha(&before, "before")
                .map_err(|_| "Invalid before commit SHA.")?;
            github::validate_commit_sha(&after, "after")
                .map_err(|_| "Invalid after commit SHA.")?;
            Ok(ParsedWebhookEvent::Analyze {
                owner,
                repo: name,
                branch: branch.to_string(),
                event_type: "push".to_string(),
                pr_number: None,
                base_sha: before,
                target_sha: after,
            })
        }
        "pull_request" => {
            let p: PullRequestPayload = serde_json::from_slice(payload)
                .map_err(|_| "Invalid pull_request webhook JSON payload.".to_string())?;
            let action = p.action.as_deref().unwrap_or_default();
            if !matches!(action, "opened" | "synchronize" | "reopened") {
                return Ok(ParsedWebhookEvent::Ignored {
                    reason: format!("pull_request action '{action}' ignored."),
                });
            }
            let repo = p
                .repository
                .as_ref()
                .ok_or_else(|| "Missing repository metadata.".to_string())?;
            let (owner, name) = extract_owner_repo(repo)?;
            let pr = p
                .pull_request
                .as_ref()
                .ok_or_else(|| "Missing pull_request payload.".to_string())?;
            let base = pr
                .base
                .as_ref()
                .ok_or_else(|| "Missing pull_request.base.".to_string())?;
            let head = pr
                .head
                .as_ref()
                .ok_or_else(|| "Missing pull_request.head.".to_string())?;
            let branch = base
                .git_ref
                .as_deref()
                .ok_or_else(|| "Missing pull_request.base.ref.".to_string())?;
            github::validate_branch_name(branch).map_err(|_| "Invalid PR base branch.")?;
            let base_sha = base
                .sha
                .as_deref()
                .ok_or_else(|| "Missing pull_request.base.sha.".to_string())?;
            let head_sha = head
                .sha
                .as_deref()
                .ok_or_else(|| "Missing pull_request.head.sha.".to_string())?;
            github::validate_commit_sha(base_sha, "base_sha")
                .map_err(|_| "Invalid PR base SHA.")?;
            github::validate_commit_sha(head_sha, "head_sha")
                .map_err(|_| "Invalid PR head SHA.")?;
            Ok(ParsedWebhookEvent::Analyze {
                owner,
                repo: name,
                branch: branch.to_string(),
                event_type: format!("pull_request.{action}"),
                pr_number: p.number,
                base_sha: base_sha.to_string(),
                target_sha: head_sha.to_string(),
            })
        }
        other => Ok(ParsedWebhookEvent::Ignored {
            reason: format!("Unsupported event '{other}' ignored."),
        }),
    }
}

// ---------------------------------------------------------------------------
// Background worker execution (retry with backoff, safe cancellation)
// ---------------------------------------------------------------------------

async fn execute_job(state: &AutomationState, github: &GitHubState, job_id: &str) {
    let (job_opt, start_snap) = {
        let mut data = state.data.write().await;
        let (cloned, repo_key) = {
            let Some(job) = data.jobs.get_mut(job_id) else {
                return;
            };
            if job.status == JobStatus::Cancelled {
                return;
            }
            job.status = JobStatus::Running;
            job.started_at_secs = Some(now_secs());
            (job.clone(), job.repo_key.clone())
        };
        if let Some(mon) = data.repos.get_mut(&repo_key)
            && mon.last_job_id.as_deref() == Some(job_id)
        {
            mon.last_job_status = Some(JobStatus::Running);
        }
        (Some(cloned), data.clone())
    };
    let _ = state.save_snapshot(start_snap).await;

    let Some(job) = job_opt else {
        return;
    };

    let cancel_flag = state
        .cancel_flags
        .read()
        .await
        .get(job_id)
        .cloned()
        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));

    let max_attempts = job.max_attempts.max(1);
    let start_attempt = job.attempts.saturating_add(1).max(1);
    let mut last_error: Option<String> = None;

    for attempt in start_attempt..=max_attempts {
        if cancel_flag.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut data = state.data.write().await;
            if let Some(j) = data.jobs.get_mut(job_id) {
                j.attempts = attempt;
            }
        }

        let gh = github.clone();
        let owner = job.owner.clone();
        let repo = job.repo.clone();
        let branch = job.branch.clone();
        let base_sha = job.base_sha.clone();
        let target_sha = job.target_sha.clone();

        let outcome =
            tokio::task::spawn_blocking(move || -> Result<JobResultSummary, (bool, String)> {
                let repo_path = gh
                    .fetch_bare_snapshot(&owner, &repo, &branch, &base_sha, &target_sha, None)
                    .map_err(|e| {
                        let retryable =
                            matches!(e, GitHubError::Upstream(_) | GitHubError::RateLimited(_));
                        (retryable, format!("{e:?}"))
                    })?;

                let req = AnalyzeRequest {
                    repo_path,
                    base_ref: base_sha,
                    target_ref: target_sha,
                    include_graph: true,
                    include_risk: true,
                };
                let report = pipeline::analyze(&req).map_err(|e| (false, e.to_string()))?;
                Ok(summarize_report(&report))
            })
            .await;

        if cancel_flag.load(Ordering::SeqCst) {
            return;
        }

        match outcome {
            Ok(Ok(summary)) => {
                let now = now_secs();
                let snap = {
                    let mut data = state.data.write().await;
                    if let Some(j) = data.jobs.get_mut(job_id) {
                        if j.status == JobStatus::Cancelled {
                            return;
                        }
                        j.status = JobStatus::Completed;
                        j.finished_at_secs = Some(now);
                        j.error = None;
                        j.result_summary = Some(summary.clone());
                        let repo_key = j.repo_key.clone();
                        let target_sha = j.target_sha.clone();
                        if let Some(mon) = data.repos.get_mut(&repo_key) {
                            mon.last_analyzed_sha = Some(target_sha);
                            mon.last_job_id = Some(job_id.to_string());
                            mon.last_job_status = Some(JobStatus::Completed);
                            mon.last_risk_score = summary.risk_v2_score.or(summary.risk_v1_score);
                            mon.last_risk_category = Some(summary.risk_v2_category.clone());
                            mon.last_confidence_pct = summary.confidence_pct;
                            mon.last_confidence_band = Some(summary.confidence_band.clone());
                            mon.last_error = None;
                        }
                    }
                    data.clone()
                };
                let _ = state.save_snapshot(snap).await;
                return;
            }
            Ok(Err((retryable, msg))) => {
                last_error = Some(msg);
                if !retryable || attempt == max_attempts {
                    break;
                }
                let delay_ms = 250u64.saturating_mul(1u64 << (attempt - 1));
                let _ = tokio::task::spawn_blocking(move || {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                })
                .await;
            }
            Err(join_err) => {
                last_error = Some(format!("Analysis worker task failed: {join_err}"));
                break;
            }
        }
    }

    let err_msg = last_error.unwrap_or_else(|| "Analysis job failed.".to_string());
    let now = now_secs();
    let snap = {
        let mut data = state.data.write().await;
        if let Some(j) = data.jobs.get_mut(job_id) {
            if j.status == JobStatus::Cancelled {
                return;
            }
            j.status = JobStatus::Failed;
            j.finished_at_secs = Some(now);
            j.error = Some(err_msg.clone());
            let repo_key = j.repo_key.clone();
            if let Some(mon) = data.repos.get_mut(&repo_key)
                && mon.last_job_id.as_deref() == Some(job_id)
            {
                mon.last_job_status = Some(JobStatus::Failed);
                mon.last_error = Some(err_msg);
            }
        }
        data.clone()
    };
    let _ = state.save_snapshot(snap).await;
}

fn summarize_report(report: &pipeline::AnalysisReport) -> JobResultSummary {
    let (direct, indirect, rm) = match report.phase2.as_ref() {
        Some(p2) => {
            let mut d = 0usize;
            let mut i = 0usize;
            for imp in &p2.impact_result.impacted {
                if imp.path_to_changed.len() == 1 {
                    d += 1;
                } else if imp.path_to_changed.len() > 1 {
                    i += 1;
                }
            }
            (d, i, p2.resolution_metrics)
        }
        None => (
            0,
            0,
            pipeline::ResolutionMetrics {
                total_call_sites: 0,
                resolved_call_sites: 0,
                ambiguous_call_sites: 0,
                unsupported_call_sites: 0,
                unresolved_call_sites: 0,
                external_call_sites: 0,
                internal_unresolved_call_sites: 0,
                resolution_ratio_pct: None,
            },
        ),
    };

    let syntax_files: BTreeSet<&str> = report
        .coverage
        .diagnostics
        .iter()
        .filter(|d| {
            matches!(
                d.category.as_str(),
                "SyntaxError" | "ParseError" | "UnreadableFile"
            )
        })
        .map(|d| d.file.as_str())
        .collect();

    let (v1_score, v1_level, v2_score, v2_cat, guardrail, conf_pct, conf_band, summary) =
        match report.phase3.as_ref() {
            Some(p3) => {
                let (v2s, v2c, g, cp, cb, se) = match p3.intelligence.as_ref() {
                    Some(intel) => (
                        intel.score,
                        intel.category.as_str().to_string(),
                        intel.guardrail_applied.clone(),
                        Some(intel.confidence.score_pct),
                        intel.confidence.band.as_str().to_string(),
                        intel.summary_explanation.clone(),
                    ),
                    None => (
                        None,
                        "UNKNOWN".to_string(),
                        None,
                        None,
                        "NONE".to_string(),
                        String::new(),
                    ),
                };
                (
                    p3.assessment.score,
                    format!("{:?}", p3.assessment.level),
                    v2s,
                    v2c,
                    g,
                    cp,
                    cb,
                    se,
                )
            }
            None => (
                None,
                "Unknown".to_string(),
                None,
                "UNKNOWN".to_string(),
                None,
                None,
                "NONE".to_string(),
                String::new(),
            ),
        };

    JobResultSummary {
        risk_v1_score: v1_score,
        risk_v1_level: v1_level,
        risk_v2_score: v2_score,
        risk_v2_category: v2_cat,
        guardrail_applied: guardrail,
        confidence_pct: conf_pct,
        confidence_band: conf_band,
        changed_files: report.files.len(),
        changed_functions: report.total_changed_functions,
        direct_impacted: direct,
        indirect_impacted: indirect,
        resolved_call_sites: rm.resolved_call_sites,
        internal_unresolved_call_sites: rm.internal_unresolved_call_sites,
        unsupported_call_sites: rm.unsupported_call_sites,
        external_call_sites: rm.external_call_sites,
        unsupported_files: report.coverage.unsupported_file_count,
        syntax_error_files: syntax_files.len(),
        summary_explanation: summary,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_hex_id() -> String {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        let mut hasher = Sha256::new();
        hasher.update(now_secs().to_be_bytes());
        let fallback = hasher.finalize();
        buf.copy_from_slice(&fallback[..16]);
    }
    hex_encode(&buf)
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4231_hmac_sha256_vectors_1_2_and_3() {
        // Test Case 1: 20 bytes of 0x0b, "Hi There"
        let key1 = [0x0bu8; 20];
        assert_eq!(
            hex_encode(&hmac_sha256(&key1, b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test Case 2: "Jefe", "what do ya want for nothing?"
        assert_eq!(
            hex_encode(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test Case 3: long key > 64 bytes (131 bytes of 0xaa)
        let key3 = [0xaau8; 131];
        assert_eq!(
            hex_encode(&hmac_sha256(
                &key3,
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn verify_signature_accepts_valid_and_rejects_tampered_or_malformed() {
        let secret = "super-secret-webhook-key";
        let payload = br#"{"action":"opened"}"#;
        let valid = format_webhook_signature(secret, payload);
        assert!(verify_webhook_signature(secret, payload, &valid));
        assert!(!verify_webhook_signature(
            secret,
            br#"{"action":"closed"}"#,
            &valid
        ));
        assert!(!verify_webhook_signature("wrong-secret", payload, &valid));
        assert!(!verify_webhook_signature(secret, payload, "sha1=deadbeef"));
        assert!(!verify_webhook_signature(secret, payload, "sha256=nothex"));
        assert!(!verify_webhook_signature(secret, payload, ""));
    }

    #[tokio::test]
    async fn split_rate_limiter_isolates_bad_signatures_from_valid_deliveries() {
        let st = AutomationState::new(
            AutomationConfig::for_testing(Some("sec".into()), None).with_rate_limits(2, 2),
        );
        assert!(!st.is_invalid_sig_blocked("1.2.3.4").await);
        st.record_invalid_signature("1.2.3.4").await;
        st.record_invalid_signature("1.2.3.4").await;
        assert!(st.is_invalid_sig_blocked("1.2.3.4").await);
        // Different source & valid delivery bucket remain unaffected.
        assert!(!st.is_invalid_sig_blocked("5.6.7.8").await);
        assert!(st.allow_valid_delivery().await);
        assert!(st.allow_valid_delivery().await);
        assert!(!st.allow_valid_delivery().await);
    }

    #[tokio::test]
    async fn startup_recovery_handles_running_invalid_and_retry_exhausted_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("recovery.json");
        let base = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let head = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

        let mut initial = PersistedAutomationData::default();
        // 1. Interrupted Running job with attempts < max_attempts -> reset to Pending.
        initial.jobs.insert(
            "run-ok".into(),
            AnalysisJob {
                id: "run-ok".into(),
                repo_key: "octo/demo".into(),
                owner: "octo".into(),
                repo: "demo".into(),
                branch: "main".into(),
                event_type: "push".into(),
                pr_number: None,
                base_sha: base.into(),
                target_sha: head.into(),
                delivery_id: None,
                status: JobStatus::Running,
                attempts: 1,
                max_attempts: 3,
                created_at_secs: 1,
                started_at_secs: Some(2),
                finished_at_secs: None,
                error: None,
                result_summary: None,
            },
        );
        // 2. Interrupted Running job at max_attempts -> Failed.
        initial.jobs.insert(
            "run-max".into(),
            AnalysisJob {
                id: "run-max".into(),
                repo_key: "octo/demo".into(),
                owner: "octo".into(),
                repo: "demo".into(),
                branch: "main".into(),
                event_type: "push".into(),
                pr_number: None,
                base_sha: base.into(),
                target_sha: head.into(),
                delivery_id: None,
                status: JobStatus::Running,
                attempts: 3,
                max_attempts: 3,
                created_at_secs: 1,
                started_at_secs: Some(2),
                finished_at_secs: None,
                error: None,
                result_summary: None,
            },
        );
        // 3. Invalid SHA Pending job -> Failed permanently.
        initial.jobs.insert(
            "bad-sha".into(),
            AnalysisJob {
                id: "bad-sha".into(),
                repo_key: "octo/demo".into(),
                owner: "octo".into(),
                repo: "demo".into(),
                branch: "main".into(),
                event_type: "push".into(),
                pr_number: None,
                base_sha: "not-a-sha".into(),
                target_sha: head.into(),
                delivery_id: None,
                status: JobStatus::Pending,
                attempts: 0,
                max_attempts: 3,
                created_at_secs: 1,
                started_at_secs: None,
                finished_at_secs: None,
                error: None,
                result_summary: None,
            },
        );
        atomic_write_store(&store, &initial).unwrap();

        let st = AutomationState::new(AutomationConfig::for_testing(Some("s".into()), Some(store)));
        let gh = GitHubState::default();
        let rec = st.recover_jobs_on_startup(gh).await;
        assert_eq!(rec.recovered_running, 1);
        assert_eq!(rec.marked_failed, 2);

        let j_max = st.get_job("run-max").await.unwrap();
        assert_eq!(j_max.status, JobStatus::Failed);
        assert!(j_max.error.unwrap().contains("retry limit"));

        let j_bad = st.get_job("bad-sha").await.unwrap();
        assert_eq!(j_bad.status, JobStatus::Failed);
        assert!(j_bad.error.unwrap().contains("validation"));
    }

    #[tokio::test]
    async fn persistence_failure_is_reported_not_silently_dropped() {
        let dir = tempfile::tempdir().unwrap();
        // Use a directory path as store_path so atomic rename fails honestly.
        let bad_store = dir.path().to_path_buf();
        let st = AutomationState::new(AutomationConfig::for_testing(
            Some("sec".into()),
            Some(bad_store),
        ));
        let res = st
            .connect_repo("octo".into(), "demo".into(), true, vec![], None)
            .await;
        assert!(res.is_err(), "expected persistence error to propagate");
        let status = st.status_dto().await;
        assert!(!status.persistence_healthy);
        assert!(status.persistence_error.is_some());
    }
}
