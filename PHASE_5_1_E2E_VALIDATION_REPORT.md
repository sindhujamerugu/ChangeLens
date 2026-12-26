# ChangeLens — Phase 5.1 End-to-End Automation Validation Report

Read-only security audit and live end-to-end validation of the Phase 5 GitHub automation pipeline against an isolated ephemeral release server (`http://127.0.0.1:3101`) with a temporary JSON store, temporary bare-snapshot cache, and configured `GITHUB_WEBHOOK_SECRET`, using real public GitHub repositories (`sindhujamerugu/AI-Incident-Response-Agent` and `sindhujamerugu/FoodGuard-AI`).

> **Scope & Honesty Notice:** No source files, risk formulas, or UI components were modified during Phase 5.1. No files were committed or pushed. Automated browser screenshot QA remains **blocked** (`%LOCALAPPDATA%\Google\Chrome\User Data\DevToolsActivePort` inactive), so visual screenshots are not claimed as verified.

## 1. End-to-End Test Matrix

| # | Scenario | Expected Behavior | Actual Behavior | Result |
|---|---|---|---|---|
| 1 | Webhook status check | `webhook_configured: true`, secret never leaked | `{"webhook_configured":true,...}` (secret absent) | **PASS** |
| 2 | Invalid HMAC-SHA256 signature | Reject with HTTP `401` | HTTP `401` | **PASS** |
| 3 | Valid signed `push` (`AI-Incident-Response-Agent` `caae06b→0534a67`) | Queue (`202`), run bare snapshot + Risk v2.1, persist, update repo | HTTP `202` → `completed` (`attempts=1`), **`77/CRITICAL`, `62%/LOW` conf, `9` direct / `1` indirect, `251` external, `9` syntax-error files**; `MonitoredRepo` updated (`last_analyzed_sha=0534a67...`) | **PASS** |
| 4 | Duplicate `X-GitHub-Delivery` ID | Idempotent `200 duplicate`, no new job | HTTP `200`, `status=duplicate` | **PASS** |
| 5 | Disabled repository `push` (`octo/disabled-demo`) | Ignored (`200 ignored`) | HTTP `200`, `status=ignored` (`Automatic analysis is disabled for 'octo/disabled-demo'.`) | **PASS** |
| 6 | Valid signed `pull_request.opened` (`FoodGuard-AI` `97576c4→04fc450`) | Queue (`202`), run bare snapshot + Risk v2.1, persist | HTTP `202` → `completed` (`attempts=1`), **`63/HIGH`, `55%/LOW` conf, `21` direct / `2` indirect, `768` external, `5` syntax-error files** | **PASS** |
| 7 | `pull_request.synchronize` with identical SHAs | Deduplicate against active/completed job (`200 duplicate_job`) | HTTP `200`, `status=duplicate_job`, returned identical `job_id` | **PASS** |
| 8 | Failing analysis (nonexistent repo) | Queue (`202`), fail cleanly with error reason (`attempts=1` non-retryable) | HTTP `202` → `failed` (`attempts=1`), `error=Unauthorized("GitHub authentication failed while fetching repository snapshot.")` | **PASS** |
| 9 | Retry failed job → Cancel queued job | Retry returns `pending`, cancel returns `cancelled` | `retry_status=pending`, `cancel_status=cancelled` | **PASS** |
| 10 | Server restart with persisted `pending` job | Repos persist **and** pending job auto-resumes | `repos_persisted=4` (**PASS**), but `pending_job_status_after_4s=pending`, `attempts=0` (**FAIL — no startup re-dispatch**) | **PARTIAL / FINDING** |

## 2. Security & Cryptographic Audit Findings

| # | Severity | Area | Finding | Recommendation |
|---|---|---|---|---|
| 1 | **High** | Crash/Restart Recovery (`src/automation.rs`) | Pending/running jobs survive restart on disk, **but nothing re-dispatches them into `job_tx` on server startup**. Verified empirically (`pending_job_status_after_4s=pending`). | Add a startup recovery sweep in `changelens-server.rs` / `AutomationState` that resets stale `Running` jobs to `Pending` and sends all `Pending` jobs to the worker queue. |
| 2 | **High** | Authorization (`src/api.rs`) | `/api/automation/*` management endpoints (`POST`/`PATCH`/`DELETE`/`cancel`/`retry`/`analyze`) have **no authentication or authorization checks**. Acceptable only when bound to `127.0.0.1` in single-user local mode. | Require bearer token / session auth + repo-access check before binding to a public interface or multi-user host. |
| 3 | **Medium** | Custom Cryptography (`src/automation.rs`) | Pure-Rust `sha256` & `hmac_sha256` pass RFC 4231 Test Case 2, and `ct_eq_32` avoids early returns. However, custom crypto lacks formal constant-time guarantees against compiler optimizations and does not zeroize `k_block`/secret buffers. | Migrate to audited `sha2`, `hmac`, `subtle`, and `zeroize` crates when adding Cargo dependencies is approved. |
| 4 | **Medium** | Persistence Error Handling (`src/automation.rs:850-865`) | `persist_locked` ignores write/rename failures silently and holds the async `RwLock` write guard during disk I/O. On Windows, `std::fs::rename` can fail if the target file is briefly open for reading. | Log persistence errors explicitly and consider writing outside the read/write critical section or using a dedicated persistence actor. |
| 5 | **Medium** | Rate Limiting & Delivery Dedup (`src/automation.rs:436`, `src/api.rs`) | Rate limiter uses one **global** `120 req/min` bucket — a flood of unauthenticated bad signatures could exhaust the bucket and cause `429` for legitimate GitHub deliveries. Also, `record_delivery` runs *before* `parse_webhook_event`, so a valid-signature malformed payload consumes its delivery ID. | Split rate limiting per IP / per repo (separate budget for invalid-signature attempts) and record delivery IDs only after payload validation succeeds. |
| 6 | **Low** | Retry Backoff Thread Usage (`src/automation.rs:1179`) | Retry backoff uses `std::thread::sleep` inside `spawn_blocking`, temporarily occupying a blocking pool thread (`250ms`/`500ms`). Bounded by `worker_sem`. | Replace with `tokio::time::sleep` if the `tokio/time` feature is enabled. |
| 7 | **Low** | Mid-flight Cancellation | Cancelling a `Running` job marks status `Cancelled` and prevents overwriting with `Completed`, but the underlying blocking `git2` / `pipeline::analyze` call runs to completion before discarding its result. | Documented behavior; safe against corrupted state. |

### Verified Security Strengths
- Webhook fails closed (`503`) when `GITHUB_WEBHOOK_SECRET` is unset.
- `GITHUB_WEBHOOK_SECRET` is never serialized, logged, or returned in any HTTP response.
- Signature verification happens over exact raw request bytes with a `256 KiB` body limit.
- Invalid signatures never pollute the `deliveries` deduplication table.
- Zero arbitrary repository code or scripts are executed — strictly read-only `git2` bare snapshots + Tree-sitter parsing.

## 3. Frontend QA Status

- **Automated UI test (`web/src/__tests__/automation_ui.test.tsx`)**: Passed (verifies webhook status badge, monitored repo card, Risk v2.1 score/category, separate confidence band, PR event badge, and completed job summary).
- **Live route check (`GET http://127.0.0.1:5173/automation`)**: HTTP `200`.
- **Interactive browser visual QA & screenshots**: **Blocked** because Chrome remote debugging (`%LOCALAPPDATA%\Google\Chrome\User Data\DevToolsActivePort`) is inactive; screenshots were not captured and visual QA is not claimed as passed.

## 4. Verification Baseline (Current Unmodified Phase 5 Build)

No code changed during Phase 5.1. Current verified baseline from Phase 5:
- `cargo fmt --all -- --check`: **exit 0**
- `cargo check`: **exit 0** (0 warnings)
- `cargo test`: **exit 0** (**368 passed; 0 failed**: lib `313`, bin `28`, `tests/api.rs` `22`, `tests/automation.rs` `3`, `tests/cli.rs` `2`)
- `cargo build --release`: **exit 0**
- `git diff --check`: **exit 0**
- `npm --prefix web run typecheck`: **exit 0**
- `npm --prefix web test`: **exit 0** (**8 files, 38/38 passed**)
- `npm --prefix web run build`: **exit 0** (`5.17s`)

## 5. Remaining Limitations & Recommended Next Steps

1. **Startup pending-job recovery** (High) — auto-enqueue persisted `pending` / stale `running` jobs on server boot.
2. **Auth on `/api/automation/*`** (High for non-local deployment) — gate management routes before exposing beyond `127.0.0.1`.
3. **Audited crypto crates** (Medium) — swap custom SHA-256/HMAC-SHA-256 for `sha2` + `hmac` + `subtle`.
4. **Per-IP rate limiting + post-parse delivery recording** (Medium).
5. **Private repo unattended webhooks** — requires GitHub App installation tokens (OAuth tokens intentionally stay in browser-session memory).
6. **Public webhook endpoint** — requires a reverse proxy or tunnel when testing live deliveries directly from GitHub.com.
