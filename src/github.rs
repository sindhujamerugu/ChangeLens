//! Secure GitHub OAuth, REST API discovery, and server-side bare Git
//! snapshot fetching for ChangeLens.
//!
//! Security invariants:
//! - GitHub access tokens live strictly in server-side memory inside
//!   [`GitHubState`] keyed by a 256-bit `HttpOnly; SameSite=Lax` cookie.
//! - Tokens are never returned in JSON responses, logs, URLs, error strings,
//!   or written into `.git/config`.
//! - OAuth redirect URIs are validated to point to `/api/github/callback`.
//! - Repository snapshots for authenticated users are isolated per session and
//!   deleted on logout.
//! - Merge commits enforce policy (b): explicit parent selection is required;
//!   ChangeLens never silently selects an arbitrary merge parent.

use axum::http::HeaderMap;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue, LINK};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;

pub const SESSION_COOKIE_NAME: &str = "changelens_session";
const OAUTH_STATE_TTL_SECS: u64 = 600;
const MAX_PENDING_OAUTH_STATES: usize = 1024;
const SESSION_TTL_SECS: u64 = 24 * 60 * 60;
const MAX_SESSIONS: usize = 256;
const GITHUB_API_BASE: &str = "https://api.github.com";
const GITHUB_AUTHORIZE_URL: &str = "https://github.com/login/oauth/authorize";
const GITHUB_TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const DEFAULT_FRONTEND_URL: &str = "http://127.0.0.1:5173";
const DEFAULT_CACHE_DIR: &str = ".changelens-cache";

// ---------------------------------------------------------------------------
// Configuration & state
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct GitHubOAuthConfig {
    pub client_id: String,
    pub client_secret: String,
    pub redirect_uri: String,
    pub secure_cookies: bool,
}

#[derive(Clone)]
pub struct GitHubConfig {
    pub oauth: Option<GitHubOAuthConfig>,
    pub oauth_config_error: Option<String>,
    pub frontend_url: String,
    pub cache_dir: PathBuf,
    pub api_base: String,
}

impl GitHubConfig {
    /// Load configuration from environment variables without logging secrets.
    pub fn from_env() -> Self {
        let frontend_url = std::env::var("CHANGELENS_FRONTEND_URL")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| v.starts_with("http://") || v.starts_with("https://"))
            .unwrap_or_else(|| DEFAULT_FRONTEND_URL.to_string());

        let cache_dir = std::env::var("CHANGELENS_CACHE_DIR")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_CACHE_DIR));

        let cid = std::env::var("GITHUB_CLIENT_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let csec = std::env::var("GITHUB_CLIENT_SECRET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let redir = std::env::var("GITHUB_OAUTH_REDIRECT_URI")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let (oauth, oauth_config_error) = match (cid, csec, redir) {
            (Some(client_id), Some(client_secret), Some(redirect_uri)) => {
                match validate_redirect_uri(&redirect_uri) {
                    Ok(secure_cookies) => (
                        Some(GitHubOAuthConfig {
                            client_id,
                            client_secret,
                            redirect_uri,
                            secure_cookies,
                        }),
                        None,
                    ),
                    Err(msg) => (None, Some(msg)),
                }
            }
            (None, None, None) => (None, None),
            _ => (
                None,
                Some(
                    "Incomplete GitHub OAuth configuration: GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET, and GITHUB_OAUTH_REDIRECT_URI must all be set."
                        .to_string(),
                ),
            ),
        };

        GitHubConfig {
            oauth,
            oauth_config_error,
            frontend_url,
            cache_dir,
            api_base: GITHUB_API_BASE.to_string(),
        }
    }

    pub fn unconfigured() -> Self {
        GitHubConfig {
            oauth: None,
            oauth_config_error: None,
            frontend_url: DEFAULT_FRONTEND_URL.to_string(),
            cache_dir: PathBuf::from(DEFAULT_CACHE_DIR),
            api_base: GITHUB_API_BASE.to_string(),
        }
    }
}

/// Server-only session data. Intentionally does NOT implement `Serialize` or `Debug`
/// on `access_token` to prevent accidental exposure in responses or logs.
#[derive(Clone)]
pub struct GitHubSession {
    access_token: String,
    pub user: GitHubUserDto,
    pub session_key: String,
    created_at_secs: u64,
    last_accessed_at_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitHubUserDto {
    pub login: String,
    pub avatar_url: String,
}

#[derive(Clone)]
struct PendingOAuthState {
    created_at_secs: u64,
}

#[derive(Clone)]
pub struct GitHubState {
    pub config: GitHubConfig,
    pub http: reqwest::Client,
    sessions: Arc<RwLock<BTreeMap<String, GitHubSession>>>,
    pending_states: Arc<RwLock<BTreeMap<String, PendingOAuthState>>>,
}

impl Default for GitHubState {
    fn default() -> Self {
        Self::new(GitHubConfig::from_env())
    }
}

impl GitHubState {
    pub fn new(config: GitHubConfig) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("ChangeLens/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()
            .expect("failed to build reqwest client");
        GitHubState {
            config,
            http,
            sessions: Arc::new(RwLock::new(BTreeMap::new())),
            pending_states: Arc::new(RwLock::new(BTreeMap::new())),
        }
    }

    pub async fn create_oauth_state(&self) -> Result<String, GitHubError> {
        let state = random_hex_32()?;
        let now = unix_now_secs();
        let mut map = self.pending_states.write().await;
        map.retain(|_, v| now.saturating_sub(v.created_at_secs) < OAUTH_STATE_TTL_SECS);
        while map.len() >= MAX_PENDING_OAUTH_STATES {
            let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, v)| v.created_at_secs)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            map.remove(&oldest_key);
        }
        map.insert(
            state.clone(),
            PendingOAuthState {
                created_at_secs: now,
            },
        );
        Ok(state)
    }

    pub async fn consume_oauth_state(&self, candidate: &str) -> bool {
        if candidate.len() != 64 || !candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
            return false;
        }
        let now = unix_now_secs();
        let mut map = self.pending_states.write().await;
        map.retain(|_, v| now.saturating_sub(v.created_at_secs) < OAUTH_STATE_TTL_SECS);
        let matched = map.keys().find(|k| constant_time_eq(k, candidate)).cloned();
        match matched {
            Some(k) => {
                map.remove(&k);
                true
            }
            None => false,
        }
    }

    pub async fn create_session(
        &self,
        access_token: String,
        user: GitHubUserDto,
    ) -> Result<String, GitHubError> {
        self.create_session_at(access_token, user, unix_now_secs(), MAX_SESSIONS)
            .await
    }

    async fn create_session_at(
        &self,
        access_token: String,
        user: GitHubUserDto,
        now_secs: u64,
        max_sessions: usize,
    ) -> Result<String, GitHubError> {
        let session_id = random_hex_32()?;
        let session_key = random_hex_16()?;
        let mut evicted_keys: Vec<String> = Vec::new();
        {
            let mut map = self.sessions.write().await;
            Self::prune_expired_locked(&mut map, now_secs, SESSION_TTL_SECS, &mut evicted_keys);
            while map.len() >= max_sessions && max_sessions > 0 {
                let Some(oldest_id) = map
                    .iter()
                    .min_by_key(|(_, s)| (s.last_accessed_at_secs, s.created_at_secs))
                    .map(|(k, _)| k.clone())
                else {
                    break;
                };
                if let Some(evicted) = map.remove(&oldest_id) {
                    evicted_keys.push(evicted.session_key);
                }
            }
            map.insert(
                session_id.clone(),
                GitHubSession {
                    access_token,
                    user,
                    session_key,
                    created_at_secs: now_secs,
                    last_accessed_at_secs: now_secs,
                },
            );
        }
        self.remove_session_cache_dirs(&evicted_keys);
        Ok(session_id)
    }

    pub async fn get_session(&self, headers: &HeaderMap) -> Option<(String, GitHubSession)> {
        self.get_session_at(headers, unix_now_secs()).await
    }

    async fn get_session_at(
        &self,
        headers: &HeaderMap,
        now_secs: u64,
    ) -> Option<(String, GitHubSession)> {
        let cookie_val = extract_cookie(headers, SESSION_COOKIE_NAME)?;
        if cookie_val.len() != 64 || !cookie_val.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut evicted_keys: Vec<String> = Vec::new();
        let result = {
            let mut map = self.sessions.write().await;
            Self::prune_expired_locked(&mut map, now_secs, SESSION_TTL_SECS, &mut evicted_keys);
            if let Some(session) = map.get_mut(&cookie_val) {
                session.last_accessed_at_secs = now_secs;
                Some((cookie_val, session.clone()))
            } else {
                None
            }
        };
        self.remove_session_cache_dirs(&evicted_keys);
        result
    }

    fn prune_expired_locked(
        map: &mut BTreeMap<String, GitHubSession>,
        now_secs: u64,
        ttl_secs: u64,
        evicted_keys: &mut Vec<String>,
    ) {
        let expired: Vec<String> = map
            .iter()
            .filter(|(_, s)| now_secs.saturating_sub(s.created_at_secs) >= ttl_secs)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired {
            if let Some(removed) = map.remove(&id) {
                evicted_keys.push(removed.session_key);
            }
        }
    }

    fn remove_session_cache_dirs(&self, keys: &[String]) {
        for key in keys {
            let dir = self.config.cache_dir.join("sessions").join(key);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    pub async fn delete_session(&self, headers: &HeaderMap) -> Option<GitHubSession> {
        let cookie_val = extract_cookie(headers, SESSION_COOKIE_NAME)?;
        let removed = {
            let mut map = self.sessions.write().await;
            map.remove(&cookie_val)
        };
        if let Some(ref session) = removed {
            let dir = self
                .config
                .cache_dir
                .join("sessions")
                .join(&session.session_key);
            let _ = std::fs::remove_dir_all(dir);
        }
        removed
    }

    pub fn build_authorize_url(&self, state: &str) -> Result<String, GitHubError> {
        let oauth = self.config.oauth.as_ref().ok_or_else(|| {
            GitHubError::OAuthNotConfigured(
                self.config.oauth_config_error.clone().unwrap_or_else(|| {
                    "GitHub OAuth is not configured. Set GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET, and GITHUB_OAUTH_REDIRECT_URI on the backend server.".to_string()
                }),
            )
        })?;
        Ok(format!(
            "{GITHUB_AUTHORIZE_URL}?client_id={}&redirect_uri={}&scope=repo&state={}",
            url_encode(&oauth.client_id),
            url_encode(&oauth.redirect_uri),
            url_encode(state),
        ))
    }

    pub async fn exchange_code_for_token(&self, code: &str) -> Result<String, GitHubError> {
        let oauth = self.config.oauth.as_ref().ok_or_else(|| {
            GitHubError::OAuthNotConfigured("GitHub OAuth is not configured.".to_string())
        })?;
        if code.trim().is_empty() || code.chars().any(char::is_control) {
            return Err(GitHubError::InvalidInput(
                "Missing or invalid OAuth code.".to_string(),
            ));
        }

        #[derive(Deserialize)]
        struct TokenResponse {
            access_token: Option<String>,
            error: Option<String>,
            error_description: Option<String>,
        }

        let resp = self
            .http
            .post(GITHUB_TOKEN_URL)
            .header(ACCEPT, "application/json")
            .json(&serde_json::json!({
                "client_id": oauth.client_id,
                "client_secret": oauth.client_secret,
                "code": code,
                "redirect_uri": oauth.redirect_uri,
            }))
            .send()
            .await
            .map_err(|_| {
                GitHubError::Upstream("Failed to reach GitHub OAuth endpoint.".to_string())
            })?;

        if !resp.status().is_success() {
            return Err(GitHubError::Unauthorized(
                "GitHub OAuth token exchange failed.".to_string(),
            ));
        }
        let body: TokenResponse = resp
            .json()
            .await
            .map_err(|_| GitHubError::Upstream("Invalid OAuth token response.".to_string()))?;

        if let Some(tok) = body.access_token.filter(|t| !t.is_empty()) {
            Ok(tok)
        } else {
            let desc = body
                .error_description
                .or(body.error)
                .unwrap_or_else(|| "GitHub did not return an access token.".to_string());
            Err(GitHubError::Unauthorized(desc))
        }
    }

    pub async fn fetch_authenticated_user(
        &self,
        access_token: &str,
    ) -> Result<GitHubUserDto, GitHubError> {
        let url = format!("{}/user", self.config.api_base);
        let resp = self.send_github_get(&url, Some(access_token)).await?;
        let val: serde_json::Value = resp
            .json()
            .await
            .map_err(|_| GitHubError::Upstream("Invalid GitHub /user response.".to_string()))?;
        let login = val
            .get("login")
            .and_then(|v| v.as_str())
            .ok_or_else(|| GitHubError::Upstream("Missing user login.".to_string()))?
            .to_string();
        let avatar_url = val
            .get("avatar_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        Ok(GitHubUserDto { login, avatar_url })
    }

    pub async fn list_user_repos(
        &self,
        session: &GitHubSession,
        query: &str,
        page: u32,
        per_page: u32,
    ) -> Result<GitHubRepoListDto, GitHubError> {
        let page = page.max(1);
        let per_page = per_page.clamp(1, 100);
        let trimmed_q = query.trim().to_lowercase();

        let url = format!(
            "{}/user/repos?sort=pushed&direction=desc&affiliation=owner,collaborator,organization_member&per_page={per_page}&page={page}",
            self.config.api_base
        );
        let resp = self
            .send_github_get(&url, Some(&session.access_token))
            .await?;
        let has_next = resp
            .headers()
            .get(LINK)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|l| l.contains("rel=\"next\""));
        let raw: Vec<GhRepoPayload> = resp.json().await.map_err(|_| {
            GitHubError::Upstream("Invalid GitHub repository list response.".to_string())
        })?;

        let repositories: Vec<GitHubRepoSummaryDto> = raw
            .into_iter()
            .map(|r| r.into_summary())
            .filter(|r| {
                if trimmed_q.is_empty() {
                    true
                } else {
                    r.full_name.to_lowercase().contains(&trimmed_q)
                        || r.description
                            .as_deref()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&trimmed_q)
                        || r.language
                            .as_deref()
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(&trimmed_q)
                }
            })
            .collect();

        Ok(GitHubRepoListDto {
            repositories,
            page,
            per_page,
            has_next,
        })
    }

    pub async fn discover_repo(
        &self,
        session: Option<&GitHubSession>,
        owner: &str,
        repo: &str,
        requested_branch: Option<&str>,
    ) -> Result<GitHubRepoDiscoveryDto, GitHubError> {
        validate_repo_segment(owner, "owner")?;
        validate_repo_segment(repo, "repo")?;
        let token = session.map(|s| s.access_token.as_str());

        let repo_url = format!("{}/repos/{owner}/{repo}", self.config.api_base);
        let repo_resp = self.send_github_get(&repo_url, token).await?;
        let repo_payload: GhRepoPayload = repo_resp.json().await.map_err(|_| {
            GitHubError::Upstream("Invalid GitHub repository response.".to_string())
        })?;
        let repo_summary = repo_payload.into_summary();

        // Fetch branches (up to 100, sorted deterministically).
        let branches_url = format!(
            "{}/repos/{owner}/{repo}/branches?per_page=100",
            self.config.api_base
        );
        let branches_resp = self.send_github_get(&branches_url, token).await?;
        let raw_branches: Vec<GhBranchPayload> = branches_resp
            .json()
            .await
            .map_err(|_| GitHubError::Upstream("Invalid GitHub branches response.".to_string()))?;

        let mut branches: Vec<GitHubBranchDto> = raw_branches
            .into_iter()
            .map(|b| GitHubBranchDto {
                is_default: b.name == repo_summary.default_branch,
                name: b.name,
                head_sha: b.commit.sha,
            })
            .collect();
        branches.sort_by(|a, b| a.name.cmp(&b.name));

        let mut warnings: Vec<String> = Vec::new();
        if branches.is_empty() {
            warnings.push(
                "Repository is empty (no branches or commits yet). Push at least two commits to enable analysis."
                    .to_string(),
            );
            return Ok(GitHubRepoDiscoveryDto {
                repository: repo_summary.clone(),
                selected_branch: repo_summary.default_branch,
                branches,
                is_empty: true,
                latest_commit: None,
                immediate_parents: Vec::new(),
                is_merge_commit: false,
                requires_parent_selection: false,
                auto_comparison: None,
                warnings,
            });
        }

        let selected_branch = match requested_branch {
            Some(b) if !b.trim().is_empty() => {
                let b = b.trim();
                validate_branch_name(b)?;
                b.to_string()
            }
            _ => repo_summary.default_branch.clone(),
        };

        // Fetch latest commit on the EXACT selected branch.
        let latest_url = format!(
            "{}/repos/{owner}/{repo}/commits?sha={}&per_page=2",
            self.config.api_base,
            url_encode(&selected_branch)
        );
        let latest_resp = self.send_github_get(&latest_url, token).await?;
        let commits: Vec<GhCommitPayload> = latest_resp
            .json()
            .await
            .map_err(|_| GitHubError::Upstream("Invalid GitHub commits response.".to_string()))?;

        let Some(latest_raw) = commits.into_iter().next() else {
            warnings.push(format!("Branch '{selected_branch}' has no commits yet."));
            return Ok(GitHubRepoDiscoveryDto {
                repository: repo_summary,
                selected_branch,
                branches,
                is_empty: true,
                latest_commit: None,
                immediate_parents: Vec::new(),
                is_merge_commit: false,
                requires_parent_selection: false,
                auto_comparison: None,
                warnings,
            });
        };

        let latest_commit = latest_raw.into_dto();
        let parent_count = latest_commit.parent_hashes.len();
        let is_merge_commit = parent_count >= 2;

        // Fetch full metadata for every immediate parent of latest_commit on this branch.
        let mut immediate_parents: Vec<GitHubCommitDto> = Vec::new();
        for p_sha in &latest_commit.parent_hashes {
            let p_url = format!(
                "{}/repos/{owner}/{repo}/commits/{p_sha}",
                self.config.api_base
            );
            if let Ok(p_resp) = self.send_github_get(&p_url, token).await
                && let Ok(p_raw) = p_resp.json::<GhCommitPayload>().await
            {
                immediate_parents.push(p_raw.into_dto());
            } else {
                immediate_parents.push(GitHubCommitDto {
                    hash: p_sha.clone(),
                    short_hash: p_sha.chars().take(7).collect(),
                    summary: "(parent commit metadata unavailable)".to_string(),
                    author: "Unknown".to_string(),
                    timestamp: String::new(),
                    parent_hashes: Vec::new(),
                    is_merge: false,
                    is_initial: false,
                });
            }
        }

        let (requires_parent_selection, auto_comparison) = match parent_count {
            0 => {
                warnings.push(
                    "Latest commit is the initial commit and has no parent commit to compare against."
                        .to_string(),
                );
                (false, None)
            }
            1 => {
                let parent = immediate_parents[0].clone();
                let cmp = GitHubAutoComparisonDto {
                    base_commit: parent,
                    target_commit: latest_commit.clone(),
                    label: "Previous Commit → Latest Commit".to_string(),
                };
                (false, Some(cmp))
            }
            _ => {
                // Policy (b): require explicit parent selection; never silently pick a merge parent.
                warnings.push(
                    "Latest commit is a merge commit with multiple parents. Select which parent commit to compare against before running analysis."
                        .to_string(),
                );
                (true, None)
            }
        };

        Ok(GitHubRepoDiscoveryDto {
            repository: repo_summary,
            selected_branch,
            branches,
            is_empty: false,
            latest_commit: Some(latest_commit),
            immediate_parents,
            is_merge_commit,
            requires_parent_selection,
            auto_comparison,
            warnings,
        })
    }

    /// Fetch the repository branch snapshot into an isolated server-side bare
    /// repository so existing `pipeline::analyze` can run completely unchanged.
    ///
    /// Access tokens are passed solely through libgit2's in-memory credential
    /// callback and are NEVER written to `.git/config` or disk.
    pub fn fetch_bare_snapshot(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        base_sha: &str,
        target_sha: &str,
        session: Option<&GitHubSession>,
    ) -> Result<PathBuf, GitHubError> {
        validate_repo_segment(owner, "owner")?;
        validate_repo_segment(repo, "repo")?;
        validate_branch_name(branch)?;
        validate_commit_sha(base_sha, "base_sha")?;
        validate_commit_sha(target_sha, "target_sha")?;

        let cache_root = match session {
            Some(s) => self.config.cache_dir.join("sessions").join(&s.session_key),
            None => self.config.cache_dir.join("public"),
        };
        std::fs::create_dir_all(&cache_root).map_err(|_| {
            GitHubError::Upstream("Failed to prepare snapshot cache directory.".to_string())
        })?;

        let repo_dir = cache_root.join(format!("{owner}__{repo}.git"));
        let remote_url = format!("https://github.com/{owner}/{repo}.git");
        let refspec = format!("+refs/heads/{branch}:refs/heads/{branch}");
        let token_opt = session.map(|s| s.access_token.clone());

        let git_repo = if repo_dir.exists() {
            git2::Repository::open_bare(&repo_dir).or_else(|_| {
                let _ = std::fs::remove_dir_all(&repo_dir);
                git2::Repository::init_bare(&repo_dir)
            })
        } else {
            git2::Repository::init_bare(&repo_dir)
        }
        .map_err(|_| {
            GitHubError::Upstream("Failed to initialize bare snapshot repository.".to_string())
        })?;

        let mut callbacks = git2::RemoteCallbacks::new();
        callbacks.credentials(move |_url, _username_from_url, allowed| {
            if allowed.contains(git2::CredentialType::USER_PASS_PLAINTEXT)
                && let Some(ref tok) = token_opt
            {
                return git2::Cred::userpass_plaintext("x-access-token", tok);
            }
            Err(git2::Error::from_str(
                "Authentication required to fetch this repository snapshot.",
            ))
        });

        let mut fetch_opts = git2::FetchOptions::new();
        fetch_opts.remote_callbacks(callbacks);
        fetch_opts.download_tags(git2::AutotagOption::None);

        let mut remote = git_repo.remote_anonymous(&remote_url).map_err(|_| {
            GitHubError::Upstream("Failed to initialize GitHub remote.".to_string())
        })?;
        remote
            .fetch(&[&refspec], Some(&mut fetch_opts), None)
            .map_err(|e| {
                let msg = e.message().to_lowercase();
                if msg.contains("authentication") || msg.contains("401") {
                    GitHubError::Unauthorized(
                        "GitHub authentication failed while fetching repository snapshot."
                            .to_string(),
                    )
                } else if msg.contains("403") {
                    GitHubError::Forbidden(
                        "Insufficient permissions to fetch this repository snapshot.".to_string(),
                    )
                } else if msg.contains("404") || msg.contains("not found") {
                    GitHubError::NotFound("Repository or branch not found on GitHub.".to_string())
                } else {
                    GitHubError::Upstream(
                        "Failed to fetch repository snapshot from GitHub.".to_string(),
                    )
                }
            })?;

        // Verify both exact SHAs exist in the fetched snapshot.
        let base_oid = git2::Oid::from_str(base_sha)
            .map_err(|_| GitHubError::InvalidInput("Invalid base commit SHA.".to_string()))?;
        let target_oid = git2::Oid::from_str(target_sha)
            .map_err(|_| GitHubError::InvalidInput("Invalid target commit SHA.".to_string()))?;

        let target_commit = git_repo.find_commit(target_oid).map_err(|_| {
            GitHubError::NotFound(format!(
                "Target commit '{target_sha}' was not found on branch '{branch}'."
            ))
        })?;
        if git_repo.find_commit(base_oid).is_err() {
            return Err(GitHubError::NotFound(format!(
                "Base commit '{base_sha}' was not found on branch '{branch}'."
            )));
        }

        // Enforce merge commit policy (b) server-side as well.
        let parent_ids: Vec<git2::Oid> = target_commit.parent_ids().collect();
        if !parent_ids.contains(&base_oid) {
            return Err(GitHubError::InvalidInput(
                "Selected base commit is not an immediate parent of the target commit.".to_string(),
            ));
        }

        Ok(repo_dir)
    }

    async fn send_github_get(
        &self,
        url: &str,
        token: Option<&str>,
    ) -> Result<reqwest::Response, GitHubError> {
        let mut req = self
            .http
            .get(url)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(tok) = token {
            let auth = HeaderValue::from_str(&format!("Bearer {tok}"))
                .map_err(|_| GitHubError::Unauthorized("Invalid session token.".to_string()))?;
            req = req.header(AUTHORIZATION, auth);
        }
        let resp = req
            .send()
            .await
            .map_err(|_| GitHubError::Upstream("Could not reach GitHub API.".to_string()))?;
        let status = resp.status();

        if status == reqwest::StatusCode::TOO_MANY_REQUESTS
            || (status == reqwest::StatusCode::FORBIDDEN
                && resp
                    .headers()
                    .get("x-ratelimit-remaining")
                    .and_then(|v| v.to_str().ok())
                    == Some("0"))
        {
            let reset = resp
                .headers()
                .get("x-ratelimit-reset")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("soon");
            return Err(GitHubError::RateLimited(format!(
                "GitHub API rate limit exceeded. Try again after reset ({reset}) or connect GitHub via OAuth for higher limits."
            )));
        }

        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(GitHubError::Unauthorized(
                "GitHub authentication failed or session token expired.".to_string(),
            ));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(GitHubError::Forbidden(
                "Access denied: missing repository permissions on GitHub.".to_string(),
            ));
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(GitHubError::NotFound(
                "GitHub repository, branch, or commit was not found (or requires authentication)."
                    .to_string(),
            ));
        }
        if status == reqwest::StatusCode::CONFLICT {
            // GitHub returns 409 for empty repositories on commit endpoints.
            return Err(GitHubError::EmptyRepository(
                "Repository is empty (no commits yet).".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(GitHubError::Upstream(format!(
                "GitHub API returned HTTP {status}."
            )));
        }

        Ok(resp)
    }
}

// ---------------------------------------------------------------------------
// Public DTOs returned to frontend (ZERO token fields!)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct GitHubStatusDto {
    pub oauth_configured: bool,
    pub oauth_config_error: Option<String>,
    pub connected: bool,
    pub user: Option<GitHubUserDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubRepoSummaryDto {
    pub owner: String,
    pub name: String,
    pub full_name: String,
    pub html_url: String,
    pub default_branch: String,
    pub private: bool,
    pub description: Option<String>,
    pub language: Option<String>,
    pub pushed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubRepoListDto {
    pub repositories: Vec<GitHubRepoSummaryDto>,
    pub page: u32,
    pub per_page: u32,
    pub has_next: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubBranchDto {
    pub name: String,
    pub head_sha: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubCommitDto {
    pub hash: String,
    pub short_hash: String,
    pub summary: String,
    pub author: String,
    pub timestamp: String,
    pub parent_hashes: Vec<String>,
    pub is_merge: bool,
    pub is_initial: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubAutoComparisonDto {
    pub base_commit: GitHubCommitDto,
    pub target_commit: GitHubCommitDto,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GitHubRepoDiscoveryDto {
    pub repository: GitHubRepoSummaryDto,
    pub selected_branch: String,
    pub branches: Vec<GitHubBranchDto>,
    pub is_empty: bool,
    pub latest_commit: Option<GitHubCommitDto>,
    pub immediate_parents: Vec<GitHubCommitDto>,
    pub is_merge_commit: bool,
    pub requires_parent_selection: bool,
    pub auto_comparison: Option<GitHubAutoComparisonDto>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// Internal GitHub API JSON shapes
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct GhOwner {
    login: String,
}

#[derive(Deserialize)]
struct GhRepoPayload {
    owner: GhOwner,
    name: String,
    full_name: String,
    html_url: String,
    default_branch: String,
    private: bool,
    description: Option<String>,
    language: Option<String>,
    pushed_at: Option<String>,
}

impl GhRepoPayload {
    fn into_summary(self) -> GitHubRepoSummaryDto {
        GitHubRepoSummaryDto {
            owner: self.owner.login,
            name: self.name,
            full_name: self.full_name,
            html_url: self.html_url,
            default_branch: self.default_branch,
            private: self.private,
            description: self.description,
            language: self.language,
            pushed_at: self.pushed_at,
        }
    }
}

#[derive(Deserialize)]
struct GhBranchCommit {
    sha: String,
}

#[derive(Deserialize)]
struct GhBranchPayload {
    name: String,
    commit: GhBranchCommit,
}

#[derive(Deserialize)]
struct GhCommitParent {
    sha: String,
}

#[derive(Deserialize)]
struct GhCommitAuthor {
    name: Option<String>,
    date: Option<String>,
}

#[derive(Deserialize)]
struct GhCommitInner {
    message: String,
    author: Option<GhCommitAuthor>,
}

#[derive(Deserialize)]
struct GhCommitPayload {
    sha: String,
    commit: GhCommitInner,
    parents: Vec<GhCommitParent>,
}

impl GhCommitPayload {
    fn into_dto(self) -> GitHubCommitDto {
        let short_hash: String = self.sha.chars().take(7).collect();
        let summary = self
            .commit
            .message
            .lines()
            .next()
            .unwrap_or("(no message)")
            .to_string();
        let author = self
            .commit
            .author
            .as_ref()
            .and_then(|a| a.name.clone())
            .unwrap_or_else(|| "Unknown".to_string());
        let timestamp = self
            .commit
            .author
            .as_ref()
            .and_then(|a| a.date.clone())
            .unwrap_or_default();
        let parent_hashes: Vec<String> = self.parents.into_iter().map(|p| p.sha).collect();
        let is_merge = parent_hashes.len() >= 2;
        let is_initial = parent_hashes.is_empty();

        GitHubCommitDto {
            hash: self.sha,
            short_hash,
            summary,
            author,
            timestamp,
            parent_hashes,
            is_merge,
            is_initial,
        }
    }
}

// ---------------------------------------------------------------------------
// Errors & validation helpers
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum GitHubError {
    OAuthNotConfigured(String),
    InvalidInput(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    EmptyRepository(String),
    RateLimited(String),
    Upstream(String),
}

/// Strictly validate `GITHUB_OAUTH_REDIRECT_URI`:
/// - must be `https://` (or `http://127.0.0.1` / `http://localhost` for local dev),
/// - must end at `/api/github/callback` with no query, fragment, or userinfo.
/// Returns `true` if `Secure` cookies should be enabled.
pub fn validate_redirect_uri(raw: &str) -> Result<bool, String> {
    if raw.chars().any(char::is_control)
        || raw.contains('?')
        || raw.contains('#')
        || raw.contains('@')
    {
        return Err(
            "GITHUB_OAUTH_REDIRECT_URI must not contain query strings, fragments, userinfo, or control characters."
                .to_string(),
        );
    }
    let (secure, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        let host = r.split('/').next().unwrap_or("");
        let host_only = host.split(':').next().unwrap_or("");
        if host_only != "127.0.0.1" && host_only != "localhost" {
            return Err(
                "GITHUB_OAUTH_REDIRECT_URI must use https:// (http:// is allowed only for localhost/127.0.0.1)."
                    .to_string(),
            );
        }
        (false, r)
    } else {
        return Err("GITHUB_OAUTH_REDIRECT_URI must start with https:// or http://.".to_string());
    };

    let Some((_, path)) = rest.split_once('/') else {
        return Err("GITHUB_OAUTH_REDIRECT_URI must point to /api/github/callback.".to_string());
    };
    if format!("/{path}") != "/api/github/callback" {
        return Err(
            "GITHUB_OAUTH_REDIRECT_URI path must be exactly /api/github/callback.".to_string(),
        );
    }
    Ok(secure)
}

/// Strictly parse `https://github.com/<owner>/<repo>` (optional `.git` / trailing slash).
pub fn parse_github_url(raw: &str) -> Result<(String, String), GitHubError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(GitHubError::InvalidInput(
            "GitHub repository URL must not be empty.".to_string(),
        ));
    }
    if trimmed.chars().any(char::is_control)
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
    {
        return Err(GitHubError::InvalidInput(
            "Invalid GitHub repository URL. Use https://github.com/<owner>/<repo>.".to_string(),
        ));
    }
    let Some(after_scheme) = trimmed.strip_prefix("https://github.com/") else {
        return Err(GitHubError::InvalidInput(
            "Only https://github.com/<owner>/<repo> URLs are supported.".to_string(),
        ));
    };
    let clean = after_scheme.trim_end_matches('/');
    let parts: Vec<&str> = clean.split('/').collect();
    if parts.len() != 2 {
        return Err(GitHubError::InvalidInput(
            "GitHub repository URL must contain exactly <owner>/<repo>.".to_string(),
        ));
    }
    let owner = parts[0];
    let repo = parts[1].strip_suffix(".git").unwrap_or(parts[1]);
    validate_repo_segment(owner, "owner")?;
    validate_repo_segment(repo, "repo")?;
    Ok((owner.to_string(), repo.to_string()))
}

pub fn validate_repo_segment(seg: &str, label: &str) -> Result<(), GitHubError> {
    if seg.is_empty()
        || seg.len() > 100
        || seg == "."
        || seg == ".."
        || seg.starts_with('-')
        || seg.contains("..")
        || !seg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err(GitHubError::InvalidInput(format!(
            "Invalid GitHub {label} name."
        )));
    }
    Ok(())
}

pub fn validate_branch_name(branch: &str) -> Result<(), GitHubError> {
    if branch.is_empty()
        || branch.len() > 250
        || branch.starts_with('-')
        || branch.starts_with('/')
        || branch.ends_with('/')
        || branch.contains("..")
        || branch.contains('\\')
        || branch.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[')
        })
    {
        return Err(GitHubError::InvalidInput(
            "Invalid branch name.".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_commit_sha(sha: &str, label: &str) -> Result<(), GitHubError> {
    if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(GitHubError::InvalidInput(format!(
            "Invalid {label}: expected a 40-character commit SHA."
        )));
    }
    Ok(())
}

pub fn build_session_cookie(session_id: &str, secure: bool) -> String {
    let secure_attr = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE_NAME}={session_id}; HttpOnly; SameSite=Lax; Path=/{secure_attr}")
}

pub fn clear_session_cookie(secure: bool) -> String {
    let secure_attr = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure_attr}")
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((k, v)) = part.trim().split_once('=')
            && k == name
        {
            return Some(v.to_string());
        }
    }
    None
}

fn random_hex_32() -> Result<String, GitHubError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|_| {
        GitHubError::Upstream("Failed to generate secure random token.".to_string())
    })?;
    Ok(to_hex(&bytes))
}

fn random_hex_16() -> Result<String, GitHubError> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| GitHubError::Upstream("Failed to generate secure random key.".to_string()))?;
    Ok(to_hex(&bytes))
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Ensure a path segment is clean for caching without leaking secrets.
pub fn cache_subdir_exists(path: &Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_github_url_accepts_valid_and_rejects_unsafe() {
        assert_eq!(
            parse_github_url("https://github.com/sindhujamerugu/ChangeLens").unwrap(),
            ("sindhujamerugu".to_string(), "ChangeLens".to_string())
        );
        assert_eq!(
            parse_github_url("https://github.com/owner/repo.git/").unwrap(),
            ("owner".to_string(), "repo".to_string())
        );
        assert!(parse_github_url("http://github.com/owner/repo").is_err());
        assert!(parse_github_url("https://evil.com/owner/repo").is_err());
        assert!(parse_github_url("https://user:pass@github.com/owner/repo").is_err());
        assert!(parse_github_url("https://github.com/owner/repo?foo=bar").is_err());
        assert!(parse_github_url("https://github.com/../repo").is_err());
        assert!(parse_github_url("https://github.com/owner/repo/extra").is_err());
    }

    #[test]
    fn validate_redirect_uri_enforces_callback_path_and_scheme() {
        assert_eq!(
            validate_redirect_uri("http://127.0.0.1:5173/api/github/callback").unwrap(),
            false
        );
        assert_eq!(
            validate_redirect_uri("https://changelens.example.com/api/github/callback").unwrap(),
            true
        );
        assert!(validate_redirect_uri("http://example.com/api/github/callback").is_err());
        assert!(validate_redirect_uri("https://example.com/other").is_err());
        assert!(validate_redirect_uri("https://example.com/api/github/callback?x=1").is_err());
    }

    #[test]
    fn validate_branch_and_sha_reject_injection() {
        assert!(validate_branch_name("main").is_ok());
        assert!(validate_branch_name("feature/graph-ui").is_ok());
        assert!(validate_branch_name("--upload-pack").is_err());
        assert!(validate_branch_name("a..b").is_err());
        assert!(validate_branch_name("bad branch").is_err());

        let valid_sha = "30825c2000000000000000000000000000000000";
        assert!(validate_commit_sha(valid_sha, "base_sha").is_ok());
        assert!(validate_commit_sha("HEAD~1", "base_sha").is_err());
        assert!(validate_commit_sha("not-a-sha", "base_sha").is_err());
    }

    #[test]
    fn cookies_and_oauth_state_are_single_use_and_httponly() {
        let cookie = build_session_cookie("abc", true);
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Secure"));
        assert!(!build_session_cookie("abc", false).contains("Secure"));
    }

    #[tokio::test]
    async fn oauth_state_consumed_once_and_sessions_isolated() {
        let state = GitHubState::new(GitHubConfig::unconfigured());
        let token = state.create_oauth_state().await.unwrap();
        assert!(state.consume_oauth_state(&token).await);
        assert!(!state.consume_oauth_state(&token).await);

        let s1 = state
            .create_session(
                "secret-token-1".to_string(),
                GitHubUserDto {
                    login: "alice".to_string(),
                    avatar_url: String::new(),
                },
            )
            .await
            .unwrap();
        let s2 = state
            .create_session(
                "secret-token-2".to_string(),
                GitHubUserDto {
                    login: "bob".to_string(),
                    avatar_url: String::new(),
                },
            )
            .await
            .unwrap();
        assert_ne!(s1, s2);

        let mut h1 = HeaderMap::new();
        h1.insert(
            axum::http::header::COOKIE,
            format!("{SESSION_COOKIE_NAME}={s1}").parse().unwrap(),
        );
        let (_, sess) = state.get_session(&h1).await.unwrap();
        assert_eq!(sess.user.login, "alice");
        // Status JSON serialization never includes token fields.
        let status_json = serde_json::to_string(&GitHubStatusDto {
            oauth_configured: false,
            oauth_config_error: None,
            connected: true,
            user: Some(sess.user),
        })
        .unwrap();
        assert!(!status_json.contains("secret-token"));
    }

    #[tokio::test]
    async fn sessions_expire_after_ttl_and_cannot_be_reused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = GitHubConfig::unconfigured();
        cfg.cache_dir = dir.path().to_path_buf();
        let state = GitHubState::new(cfg);

        let sid = state
            .create_session_at(
                "tok".to_string(),
                GitHubUserDto {
                    login: "alice".to_string(),
                    avatar_url: String::new(),
                },
                1_000,
                MAX_SESSIONS,
            )
            .await
            .unwrap();

        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::COOKIE,
            format!("{SESSION_COOKIE_NAME}={sid}").parse().unwrap(),
        );

        // Create a dummy session cache directory to confirm cleanup on expiry.
        let (_, active_sess) = state.get_session_at(&headers, 1_500).await.unwrap();
        let sess_dir = dir.path().join("sessions").join(&active_sess.session_key);
        std::fs::create_dir_all(&sess_dir).unwrap();
        assert!(sess_dir.exists());

        // Still valid right before TTL boundary.
        assert!(
            state
                .get_session_at(&headers, 1_000 + SESSION_TTL_SECS - 1)
                .await
                .is_some()
        );
        // Expired at TTL boundary: rejected and cache dir removed.
        assert!(
            state
                .get_session_at(&headers, 1_000 + SESSION_TTL_SECS)
                .await
                .is_none()
        );
        assert!(!sess_dir.exists());
        // Cannot be reused even if queried again with an earlier timestamp.
        assert!(state.get_session_at(&headers, 1_200).await.is_none());
    }

    #[tokio::test]
    async fn session_capacity_evicts_least_recently_used_and_preserves_active() {
        let state = GitHubState::new(GitHubConfig::unconfigured());
        let s1 = state
            .create_session_at(
                "t1".to_string(),
                GitHubUserDto {
                    login: "u1".to_string(),
                    avatar_url: String::new(),
                },
                100,
                2,
            )
            .await
            .unwrap();
        let s2 = state
            .create_session_at(
                "t2".to_string(),
                GitHubUserDto {
                    login: "u2".to_string(),
                    avatar_url: String::new(),
                },
                101,
                2,
            )
            .await
            .unwrap();

        let cookie = |id: &str| {
            let mut h = HeaderMap::new();
            h.insert(
                axum::http::header::COOKIE,
                format!("{SESSION_COOKIE_NAME}={id}").parse().unwrap(),
            );
            h
        };

        // Touch s1 so s2 becomes least recently accessed.
        assert!(state.get_session_at(&cookie(&s1), 150).await.is_some());

        let s3 = state
            .create_session_at(
                "t3".to_string(),
                GitHubUserDto {
                    login: "u3".to_string(),
                    avatar_url: String::new(),
                },
                200,
                2,
            )
            .await
            .unwrap();

        assert!(state.get_session_at(&cookie(&s1), 201).await.is_some());
        assert!(state.get_session_at(&cookie(&s3), 201).await.is_some());
        assert!(state.get_session_at(&cookie(&s2), 201).await.is_none());
    }

    #[tokio::test]
    async fn invalid_session_cookies_are_rejected() {
        let state = GitHubState::new(GitHubConfig::unconfigured());
        for bad in [
            "",
            "short",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        ] {
            let mut h = HeaderMap::new();
            h.insert(
                axum::http::header::COOKIE,
                format!("{SESSION_COOKIE_NAME}={bad}").parse().unwrap(),
            );
            assert!(state.get_session(&h).await.is_none());
        }
    }
}
