# ChangeLens Architecture

This document describes the implemented architecture of **ChangeLens** — a conservative, explainable static change-impact and risk-intelligence platform for Rust, JavaScript/JSX, and TypeScript/TSX repositories.

For the frozen Phase 2 Rust resolution rules, see [`phase2-architecture-r14.md`](phase2-architecture-r14.md) and the lexical binding-scope amendment in [`phase2-architecture-r15.md`](phase2-architecture-r15.md).

---

## 1. High-Level System Architecture

ChangeLens shares a single Rust library crate (`src/lib.rs`) across both the CLI binary (`src/main.rs`) and the Axum HTTP API server (`src/bin/changelens-server.rs`). Neither the API nor the UI re-implements static analysis or risk scoring.

```mermaid
flowchart TB
    User["Developer / Browser"] --> UI["React 19 Web UI (web/)"]
    GH["GitHub Webhooks (push / pull_request)"] --> Webhook["POST /api/github/webhook"]
    UI -->|"/api/* & /health (Vite proxy)"| API["Axum HTTP Server (src/api.rs)"]
    CLI["CLI (src/main.rs)"] --> Pipeline["Shared Pipeline (src/pipeline.rs)"]
    API -->|"spawn_blocking + Semaphore"| Pipeline
    API --> GitHub["GitHub Integration (src/github.rs)"]
    Webhook --> Auto["Automation Engine (src/automation.rs)"]
    Auto -->|"Background tokio task + startup recovery"| Pipeline
    GitHub -->|"REST API + Bare Git Snapshots"| Cache[("Bare Snapshot Cache")]
    Cache --> Pipeline
    Pipeline --> Git["Git & Diff (src/git.rs, src/diff.rs)"]
    Pipeline --> Rust["Rust Analyzer (src/parser.rs, src/graph.rs)"]
    Pipeline --> JS["JS/TS Analyzer (src/lang_js.rs)"]
    Rust --> Impact["Reverse BFS (src/impact.rs)"]
    JS --> Impact
    Impact --> Scorer["Risk Engine v2.1 (src/scorer.rs)"]
```

---

## 2. End-to-End Analysis Data Flow

```mermaid
sequenceDiagram
    participant U as React UI / CLI
    participant A as Axum API (api.rs)
    participant G as GitHub / git2
    participant P as Pipeline (pipeline.rs)
    participant T as Tree-sitter + Graph
    participant B as Reverse BFS (impact.rs)
    participant S as Scorer (scorer.rs)

    U->>A: POST /api/github/analyze (repo, branch, base, target)
    A->>A: Validate inputs + acquire owned Semaphore permit
    A->>G: Fetch/update bare Git snapshot
    A->>P: tokio::task::spawn_blocking(pipeline::analyze)
    P->>G: Diff base vs target commit trees (blobs only, no working tree)
    P->>P: Classify supported vs unsupported files & coverage status
    P->>T: Parse Rust (.rs) and JS/JSX/TS/TSX blobs with tree-sitter 0.23
    T-->>P: Changed functions, SymbolIds, DiGraph edges, unresolved calls
    P->>B: Two-pass reverse shortest-path BFS from matched changed nodes
    B-->>P: Direct (1-hop), indirect (2+-hop) callers & CallStep paths
    P->>S: Score v1 factors + Risk Intelligence v2.1 + Analysis Confidence
    S-->>P: Deterministic report + caveats + limitations
    P-->>A: AnalysisReport (permit dropped automatically)
    A-->>U: JSON DTO response
```

---

## 3. Core Subsystems

### 3.1 Frontend (`web/`)
- **Stack:** React 19, TypeScript 5.7, Vite 6, Tailwind CSS 4, React Router 7, TanStack Query, `@xyflow/react` (React Flow), `@dagrejs/dagre`, Recharts.
- **Pages (8 routes):**
  1. Dashboard (`/`) — hero banner, active repo context, coverage banner, Risk/Confidence/Surface/Resolution KPIs, recent repos & activity.
  2. Workspace (`/workspace`) — GitHub repository-first workflow (public URLs without OAuth; OAuth repo browser when configured), automatic latest-two-commit discovery, merge-commit explicit parent selection.
  3. Results (`/results`) — changed files/functions, matched/direct/indirect/unresolved/skipped/diagnostics tabs, search & filters, explicit `NoSupportedFiles` explanation.
  4. Risk Intelligence (`/risk`) — radial SVG risk gauge, separate Analysis Confidence card, 4 v2.1 dimensions, drivers, legacy v1 factors, historical validation note.
  5. Dependency Explorer (`/explorer`) — interactive React Flow graph with 4 modes (`Impact Paths`, `Full Dependency`, `Isolated Nodes`, `Unresolved Calls`), adaptive Dagre layout, node inspector, zoom/pan/fit controls.
  6. Code Evidence (`/evidence`) — browse full `SymbolId` identities, `file:line:col` spans, hop chains, and unresolved/skipped evidence.
  7. History (`/history`) — `localStorage`-persisted snapshots with 256 KiB per-entry size safeguard, **Open Results**, **Re-run**, delete, clear.
  8. Automation (`/automation`) — webhook status, connected repos, connect/pause/resume/disconnect, manual analyze, job list with retry/cancel.
- **Graph Identity Correctness:** React Flow node IDs are derived from the full `SymbolIdDto` identity fields (`getSymbolIdentityKey`), never display name alone. Multiple matched targets connect via a neutral `"Matched Change Set"` sink instead of inventing edges.

### 3.2 Rust Backend (`src/`)
- **`src/lib.rs`:** Library crate exporting the full analysis engine.
- **`src/main.rs`:** Thin CLI wrapper (`--repo`, `--from`, `--to`, `--no-graph`, `--no-risk`) calling `pipeline::analyze`.
- **`src/bin/changelens-server.rs`:** Configures host/port/concurrency, initializes `AppState` (GitHub + automation), runs startup job recovery, serves Axum with graceful shutdown.
- **`src/api.rs`:** Request validation, 64 KiB JSON body limit (separate limit for webhooks), exact HTTP rejection status preservation (`400` / `413` / `415`), owned `Semaphore` permit moved into `spawn_blocking` so client disconnects cannot leak concurrency permits.

### 3.3 GitHub Repository Integration (`src/github.rs`)
- Validates GitHub URLs (`owner`/`repo`), branch names, and commit SHAs against injection/unsafe inputs.
- **Public repos:** Discovered and cloned as bare snapshots with zero OAuth credentials.
- **Private repos (OAuth):** Server-side OAuth code exchange via `reqwest` (`rustls-tls`); single-use CSPRNG CSRF state (`getrandom`); access tokens kept strictly in server memory behind `HttpOnly; SameSite=Lax` session cookies (never sent to frontend storage, logs, URLs, or `.git/config`); LRU session eviction and TTL expiration.
- **Merge commit policy:** Explicitly requires the user to choose a parent commit rather than silently picking parent 1.

### 3.4 Git Snapshot & Commit Comparison (`src/git.rs`, `src/diff.rs`)
- Uses `git2` (`libgit2`) to read committed tree blobs directly — **uncommitted working-tree edits are never inspected**.
- Detects Added, Modified, Deleted, and Renamed files with old-side and new-side changed line ranges.
- `diff.rs` uses interval-overlap matching to map changed line ranges to function spans.
- `compute_file_churn` walks first-parent commit history anchored to the target commit timestamp (90-day window, cap `500` inspected commits), handling non-monotonic Git timestamps without premature early stopping.

### 3.5 Tree-sitter Parsing
- **Rust (`src/parser.rs`):** `tree-sitter` 0.23 + `tree-sitter-rust` 0.23. Extracts functions, impl/trait methods, `mod` declarations, `#[path]` attributes (AST-based, not substring matching), `use` trees (preserving `PathAnchor`: `Crate`, `SelfMod`, `Super`, external), `#[cfg(test)]` items, and R15 per-call-site lexical binding-scope snapshots (`CallSiteBindingState`).
- **JS/JSX & TS/TSX (`src/lang_js.rs`):** Separate `tree-sitter-javascript` 0.23 and `tree-sitter-typescript` 0.23 analyzer. Extracts declarations, imports/exports/aliases/re-exports, `tsconfig` JSONC paths, and `this.` method calls conservatively while separating external package calls (`JsResolution::UnresolvedExternal`) from internal unresolved calls.

### 3.6 Dependency Graph Construction with `petgraph` (`src/graph.rs`)
- Uses **`petgraph::graph::{DiGraph, NodeIndex}`** (`petgraph = "0.6"`, `default-features = false, features = ["graphmap"]`).
- Graph direction is strictly **`caller → callee`**.
- Every resolved edge stores exact `CallSite` source evidence (`file`, line/column range).
- Deterministic ordering via `BTreeMap` / `BTreeSet` ensures identical output across repeated runs.
- Ambiguous targets, unknown receiver types, closures, shadowed identifiers, and external calls remain explicitly in `unresolved_calls` — never invented into edges.

### 3.7 Reverse BFS Impact Analysis (`src/impact.rs`)
- Traverses incoming edges (`petgraph::Direction::Incoming`) from matched changed nodes to discover callers upstream.
- Two-pass shortest-path BFS preserves exact minimum hop distances, deterministic tie-breaking, cycle safety, and deduplicated `PredEntry` / `CallStep` paths back to changed functions.
- Direct impact = `hop_distance == 1`; Indirect impact = `hop_distance >= 2`.
- Deleted/old-side-only changed functions are never fabricated into new-side nodes; they are recorded as `SkippedChanged { reason: FunctionDeletedOrMoved }`.

### 3.8 Risk Intelligence v2.1 & Confidence (`src/scorer.rs`)
- Pure, deterministic, integer-arithmetic scoring engine (zero I/O).
- Produces both legacy v1 `RiskAssessment` and **Risk Intelligence v2.1** (`RiskIntelligenceReport`) with **Analysis Confidence** reported separately.
- Full formula details are documented in [`RISK_ENGINE.md`](RISK_ENGINE.md).

### 3.9 GitHub Webhook Automation, Persistence & Recovery (`src/automation.rs`)
- **Supported webhook events:** `push`, `pull_request` (`opened`, `synchronize`, `reopened`).
- **Cryptographic verification:** HMAC-SHA256 using audited `sha2` 0.10, `hmac` 0.12, and constant-time `subtle` 2 crates (RFC 4231 test vectors 1, 2, 3 verified). Secret handling uses `zeroize` 1 and fails closed when `GITHUB_WEBHOOK_SECRET` is unset.
- **Abuse protection:** Split per-source rate limiters (isolating invalid-signature floods from valid deliveries) and post-parse delivery-ID deduplication so malformed payloads do not poison delivery IDs.
- **Authentication:** Optional on loopback; fail-closed on non-loopback binds unless `CHANGELENS_ADMIN_TOKEN` is set. Protects `/api/automation/*` via constant-time Bearer token or OAuth session ownership checks.
- **Persistence & startup recovery:** Atomic file writes performed outside `RwLock` with error propagation (never silently dropped). On server restart, `recover_jobs_on_startup` sweeps persisted state idempotently to requeue pending jobs and safely recover interrupted running jobs while honoring retry caps.

---

## 4. API Communication Summary

- Vite dev server proxies `/api` and `/health` to `http://127.0.0.1:3000`.
- All JSON DTOs are typed in `web/src/types/api.ts` matching `src/api.rs`.
- Centralized client (`web/src/lib/api-client.ts`) supports abort/cancellation signals and maps structured backend error codes cleanly into UI panels.
- Standard request body limit: **64 KiB** (separate webhook body limit).
- Concurrency bounded by `CHANGELENS_MAX_CONCURRENCY` (default `4`).
