# ChangeLens — Explainable Change-Impact & Risk Intelligence

ChangeLens compares two Git commits, extracts changed functions, builds a conservative caller-to-callee dependency graph, traces direct and indirect impacted callers via reverse shortest-path BFS, and computes an explainable **Risk Intelligence v2.1** review-priority score separated from **Analysis Confidence**.

All analysis reads directly from committed Git objects — never from uncommitted working-tree edits — and unresolved calls are always reported separately rather than turned into guessed dependency edges.

---

## Problem It Solves

Code review tools show *which lines changed*, not *what else depends on them* or *how trustworthy the static analysis is*. ChangeLens answers four concrete questions per commit comparison:

1. **What changed?** Added, modified, deleted, and renamed files mapped to exact function spans.
2. **What is impacted?** Direct (1-hop) and indirect (2+ hop) callers traced conservatively with exact `file:line:col` call-site evidence.
3. **What was *not* resolved?** External, ambiguous, unsupported, and dynamic calls separated from verified dependency edges — plus explicit `NoSupportedFiles` / `Partial` coverage reporting.
4. **How urgent is manual review — and how reliable is that evidence?** Heuristic risk score reported independently of static analysis confidence.

---

## What Is Supported

| Capability | Status | Details |
|---|---|---|
| Rust (`.rs`) analysis | Supported | Frozen R14/R15 conservative analyzer (`src/parser.rs`, `src/graph.rs`, `src/impact.rs`) |
| JavaScript / JSX (`.js`, `.jsx`, `.mjs`, `.cjs`) | Supported | Separate `tree-sitter-javascript` 0.23 analyzer (`src/lang_js.rs`) |
| TypeScript / TSX (`.ts`, `.tsx`, `.mts`, `.cts`) | Supported | Separate `tree-sitter-typescript` 0.23 analyzer (`src/lang_js.rs`) |
| Honest analysis coverage reporting | Supported | `Complete`, `Partial`, `NoSupportedFiles`, `NoChanges` with explicit unsupported file list & extensions |
| Added, modified, deleted & renamed files | Supported | Old-side and new-side blob analysis with `libgit2` rename detection |
| Dependency graph & reverse BFS impact | Supported | Two-pass shortest-path BFS with exact call-site coordinates |
| Risk Intelligence v2.1 & Analysis Confidence | Supported | 4 weighted dimensions + separate confidence band & criticality guardrails |
| GitHub URL & OAuth workflow | Supported | Public GitHub URLs work without OAuth; private repos use server-side OAuth |
| Intelligent GitHub Automation | Supported | Signed webhooks (`push`, `pull_request`), background job queue, startup recovery, retry/cancel |
| Interactive Web UI (`web/`) | Supported | Dashboard, Workspace, Results, Risk Intelligence, Dependency Explorer, Evidence, History, Automation |
| Python, CSS, Go, Java, C/C++, `.d.ts`, docs/assets | Unsupported | Explicitly listed in `analysis_coverage.unsupported_files` |

---

## Architecture Overview

ChangeLens is structured as a shared Rust library (`src/lib.rs`) invoked identically by both the CLI and the Axum HTTP server:

```text
GitHub / Local Git Commits
        │
        ▼
Phase 1: Change Detection & Function Extraction (git.rs, diff.rs, parser.rs, lang_js.rs)
        │  Read committed blobs only → map old/new line ranges to function spans
        ▼
Phase 2: Conservative Dependency Graph & Reverse BFS (graph.rs, lang_js.rs, impact.rs)
        │  Deterministic BTreeMap/BTreeSet caller → callee graph + exact call-site evidence
        ▼
Phase 3: Risk Intelligence v2.1 & Confidence (scorer.rs, pipeline.rs)
        │  4-dimension review-priority score separated from static evidence confidence
        ▼
Phase 4 & 5: Axum API, GitHub OAuth & Webhook Automation (api.rs, github.rs, automation.rs)
        │  REST endpoints, bare snapshot cache, HMAC-SHA256 webhooks, background job queue
        ▼
Web UI (web/): React 19 · TypeScript · Vite · Tailwind v4 · React Flow · Recharts
```

- **Phase 2 specifications:** [`docs/phase2-architecture-r14.md`](docs/phase2-architecture-r14.md) and the lexical scoping amendment in [`docs/phase2-architecture-r15.md`](docs/phase2-architecture-r15.md).
- **Risk Intelligence v2.1 (`src/scorer.rs`, `src/pipeline.rs`):** Computes a deterministic `0..=100` heuristic **review-priority score** (`LOW` 0–24, `MEDIUM` 25–49, `HIGH` 50–74, `CRITICAL` 75–100, or `UNKNOWN` when evidence is unavailable):

  | Dimension | Weight | Summary |
  |---|---:|---|
  | `DependencyImpact` | 35 | Direct/indirect impacted callers and shortest-path BFS depth |
  | `ChangeComplexity` | 20 | Changed functions and added/deleted line counts |
  | `TestProtection` | 20 | Per-file static test association aggregation (static presence floor `10` per file; not runtime coverage) |
  | `ResolutionQuality` | 25 | Internal unresolved/unsupported/ambiguous ratio (external calls excluded from penalty) |

  Legacy v1 factor records (`DependencyFanOut` 35, `ImpactDepth` 25, `CodeChurn` 25, `TestProtection` 15) are also preserved for API compatibility.

- **Separate Analysis Confidence (`0..=100%`, `NONE`/`LOW`/`MEDIUM`/`HIGH`):** Measures static evidence completeness — *not* probability of bugs. Combines language coverage, factor availability, internal (non-external) resolution ratio, and match completeness. Confidence is capped at **`LOW`** when internal resolution is `<25%`, language coverage is `<50%`, or impact evidence is unavailable. When `analysis_status === "NoSupportedFiles"`, Risk remains **`UNKNOWN`**, completeness is **`0%`**, and confidence is **`0% NONE`**.
- **Intelligent GitHub Automation (`src/automation.rs`):** Verifies GitHub webhook deliveries with HMAC-SHA256 (`hmac`, `sha2`, and constant-time `subtle` crates), deduplicates delivery IDs, applies split per-source rate limiting, persists job state atomically outside locks, and recovers pending/interrupted jobs automatically on startup.

---

## Technology Stack

- **Backend:** Rust (edition 2024), Axum, Tokio, `git2` (`libgit2`), `tree-sitter` (`rust`, `javascript`, `typescript` 0.23), `reqwest` (`rustls-tls`), `serde`, `sha2`, `hmac`, `subtle`, `zeroize`
- **Frontend:** React 19, TypeScript 5.7, Vite 6, Tailwind CSS 4, `@xyflow/react` (React Flow), `@dagrejs/dagre`, TanStack Query, React Router 7, Recharts, Vitest, Testing Library

---

## Prerequisites

- **Rust** stable toolchain (edition 2024)
- **Windows:** MSVC C++ build tools (for bundled `libgit2` and `tree-sitter` C grammars)
- **Node.js** 18+ (22+ recommended) & **npm**

---

## Setup & Running

### 1. Clone & Build Backend

```bash
git clone https://github.com/sindhujamerugu/ChangeLens.git
cd ChangeLens
cargo build --release
```

Binaries produced (`.exe` suffix on Windows):
- `target/release/changelens` — CLI analyzer
- `target/release/changelens-server` — Axum HTTP API server

### 2. Start Backend Server

```bash
cargo run --release --bin changelens-server
```

Listens on `http://127.0.0.1:3000` by default.

### 3. Start Web UI

```bash
cd web
npm install
npm run dev
```

Vite runs at `http://127.0.0.1:5173` and proxies `/api` and `/health` to `http://127.0.0.1:3000`.

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `CHANGELENS_HOST` | `127.0.0.1` | API server bind host (non-loopback bind requires `CHANGELENS_ADMIN_TOKEN`) |
| `CHANGELENS_PORT` | `3000` | API server bind port |
| `CHANGELENS_MAX_CONCURRENCY` | `4` | Max concurrent blocking analysis tasks |
| `CHANGELENS_FRONTEND_URL` | `http://127.0.0.1:5173` | Frontend URL used after OAuth callback redirect |
| `CHANGELENS_CACHE_DIR` | `.changelens-cache` | Bare Git snapshot cache directory |
| `CHANGELENS_ADMIN_TOKEN` | *(unset)* | Optional on loopback; required on non-loopback binds to protect `/api/automation/*` with Bearer auth |
| `CHANGELENS_AUTOMATION_STORE` | *(default store file)* | Path for persistent automation repository/job state |
| `GITHUB_WEBHOOK_SECRET` | *(unset)* | Enables HMAC-SHA256 verification on `POST /api/github/webhook` (fails closed when unset) |
| `CHANGELENS_WEBHOOK_RATE_LIMIT_PER_MIN` | *(default)* | Per-source valid webhook rate limit |
| `CHANGELENS_WEBHOOK_INVALID_SIG_LIMIT_PER_MIN` | *(default)* | Separate per-source invalid-signature rate limit |
| `GITHUB_CLIENT_ID` | *(unset)* | Optional — enables GitHub OAuth sign-in for private repos |
| `GITHUB_CLIENT_SECRET` | *(unset)* | Optional — GitHub OAuth client secret |
| `GITHUB_OAUTH_REDIRECT_URI` | *(unset)* | Optional — must point to `/api/github/callback` (`https://`, or `http://127.0.0.1` / `localhost` for local dev) |

> **Security notes:** Public GitHub URLs work without OAuth credentials. When OAuth is configured, access tokens stay strictly in server-side memory behind an `HttpOnly; SameSite=Lax` session cookie — never persisted to frontend storage, logs, URLs, or `.git/config`. Merge commits require explicit parent selection rather than silently choosing a parent.

---

## CLI Usage

```bash
changelens --repo <path> --from <base-ref> --to <target-ref> [--no-graph] [--no-risk]
```

| Flag | Default | Description |
|---|---|---|
| `--repo` / `-r` | `.` | Path to the Git repository root |
| `--from` / `-f` | `HEAD~1` | Base (older) Git reference |
| `--to` / `-t` | `HEAD` | Target (newer) Git reference |
| `--no-graph` | `false` | Skip Phase 2 dependency graph construction and impact analysis |
| `--no-risk` | `false` | Skip Phase 3 risk evidence collection and scoring |

---

## API Endpoints

| Method | Path | Description |
|---|---|---|
| `GET` | `/health` | Server health and version |
| `GET` | `/api/github/status` | OAuth configuration and connection status |
| `GET` | `/api/github/auth/start` | Start GitHub OAuth flow |
| `GET` | `/api/github/callback` | GitHub OAuth callback (single-use CSRF state) |
| `POST` | `/api/github/logout` | Clear session and remove session-scoped snapshot cache |
| `GET` | `/api/github/repos` | List/search repositories for the signed-in user |
| `POST` | `/api/github/repo/discover` | Inspect a GitHub URL or `owner`/`repo`, branches, and latest commit comparison |
| `POST` | `/api/github/analyze` | Fetch bare snapshot and run full ChangeLens analysis on a GitHub commit pair |
| `POST` | `/api/github/webhook` | Receive signed GitHub `push` and `pull_request` webhook events |
| `GET` | `/api/automation/status` | Webhook configuration, queue counts, and persistence health |
| `GET` / `POST` | `/api/automation/repos` | List or connect monitored repositories |
| `PATCH` / `DELETE` | `/api/automation/repos/{owner}/{repo}` | Pause/resume or disconnect a monitored repository |
| `POST` | `/api/automation/repos/{owner}/{repo}/analyze` | Trigger a manual background analysis job |
| `GET` | `/api/automation/jobs` | List background analysis jobs |
| `GET` | `/api/automation/jobs/{id}` | Inspect a single job |
| `POST` | `/api/automation/jobs/{id}/cancel` | Cancel a pending or running job |
| `POST` | `/api/automation/jobs/{id}/retry` | Retry a failed/cancelled job |
| `POST` | `/api/repo/discover` | Legacy local Git repository discovery (rejects GitHub URLs with `400`) |
| `POST` | `/api/analyze` | Legacy local Git repository analysis (rejects GitHub URLs with `400`) |

Standard API request bodies are limited to 64 KiB; webhook payloads have their own dedicated limit.

---

## Known Limitations

- **Conservative static analysis:** External packages, dynamic dispatch, unknown receiver types, and ambiguous imports/re-exports remain explicitly listed in `unresolved_calls` rather than fabricated into edges. Zero resolved impacts alongside unresolved calls does **not** prove code is unaffected.
- **Rust limitations:** Closures (`|x| { … }`) and proc-macro generated functions (e.g. `#[async_trait]`, `#[derive(...)]`) are not expanded by `tree-sitter`.
- **JS/TS limitations:** Dynamic `import()`, computed `require()`, `tsconfig.json` `paths` aliases, class inheritance/`super` chains, non-`this` typed object method calls, and `.d.ts` declaration files are not resolved into call edges.
- **Unsupported languages:** Python, CSS/SCSS, Go, Java, C/C++, Markdown, JSON/YAML/TOML, and asset files are reported in `analysis_coverage.unsupported_files` and excluded from impact/risk calculations.
- **Risk & confidence semantics:** The `0..=100` risk score is a deterministic review-priority heuristic, not a calibrated probability of defects. `data_completeness_pct` measures availability of the four scoring factors, not percentage of repository code analyzed.
- **Test protection is static:** Static test-file association does not measure test execution, pass/fail status, or code coverage.
- **Single-node deployment:** Automation persistence uses a local file store and in-memory OAuth sessions; horizontally scaled multi-instance deployments are out of scope.

---

## Testing & Validation

**Backend (Rust):**

```bash
cargo fmt --all -- --check
cargo check
cargo test
cargo build --release
```

Latest verified Rust suite: **371 passing, 0 failed** (`314` lib unit tests, `28` CLI unit tests, `22` `tests/api.rs`, `5` `tests/automation.rs`, `2` `tests/cli.rs`).

**Frontend (`web/`):**

```bash
npm --prefix web run typecheck
npm --prefix web test
npm --prefix web run build
```

Latest verified frontend suite: **9 test files, 42 passing, 0 failed**.

---

## Project Structure

```text
src/
  lib.rs                   Library crate exports
  main.rs                  CLI entry point (thin wrapper around pipeline::analyze)
  bin/changelens-server.rs Axum HTTP API server entry point
  pipeline.rs              Shared Phases 1–3 orchestrator, coverage & per-file test protection
  git.rs                   Git diffs, blob reads, file enumeration, churn & local discovery
  diff.rs                  Interval-overlap matcher mapping line ranges to functions
  parser.rs                tree-sitter Rust parser, module declarations & R15 lexical scoping
  graph.rs                 Rust crate-root discovery, ownership & conservative call graph
  lang_js.rs               tree-sitter JS/JSX & TS/TSX parser and conservative call graph
  impact.rs                R14 two-pass shortest-path reverse BFS impact analysis
  scorer.rs                Pure, deterministic Risk Intelligence v2.1 scoring engine
  api.rs                   Axum routes, request validation, DTOs & error mapping
  github.rs                GitHub OAuth, REST discovery & bare snapshot fetcher
  automation.rs            HMAC-SHA256 webhooks, job queue, rate limiting & startup recovery
tests/
  api.rs                   API, coverage, JS/TS, GitHub-guard & concurrency integration tests
  automation.rs            Webhook signature, auth, dedup & recovery integration tests
  cli.rs                   End-to-end CLI binary tests
docs/
  phase2-architecture-r14.md  Frozen Phase 2 architecture specification
  phase2-architecture-r15.md  Lexical binding-scope amendment
web/                       React + TypeScript + Vite + React Flow frontend
build.rs                   Windows MSVC linker helper for bundled libgit2
```
