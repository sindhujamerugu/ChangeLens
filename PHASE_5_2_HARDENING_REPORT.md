# ChangeLens — Phase 5.2 Production Reliability & Security Hardening Report

All five security and reliability findings from [PHASE_5_1_E2E_VALIDATION_REPORT.md](PHASE_5_1_E2E_VALIDATION_REPORT.md) have been resolved, regression-tested, and re-validated live against real GitHub repositories — preserving Risk v1, Risk v2.1, and existing webhook contracts with zero commits or pushes.

## 1. Hardening Changes Implemented

### Priority 1 — Startup Job Recovery (`src/automation.rs`, `src/bin/changelens-server.rs`)
- Added `AutomationState::recover_jobs_on_startup`, invoked automatically before `axum::serve` accepts traffic.
- Re-dispatches eligible persisted `Pending` jobs and safely resets interrupted `Running` jobs back to `Pending` when `attempts < max_attempts` (preserving attempt counts!).
- Marks interrupted `Running` jobs at `attempts >= max_attempts` and jobs failing repository/branch/SHA validation as `Failed` with explicit reasons.
- Tracks active execution in `in_flight_ids` (`BTreeSet<String>`) to prevent duplicate concurrent execution and guarantee idempotent recovery.

### Priority 2 — Automation API Authentication (`src/automation.rs`, `src/api.rs`, `src/bin/changelens-server.rs`)
- Added `CHANGELENS_ADMIN_TOKEN` (stored in `Zeroizing<String>`), verified in constant time via `subtle::ConstantTimeEq`.
- Gated all `/api/automation/*` routes (`status`, `repos` GET/POST/PATCH/DELETE, `analyze`, `jobs` GET/get/cancel/retry) with `authorize_automation`:
  - Accepts valid `Authorization: Bearer <token>` (`Admin`).
  - Accepts a valid GitHub OAuth session cookie (`Session(login)`), enforcing per-repository ownership (`check_repo_access`) on all reads/mutations (`403 REPO_ACCESS_DENIED` on mismatch).
  - Returns `401 AUTOMATION_AUTH_REQUIRED` / `401 INVALID_AUTOMATION_TOKEN` when auth is required and missing/invalid.
- **Fail-closed public binds:** `changelens-server` refuses to start (`exit 1`) if `CHANGELENS_HOST` is non-loopback without `CHANGELENS_ADMIN_TOKEN`. Loopback binds without a token log an explicit single-user local-mode notice.
- `POST /api/github/webhook` remains independently authenticated by HMAC-SHA-256 signature verification.

### Priority 3 — Audited Cryptographic Crates (`Cargo.toml`, `src/automation.rs`)
- Added `sha2 = "0.10"`, `hmac = "0.12"`, `subtle = "2"`, and `zeroize = "1"`.
- Removed all custom/hand-rolled SHA-256, HMAC-SHA-256, and comparison code.
- Wrapped both `webhook_secret` and `admin_token` in `zeroize::Zeroizing<String>`.
- Verified against **RFC 4231 Test Cases 1, 2, and 3** (short, standard, and >64-byte block-size keys).

### Priority 4 — Persistence Reliability (`src/automation.rs`, `src/api.rs`)
- Moved disk I/O **outside** the `RwLock` write guard (clone snapshot under lock, release lock, then write under dedicated `persist_lock: Arc<Mutex<()>>`).
- Implemented `atomic_write_store` with unique temp file names, `sync_all()`, and Windows-safe existing-file replace fallback.
- Propagates write/rename errors to callers (`500 PERSISTENCE_ERROR`), logs errors to stderr, and exposes `persistence_healthy` + `persistence_error` in `AutomationStatusDto`.
- Preserves the exact Phase 5 JSON schema (`repos`, `deliveries`, `jobs`).

### Priority 5 — Split Webhook Rate Limiting & Post-Parse Deduplication (`src/automation.rs`, `src/api.rs`)
- Split rate limiting into two independent buckets:
  - Per-source invalid-signature bucket (`CHANGELENS_WEBHOOK_INVALID_SIG_LIMIT_PER_MIN`, default `30/min`, bounded to `1,024` tracked source keys).
  - Separate valid-delivery bucket (`CHANGELENS_WEBHOOK_RATE_LIMIT_PER_MIN`, default `120/min`) that cannot be exhausted by invalid-signature floods.
- Reordered `github_webhook_handler` so duplicate check is read-only before parsing and `record_delivery` runs **only after** signature, header, and payload validation succeed (`400` malformed payloads never consume delivery IDs).

## 2. Live End-to-End Verification Results

| Check | Result |
|---|---|
| Non-loopback bind (`0.0.0.0`) without `CHANGELENS_ADMIN_TOKEN` | **PASS** (`exited=True`, `code=1`, failed closed) |
| Unauthenticated `GET /api/automation/status` with token configured | **PASS** (`HTTP 401`) |
| Authenticated `GET /api/automation/status` | **PASS** (`auth_required=True`, `persistence_healthy=True`) |
| Startup recovery of persisted `pending` job (`AI-Incident-Response-Agent`) | **PASS** (`completed`, `attempts=1`, `77/CRITICAL`, `62%/LOW`) |
| Startup recovery of interrupted `running` job (`FoodGuard-AI`, seeded `attempts=1`) | **PASS** (`completed`, **`attempts=2`** preserved, `63/HIGH`, `55%/LOW`) |

## 3. Full Automated Verification Results

- `cargo fmt --all -- --check`: **exit 0**
- `cargo check`: **exit 0** (0 warnings)
- `cargo test`: **exit 0** (**371 passed; 0 failed**: lib `314`, bin `28`, `tests/api.rs` `22`, `tests/automation.rs` `5`, `tests/cli.rs` `2`)
- `cargo build --release`: **exit 0**
- `git diff --check`: **exit 0**
- `npm --prefix web run typecheck`: **exit 0**
- `npm --prefix web test`: **exit 0** (**8 files, 38/38 passed**)
- `npm --prefix web run build`: **exit 0** (`17.58s`)

### New Regression Tests Added
- `src/automation.rs`:
  - `rfc4231_hmac_sha256_vectors_1_2_and_3`
  - `split_rate_limiter_isolates_bad_signatures_from_valid_deliveries`
  - `startup_recovery_handles_running_invalid_and_retry_exhausted_jobs`
  - `persistence_failure_is_reported_not_silently_dropped`
- `tests/automation.rs`:
  - `automation_endpoints_require_bearer_token_when_configured`
  - `malformed_payload_does_not_consume_delivery_id_and_bad_sig_flood_isolated`

## 4. Remaining Risks & Known Limitations

- **Source IP behind proxies:** `webhook_source_key` reads the first entry of `X-Forwarded-For` / `X-Real-IP`; when exposed publicly, ensure a trusted reverse proxy overwrites/strips spoofed client headers.
- **Unattended private repo webhooks:** OAuth tokens remain strictly in browser-session memory; unattended private-repo automation still requires a future GitHub App installation-token integration.
- **Single-instance JSON persistence:** Atomic JSON storage is reliable for single-instance deployment; multi-replica horizontal scaling would require Postgres/SQLite.
- **Mid-flight cancellation of blocking `git2`:** Cancelling a `Running` job marks it `Cancelled` and prevents result overwrite, though the in-flight blocking `git2` / analysis call finishes before discarding its output.
- **Automated browser screenshot QA:** Remains blocked (`DevToolsActivePort` inactive).
