# ChangeLens — 5-Minute Interview Demonstration Guide

This script walks through a clear, reproducible 5-minute demonstration of ChangeLens using real repositories and honest static-analysis results.

---

## Before You Start (30 seconds prep)

1. Start the backend:
   ```bash
   cargo run --release --bin changelens-server
   ```
   Confirm `http://127.0.0.1:3000/health` returns `Online` (`v0.1.0`).
2. Start the frontend:
   ```bash
   npm --prefix web run dev
   ```
   Open `http://127.0.0.1:5173`.
3. Keep a second tab or local terminal ready for the offline fallback below.

---

## 5-Minute Walkthrough

### 0:00 – 0:45 | Problem & Core Principle
- **Say:** *"Normal git diffs tell reviewers which lines changed, not what depends on those lines or how trustworthy static analysis actually is. ChangeLens reads committed Git objects directly — never dirty working-tree edits — builds a conservative caller-to-callee graph with tree-sitter and petgraph, traces impacted callers with reverse BFS, and separates heuristic risk from analysis confidence."*
- Show the **Dashboard (`/`)** and point out the `Online · v0.1.0` badge and clean Indigo/Violet/Teal/Cyan layout.

### 0:45 – 1:45 | Connect GitHub Repo & Automatic Commit Discovery
- Go to **Analyze Repo (`/workspace`)**.
- Click **`Load sindhujamerugu/ChangeLens`** (or paste `https://github.com/sindhujamerugu/ChangeLens` and click **Load Repository**).
- Point out:
  - No local folder path or manual `HEAD~1` typing required.
  - Shows branch, latest commit, immediate parent commit, authors, timestamps, and explicit merge-commit safety policy.
  - Public URLs work immediately; OAuth badge honestly states `OAuth not configured (public URLs active)`.
- Click **Analyze Changes**.

### 1:45 – 2:45 | Changed Functions, Coverage & Unresolved Calls
- Lands on **Change Results (`/results`)**.
- Highlight:
  - **Partial Language Coverage banner** (`67/80` analyzed across Rust & TypeScript; `13` unsupported files explicitly listed, never silently dropped).
  - **Changed Files / Functions** (`80 / 275 fn`), **Resolved Impacts** (`1 direct`), **Unresolved / Skipped** (`7,085` unresolved calls clearly separated from verified edges).
  - Click the **Unresolved Calls** warning button or tabs to show *why* calls stayed unresolved instead of being guessed.

### 2:45 – 3:45 | Risk Intelligence v2.1 vs. Analysis Confidence
- Open **Risk Intelligence (`/risk`)**.
- Walk through the two separate concepts:
  - **Overall Risk Score (`42/100 MEDIUM`):** deterministic review-priority heuristic from 4 dimensions (`DependencyImpact 35`, `ChangeComplexity 20`, `TestProtection 20`, `ResolutionQuality 25`), plus criticality guardrails so averaging cannot hide severe blast radius.
  - **Analysis Confidence (`LOW` cap):** completely separate from risk. Explain why it was capped at `LOW` here (`<25%` internal non-external call resolution), and point out that external package calls are excluded from internal resolution penalties.

### 3:45 – 4:25 | Interactive Dependency Graph & Evidence
- Open **Dependency Explorer (`/explorer`)**.
- Toggle to **Full Dependency** mode to display the verified dependency graph (`239` nodes, `500` edges across `19` components in the real ChangeLens comparison).
- Click a node or switch to **Evidence (`/evidence`)** to show exact `SymbolId` identity and `file:line:col` call-site coordinates.
- Emphasize: *"Graph node IDs use the full SymbolId — never just the function name — so overloaded or same-named functions never collide."*

### 4:25 – 5:00 | Honesty on `NoSupportedFiles` + GitHub Automation
- Briefly show **Automation (`/automation`)**: webhook status (`Webhook Secret Not Set` fails closed honestly), monitored repositories, manual trigger, job history, retry/cancel, and explain HMAC-SHA256 verification + startup recovery.
- Optional 15-second bonus point: open the **History (`/history`)** entry for `sindhujamerugu/Scholarsync` (`150b872 → 7a9132d`) to show what happens on a Markdown-only commit — `1` changed file, `0` analyzed, `SCHOLARSHIP_REMOVAL_SUMMARY.md`, **`UNKNOWN`** risk, **`0%`** completeness, and no fabricated `LOW` risk or misleading Rust crate-root message.

---

## Fallback Demonstration (If GitHub API / Network Is Unavailable)

If live GitHub fetching fails or hits rate limits during an interview:

1. **Cached Browser History (zero network needed):**
   - Open **History (`/history`)** and click **Open Results** on a previously analyzed snapshot (`sindhujamerugu/ChangeLens` or `sindhujamerugu/Scholarsync`). All tabs, Risk Intelligence, Dependency Explorer, and Evidence work completely offline from the cached response.
2. **Local CLI Analysis (zero internet needed):**
   ```bash
   cargo run --release -- --repo . --from HEAD~1 --to HEAD
   ```
   Demonstrates the exact same `pipeline::analyze` Rust engine directly on this repository.
3. **Live Automated Test Suites:**
   ```bash
   cargo test --test automation
   npm --prefix web test
   ```
   Shows real RFC 4231 HMAC-SHA256 vectors, auth enforcement, startup recovery, `NoSupportedFiles` regressions, and UI correctness checks passing deterministically.
