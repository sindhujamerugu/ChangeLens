# ChangeLens — Phase 5: Intelligent GitHub Automation Report

Phase 5 adds secure GitHub webhook ingestion, atomic state persistence, a bounded asynchronous background job engine, repository automation management APIs, and the cohesive `/automation` frontend view — with **zero new external crate or npm dependencies** and full backwards compatibility for Risk v1, Risk v2.1, and all existing endpoints.

## 1. Architecture Changes

- **New backend module:** `src/automation.rs` (exported via `src/lib.rs`)
  - Pure-Rust FIPS-180-4 SHA-256 and RFC-2104 HMAC-SHA-256 with constant-time 32-byte digest comparison (verified against RFC 4231 Test Case 2).
  - Atomic JSON persistence store (`CHANGELENS_AUTOMATION_STORE`, default `.changelens-cache/automation-state.json`) using temp-file write + rename.
  - Bounded `mpsc` + `Semaphore` background job worker reusing existing `github::GitHubState::fetch_bare_snapshot` and `pipeline::analyze` inside `tokio::task::spawn_blocking`.
  - Fixed-window rate limiter (`CHANGELENS_WEBHOOK_RATE_LIMIT_PER_MIN`, default `120/min`).
- **API integration:** `src/api.rs`
  - Extended `AppState` with `automation: AutomationState` while preserving existing `AppState::new` and `AppState::with_github` constructors.
  - Registered `POST /api/github/webhook` (separate `256 KiB` body limit) and all `/api/automation/*` management endpoints.
- **Frontend integration:**
  - New page `web/src/pages/AutomationPage.tsx` (preserves Phase 2.1 Indigo/Violet/Teal design tokens & motion primitives).
  - Added `/automation` route in `web/src/app/router.tsx` and sidebar link in `web/src/app/layout/Sidebar.tsx`.
  - Extended typed client in `web/src/lib/api-client.ts` and DTOs in `web/src/types/api.ts`.

## 2. API Endpoints (All Additive)

| Method | Path | Purpose |
|---|---|---|
| `POST` | `/api/github/webhook` | HMAC-SHA256 verified GitHub webhook (`ping`, `push`, `pull_request` `opened`/`synchronize`/`reopened`). |
| `GET` | `/api/automation/status` | Webhook configured boolean (never the secret), repo counts, job counts, delivery count. |
| `GET` | `/api/automation/repos` | List connected monitored repositories. |
| `POST` | `/api/automation/repos` | Connect or update a monitored repository (URL or `owner`/`repo`, `enabled`, `monitored_branches`). |
| `PATCH` | `/api/automation/repos/{owner}/{repo}` | Enable/disable auto-analysis or update `monitored_branches`. |
| `DELETE` | `/api/automation/repos/{owner}/{repo}` | Disconnect a monitored repository. |
| `POST` | `/api/automation/repos/{owner}/{repo}/analyze` | Queue a manual background analysis job for the latest consecutive commits. |
| `GET` | `/api/automation/jobs` | List jobs newest-first (optional `repo` and `status` filters). |
| `GET` | `/api/automation/jobs/{id}` | Retrieve a single job and its `JobResultSummary`. |
| `POST` | `/api/automation/jobs/{id}/cancel` | Safely cancel a `pending` or `running` job. |
| `POST` | `/api/automation/jobs/{id}/retry` | Re-queue a `failed` or `cancelled` job. |

## 3. Webhook Event Flow & Background Job Architecture

1. Rate limiter checks incoming webhook (`429 WEBHOOK_RATE_LIMIT_EXCEEDED` on flood).
2. Fail-closed secret check: returns `503 WEBHOOK_SECRET_NOT_CONFIGURED` if `GITHUB_WEBHOOK_SECRET` is unset.
3. Constant-time HMAC-SHA-256 verification over raw bytes (`401 INVALID_WEBHOOK_SIGNATURE` on mismatch).
4. Validates `X-GitHub-Delivery` and `X-GitHub-Event` headers (`400` if missing/malformed).
5. Idempotent delivery check: duplicate delivery IDs return `200 { "status": "duplicate" }` without enqueueing.
6. Event parsing validates owner, repo, branch, and commit SHAs via `github::validate_*`; ignores branch deletions, zero SHAs, non-branch refs, and unrelated PR actions (`closed`, `labeled`, etc.).
7. Checks repository is connected, `enabled == true`, and branch matches `monitored_branches` (empty list = all branches).
8. Deduplicates active/completed jobs matching `(repo_key, base_sha, target_sha)` (`200 duplicate_job`); otherwise persists `Pending` job and responds `202 Accepted` immediately.
9. Background worker marks `Running`, fetches read-only bare snapshot via `fetch_bare_snapshot`, runs `pipeline::analyze` (Risk v1 + Risk v2.1), persists `JobResultSummary`, and updates `MonitoredRepo` status/risk/confidence fields.
10. Transient errors (`Upstream`, `RateLimited`) retry with bounded exponential backoff (`max_attempts = 3`, `250ms` doubling); non-transient errors fail immediately with recorded error message.

## 4. Security Implementation

- **No secret leakage:** `AutomationConfig.webhook_secret` is private; `status` exposes only `webhook_configured: bool`.
- **Constant-time HMAC compare:** Prevents timing side-channel signature probing.
- **No arbitrary code execution:** Workers never check out working trees or run repository scripts — only `git2` bare object reads + Tree-sitter parsing.
- **Strict input validation:** Owner, repo, branch, commit SHAs, delivery IDs, and body sizes (`256 KiB` webhook, `64 KiB` API).
- **Persistence safety:** Atomic write-to-temp + rename, bounded delivery map (`2,048` entries), bounded job history (`200` completed/failed/cancelled entries).

## 5. Verification & Test Results

### New Tests Added
- `src/automation.rs` (4 unit tests):
  - `rfc4231_hmac_sha256_test_vector_2`
  - `verify_signature_accepts_valid_and_rejects_tampered_or_malformed`
  - `parse_push_and_pull_request_events`
  - `delivery_dedup_and_job_idempotency_and_persistence_round_trip`
- `tests/automation.rs` (3 API integration tests):
  - `webhook_fails_closed_when_secret_unconfigured_and_never_leaks_secret`
  - `webhook_rejects_invalid_signature_and_handles_ping_and_duplicates`
  - `repo_management_branch_filtering_and_pr_push_job_dedup`
- `web/src/__tests__/automation_ui.test.tsx` (1 UI test):
  - `renders webhook status, monitored repo risk/confidence, and background jobs`

### Full Suite Results
- `cargo fmt --all -- --check`: **exit 0**
- `cargo check`: **exit 0** (0 warnings)
- `cargo test`: **exit 0** (**368 passed; 0 failed**: lib `313`, bin `28`, `tests/api.rs` `22`, `tests/automation.rs` `3`, `tests/cli.rs` `2`)
- `cargo build --release`: **exit 0**
- `git diff --check`: **exit 0**
- `npm --prefix web run typecheck`: **exit 0**
- `npm --prefix web test`: **exit 0** (**8 files, 38/38 passed**)
- `npm --prefix web run build`: **exit 0** (`5.17s`)

### Live Verification
- Updated release API server running on `http://127.0.0.1:3000`; `GET /api/automation/status` responds HTTP `200`.
- Vite dev server running on `http://127.0.0.1:5173`; `/automation` route responds HTTP `200`.
- Automated browser screenshot QA remains **blocked** (`%LOCALAPPDATA%\Google\Chrome\User Data\DevToolsActivePort` inactive), so visual QA screenshots are not claimed as passed.

## 6. Known Limitations

- **Private repo background webhooks:** OAuth session tokens live strictly in memory per browser cookie and are never persisted to disk, so unattended webhook jobs currently fetch public repositories (`session = None`). Supporting private unattended webhooks requires a future GitHub App installation-token integration.
- **Public webhook reachability:** Local `127.0.0.1:3000` requires a reverse proxy or tunnel (e.g., ngrok/Cloudflare Tunnel) to receive live deliveries from GitHub.com.
- **Persistence backend:** Uses an atomic JSON file store to avoid introducing new SQL database dependencies; multi-instance horizontal scaling would require migrating `AutomationState` to Postgres/SQLite.
- **Authentication on management routes:** Management routes follow the existing local single-user server model (no user-account RBAC layer yet).
