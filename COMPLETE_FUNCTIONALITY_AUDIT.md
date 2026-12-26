# ChangeLens — Phase 6 Complete End-to-End Functionality Audit

Comprehensive end-to-end audit across the Rust backend, GitHub integration, static analyzers (Rust R14/R15 + JS/JSX/TS/TSX), Risk Intelligence v1 & v2.1, webhooks/automation/security, edge cases, and frontend routes/tests.

> **Strict compliance:** Zero new features added, zero UI redesigns, zero risk-formula changes, zero commits/pushes, zero fabricated claims.

## Final Verdict

**Classification: `READY WITH LIMITATIONS`**

ChangeLens is functionally complete, deterministic, well-tested (`371` Rust tests + `38` frontend tests passing with `0` failures and `0` warnings), and validated live against three real repositories (`ChangeLens`, `FoodGuard-AI`, `AI-Incident-Response-Agent`). It is classified **READY WITH LIMITATIONS** (not `READY FOR REAL USERS` unconditionally) due to:
1. Automated live **browser visual screenshot QA** is blocked in this environment (`DevToolsActivePort` inactive).
2. **Rust external crate calls** and **non-`self` method receivers** remain conservatively unresolved.
3. **Unattended private-repo webhooks** require a future GitHub App installation-token integration.
4. **No browser admin-token entry UI** on `/automation` when `CHANGELENS_ADMIN_TOKEN` is enabled (returns honest `401` `ErrorPanel`).
5. **No statistically calibrated accuracy claims** (no labeled ground-truth bug/regression dataset).

---

## 1. Live Real Repository Comparisons (`http://127.0.0.1:3000`)

| Repository | Comparison | HTTP | Coverage | Risk v1 | Risk v2.1 | Confidence (Band) | Direct / Indirect | External Calls Excluded | Parse Diagnostics | Invariants |
|---|---|---:|---|---|---|---|---|---:|---:|---|
| `ChangeLens` | `5670757 → d08f52a` | `200` | `Complete` (`100%`) | `25 Moderate` | **`43 MEDIUM`** | `68% LOW` | `1 / 1` | `0` | `0` | `PASS` |
| `ChangeLens` | `30825c2 → 47988bb` (`80` files) | `200` | `Partial` (`84%`) | `15 Low` | **`42 MEDIUM`** | `62% LOW` | `1 / 0` | `341` | `0` | `PASS` |
| `FoodGuard-AI` | `97576c4 → 04fc450` (GitHub) | `200` | `Partial` (`47%`, 43 `.py`) | `60 High` | **`63 HIGH`** | `55% LOW` (`<50%` cap) | `21 / 2` | `768` | `5` | `PASS` |
| `AI-Incident-Response-Agent` | `caae06b → 0534a67` (GitHub) | `200` | `Partial` (`95%`) | `63 High` | **`77 CRITICAL`** | `62% LOW` | `9 / 1` | `251` | `9` | `PASS` |

Verified exact reverse-BFS call-site edge on `AI-Incident-Response-Agent`:
`frontend/src/pages/DashboardPage.jsx::DashboardPage → frontend/src/services/api.js::getIncidents` (`DashboardPage.jsx:39:5`).

## 2. Edge Cases & Negative Input Matrix (Live API)

| Scenario | Expected | Actual | Result |
|---|---|---|---|
| Empty diff (`HEAD → HEAD`) | `200`, `any_changed=false`, `NoChanges`, `risk=null` | `200`, `any_changed=False`, `NoChanges`, `risk=` | **PASS** |
| `--no-graph` equivalent (`include_graph: false`) | `200`, `graph_stats=null`, `risk=null` | `200`, `graph_stats=`, `risk=` | **PASS** |
| Invalid local repo path | `400` | `400` | **PASS** |
| Invalid Git ref | `404` | `404` | **PASS** |
| GitHub URL on legacy `/api/analyze` | `400` | `400` | **PASS** |
| GitHub URL on legacy `/api/repo/discover` | `400` | `400` | **PASS** |
| Malformed JSON body | `400` | `400` | **PASS** |
| Unsupported `Content-Type: text/plain` | `415` | `415` | **PASS** |
| Oversized request body (`>64 KiB`) | `413` | `413` | **PASS** |
| Webhook without `GITHUB_WEBHOOK_SECRET` | `503` (fail closed) | `503` | **PASS** |
| Invalid GitHub URL (`http://evil.com/a/b`) | `400` | `400` | **PASS** |
| Missing automation job ID | `404` | `404` | **PASS** |
| Invalid automation job status filter | `400` | `400` | **PASS** |

## 3. Automation, Security & Recovery Verification (Phase 5.2 Baseline)

- **Audited crypto:** `sha2 0.10`, `hmac 0.12`, `subtle 2`, `zeroize 1` — RFC 4231 vectors 1, 2, 3 pass.
- **Fail-closed non-loopback bind:** `CHANGELENS_HOST=0.0.0.0` without `CHANGELENS_ADMIN_TOKEN` exits with code `1`.
- **Auth enforcement:** Unauthenticated `GET /api/automation/status` returns `401` when token is configured; webhook remains independently HMAC-authenticated.
- **Split rate limiting & post-parse dedup:** Bad-signature flood (`30/min` per source) cannot exhaust valid delivery bucket (`120/min`); malformed `400` payloads do not consume delivery IDs.
- **Startup recovery (verified live):**
  - Persisted `pending` job (`AI-Incident-Response-Agent`) auto-resumed → `completed`, `attempts=1`, `77/CRITICAL`, `62%/LOW`.
  - Interrupted `running` job (`FoodGuard-AI`, seeded `attempts=1`) auto-recovered → `completed`, **`attempts=2`** preserved, `63/HIGH`, `55%/LOW`.

## 4. Frontend Route & Interactive Verification

- All 8 live Vite dev server routes returned **HTTP `200`**: `/`, `/workspace`, `/results`, `/explorer`, `/risk`, `/evidence`, `/automation`, `/history`.
- Automated component/interaction tests (`8` Vitest suites, `38/38` passing) cover:
  - `DashboardPage` & `RiskPage` v2 gauges, confidence, resolution breakdown, warnings (`risk_v2_ui.test.tsx`, `milestone5e.test.tsx`)
  - `WorkspacePage` GitHub discovery, merge-commit explicit parent policy, legacy URL guard (`repo_discovery.test.tsx`)
  - `ResultsPage` & `EvidenceDrawer` classifications, unresolved warning, caller→callee order (`milestone5c.test.tsx`)
  - `ExplorerPage` all 4 visualization modes, legend, filters, isolated nodes, toolbar controls (`milestone5d.test.tsx`)
  - `AnalysisCoverageBanner` Partial/NoSupportedFiles toggle (`analysis_coverage.test.tsx`)
  - `HistoryPage` GitHub re-run preserving branch & SHAs (`history_rerun.test.tsx`)
  - `AutomationPage` webhook status, monitored repos, risk/confidence, job list (`automation_ui.test.tsx`)
- **Browser screenshot QA status:** **Blocked** — `%LOCALAPPDATA%\Google\Chrome\User Data\DevToolsActivePort` is `False`, so interactive headless Chrome click-through and screenshots could not be captured. Screenshots are **not** claimed as verified.

## 5. Exact Automated Test & Build Counts

Current verified baseline (no source edits made during Phase 6 audit):
- `cargo fmt --all -- --check`: **exit 0**
- `cargo check`: **exit 0** (`0` warnings)
- `cargo test`: **exit 0** (**`371` passed; `0` failed**: lib `314`, bin `28`, `tests/api.rs` `22`, `tests/automation.rs` `5`, `tests/cli.rs` `2`)
- `cargo build --release`: **exit 0**
- `git diff --check`: **exit 0**
- `npm --prefix web run typecheck`: **exit 0**
- `npm --prefix web test`: **exit 0** (**`8` files, `38` passed; `0` failed**)
- `npm --prefix web run build`: **exit 0** (`17.58s`)

## 6. Bugs Found During Phase 6

- **Zero new reproducible functional bugs** were triggered across the 17 live API/edge-case tests, 8 route checks, and 409 total automated tests (`371` Rust + `38` frontend).

## 7. Remaining Limitations

1. **Interactive browser screenshots unavailable** in this environment (`DevToolsActivePort` inactive).
2. **Rust external crates & non-`self` method receivers** remain conservatively unresolved (`ReceiverTypeUnknown` / `UnanchoredQualifiedPath`) without Cargo dependency metadata / full type inference.
3. **Python / non-JS/TS/Rust files** are reported honestly as unsupported (`FoodGuard-AI`: `43` Python files), never silently skipped.
4. **React i18n `useTranslation` destructuring** (`const { t } = useTranslation()`) produces conservative `PossibleLocalShadow` entries (`998` in `FoodGuard-AI`).
5. **R14-excluded `tests/api.rs` functions** appear as `NotFound` in `matched_changed_functions` (expected R14 behavior).
6. **Public/exported API visibility** (`public_api_change_count`) is reported as `None`/unavailable without AST visibility extraction.
7. **Unattended private-repo webhooks** require a GitHub App installation-token integration.
8. **Admin-token UI input** is not yet present on `/automation` when `CHANGELENS_ADMIN_TOKEN` is configured.
9. **Single-instance JSON persistence** (not suited for multi-replica horizontal scaling without Postgres/SQLite).
10. **Reverse proxy headers (`X-Forwarded-For`)** must be sanitized by a trusted proxy when exposed publicly.
11. **Uncommitted working tree:** All changes from Phases 1–6 remain uncommitted as instructed.
