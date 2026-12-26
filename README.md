# ChangeLens — Explainable Change-Impact Analyzer

ChangeLens compares two Git commits, identifies changed functions, builds a conservative caller-to-callee dependency graph, traces direct and indirect impacted callers via reverse shortest-path BFS, and computes an explainable review-priority risk assessment.

All analysis reads directly from committed Git objects — never from uncommitted working-tree edits — and unresolved calls are always reported separately rather than turned into guessed dependency edges.

---

## What is supported

| Capability | Status | Details |
|---|---|---|
| Rust (`.rs`) analysis | ✅ Supported | Frozen R14/R15 conservative analyzer (`src/parser.rs`, `src/graph.rs`, `src/impact.rs`) |
| JavaScript / JSX (`.js`, `.jsx`, `.mjs`, `.cjs`) | ✅ Supported | Separate `tree-sitter-javascript` 0.23 analyzer (`src/lang_js.rs`) |
| TypeScript / TSX (`.ts`, `.tsx`, `.mts`, `.cts`) | ✅ Supported | Separate `tree-sitter-typescript` 0.23 analyzer (`src/lang_js.rs`) |
| Honest analysis coverage reporting | ✅ Supported | `Complete`, `Partial`, `NoSupportedFiles`, `NoChanges` with explicit unsupported file list |
| Added, modified, deleted & renamed files | ✅ Supported | Old-side and new-side blob analysis with libgit2 rename detection |
| Dependency graph & reverse BFS impact | ✅ Supported | Two-pass shortest-path BFS with exact call-site coordinates |
| Explainable risk assessment (heuristic) | ✅ Supported | Fan-out, depth, 90-day churn, static test presence; `Unavailable`/`Partial` never faked as zero |
| Axum REST API + GitHub URL / OAuth workflow | ✅ Supported | Public GitHub URLs work without OAuth; private repos use server-side OAuth |
| Interactive web UI (`web/`) | ✅ Supported | React 19, TypeScript, Vite, React Flow, Recharts |
| Python, CSS, Go, Java, C/C++, `.d.ts`, docs/assets | ⚠ Unsupported | Explicitly listed in `analysis_coverage.unsupported_files` |

---

## Architecture overview

ChangeLens is organized as a shared Rust library (`src/lib.rs`) used identically by both the CLI and HTTP API:

- **Phase 1 — Change detection & function extraction** (`git.rs`, `diff.rs`, `parser.rs`, `lang_js.rs`): Diffs base and target commit trees, reads blobs directly from Git, and maps old-side / new-side changed line ranges to function spans.
- **Phase 2 — Dependency graph & BFS impact** (`graph.rs`, `lang_js.rs`, `impact.rs`): Builds a deterministic caller → callee graph with `BTreeMap`/`BTreeSet` ordering, lexical binding-scope shadowing checks, and exact source evidence. Follows [`docs/phase2-architecture-r14.md`](docs/phase2-architecture-r14.md) and the lexical scoping amendment in [`docs/phase2-architecture-r15.md`](docs/phase2-architecture-r15.md).
- **Phase 3 — Explainable risk scoring** (`scorer.rs`, `pipeline.rs`): Computes a deterministic `0..=100` heuristic **review-priority score** (not a probability of bugs) from four fixed-weight factors:

  | Factor | Weight | Nature |
  |---|---:|---|
  | Dependency fan-out | 35 | Measured fact (resolved impacted callers) |
  | Impact depth | 25 | Measured fact (longest shortest BFS path) |
  | Code churn (90-day window) | 25 | Measured fact (first-parent distinct commits, cap 500 inspected) |
  | Test protection | 15 | Heuristic (static test presence only — not execution or coverage) |

  Only `Available` factors contribute to the score and `data_completeness_pct`. When no supported files were analyzed (`NoSupportedFiles`), all four factors are marked `Unavailable`, yielding `score: null` and `level: Unknown`.
- **Phase 4 — Axum REST API & GitHub integration** (`api.rs`, `github.rs`, `src/bin/changelens-server.rs`): Exposes commit analysis, GitHub repository discovery, OAuth session handling, and legacy local repository endpoints.
- **Phase 5 — Web UI** (`web/`): Provides Workspace, Results, Interactive Dependency Explorer (Impact Paths, Full Dependency, Isolated Nodes, Unresolved Calls), Risk Intelligence, Code Evidence Explorer, and History views.

---

## Prerequisites

- **Rust** stable toolchain (edition 2024)
- **Windows:** MSVC C++ build tools (for bundled `libgit2` and `tree-sitter` C grammars)
- **Node.js & npm** (for running the `web/` frontend)

---

## Building

```bash
git clone https://github.com/sindhujamerugu/ChangeLens.git
cd ChangeLens
cargo build --release
```

Binaries produced (`.exe` suffix on Windows):
- `target/release/changelens` — CLI analyzer
- `target/release/changelens-server` — Axum HTTP API server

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

**Examples:**

```bash
# Compare the last two commits in the current repo
changelens

# Compare two branches or tags
changelens --repo /path/to/repo --from main --to HEAD

# Compare two commit SHAs without Phase 3 risk scoring
changelens --repo . --from abc1234 --to def5678 --no-risk

# Phase 1 changed-function report only
changelens --repo . --from v1.0.0 --to HEAD --no-graph
```

---

## Running the API Server & Web UI

### 1. Start the API server

```bash
cargo run --release --bin changelens-server
```

Listens on `http://127.0.0.1:3000` by default.

### 2. Start the frontend

```bash
cd web
npm install
npm run dev
```

Vite runs at `http://127.0.0.1:5173` and proxies `/api` and `/health` to the backend.

### Environment Variables

| Variable | Default | Purpose |
|---|---|---|
| `CHANGELENS_HOST` | `127.0.0.1` | API server bind host |
| `CHANGELENS_PORT` | `3000` | API server bind port |
| `CHANGELENS_MAX_CONCURRENCY` | `4` | Max concurrent blocking analysis tasks |
| `CHANGELENS_FRONTEND_URL` | `http://127.0.0.1:5173` | Frontend URL used after OAuth callback redirect |
| `CHANGELENS_CACHE_DIR` | `.changelens-cache` | Bare Git snapshot cache directory |
| `GITHUB_CLIENT_ID` | *(unset)* | Optional — enables GitHub OAuth sign-in for private repos |
| `GITHUB_CLIENT_SECRET` | *(unset)* | Optional — GitHub OAuth client secret |
| `GITHUB_OAUTH_REDIRECT_URI` | *(unset)* | Optional — must point to `/api/github/callback` (`https://`, or `http://127.0.0.1` / `localhost` for local dev) |

> **Security notes:** Public GitHub URLs work without OAuth credentials. When OAuth is configured, access tokens stay strictly in server-side memory behind an `HttpOnly; SameSite=Lax` session cookie — never persisted to frontend storage, logs, URLs, or `.git/config`. Merge commits require explicit parent selection rather than silently choosing a parent.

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
| `POST` | `/api/repo/discover` | Legacy local Git repository discovery (rejects GitHub URLs with `400 INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT`) |
| `POST` | `/api/analyze` | Legacy local Git repository analysis (rejects GitHub URLs with `400 INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT`) |

Request bodies are limited to 64 KiB.

---

## Known Limitations

- **Conservative static analysis:** External packages, dynamic dispatch, unknown receiver types, and ambiguous imports/re-exports remain explicitly listed in `unresolved_calls` rather than fabricated into edges. Zero resolved impacts alongside unresolved calls does **not** prove code is unaffected.
- **Rust limitations:** Closures (`|x| { … }`) and proc-macro generated functions (e.g. `#[async_trait]`, `#[derive(...)]`) are not expanded by tree-sitter.
- **JS/TS limitations:** Dynamic `import()`, computed `require()`, `tsconfig.json` `paths` aliases, class inheritance/`super` chains, non-`this` typed object method calls, and `.d.ts` declaration files are not resolved into call edges.
- **Unsupported languages:** Python, CSS/SCSS, Go, Java, C/C++, Markdown, JSON/YAML/TOML, and asset files are reported in `analysis_coverage.unsupported_files` and excluded from impact/risk calculations.
- **Risk score semantics:** The `0..=100` score is a review-priority heuristic, not a bug probability. `data_completeness_pct` measures availability of the four scoring factors, not percentage of repository code analyzed.

---

## Testing & Validation

**Backend (Rust):**

```bash
cargo fmt --check
cargo check
cargo test
cargo build --release
```

Current Rust suite: **331 passing** (`279` lib unit tests, `28` CLI tests, `22` API integration tests, `2` binary CLI tests).

**Frontend (`web/`):**

```bash
npm --prefix web run typecheck
npm --prefix web test
npm --prefix web run build
```

Current frontend suite: **5 test files, 31 passing**.

---

## Project Structure

```text
src/
  lib.rs                   Library crate exports
  main.rs                  CLI entry point (thin wrapper around pipeline::analyze)
  bin/changelens-server.rs Axum HTTP API server entry point
  pipeline.rs              Shared Phases 1–3 orchestrator & analysis coverage reporting
  git.rs                   Git diffs, blob reads, file enumeration, churn & local discovery
  diff.rs                  Interval-overlap matcher mapping line ranges to functions
  parser.rs                tree-sitter Rust parser, module declarations & R15 lexical scoping
  graph.rs                 Rust crate-root discovery, ownership & conservative call graph
  lang_js.rs               tree-sitter JS/JSX & TS/TSX parser and conservative call graph
  impact.rs                R14 two-pass shortest-path reverse BFS impact analysis
  scorer.rs                Pure, deterministic Phase 3 heuristic risk scoring engine
  api.rs                   Axum routes, request validation, DTOs & error mapping
  github.rs                GitHub OAuth, REST discovery & bare snapshot fetcher
tests/
  api.rs                   API, coverage, JS/TS, GitHub-guard & concurrency integration tests
  cli.rs                   End-to-end CLI binary tests
docs/
  phase2-architecture-r14.md  Frozen Phase 2 architecture specification
  phase2-architecture-r15.md  Lexical binding-scope amendment
web/                       React + TypeScript + Vite + React Flow frontend
build.rs                   Windows MSVC linker helper for bundled libgit2
```
