# ChangeLens — Real Repository Validation (Phase 4)

Validation performed against the **live Risk Intelligence Engine v2.1** (`http://127.0.0.1:3000`, release binary built from uncommitted Phase 3 changes) and frontend dev server (`http://127.0.0.1:5173`, HTTP `200`, `1,079` bytes).

> **Honesty notice:** No expected risk labels were fabricated, no risk thresholds were adjusted, no statistical accuracy percentages are claimed, and no files were committed or pushed.

## 1. Repositories & Comparisons Tested

| # | Repository | Source | Comparison | Commit Summary | Coverage Status |
|---|---|---|---|---|---|
| 1a | `ChangeLens` | Local (`/api/analyze`) | `5670757 → d08f52a` | `feat: add explainable risk assessment` | `Complete` (`4/4` files) |
| 1b | `ChangeLens` | Local (`/api/analyze`) | `11b1729 → 30825c2` | `fix: track lexical binding scopes in dependency analysis` | `Partial` (`2/3` files, 1 `.md`) |
| 1c | `ChangeLens` | Local (`/api/analyze`) | `30825c2 → 47988bb` | `Add GitHub integration and JavaScript TypeScript analysis` | `Partial` (`67/80` files, 13 unsupported) |
| 2 | `sindhujamerugu/FoodGuard-AI` | GitHub (`/api/github/analyze`) | `97576c4 → 04fc450` (`main`) | `feat: add RestaurantDashboard and ReviewerEscalations pages with tests` | `Partial` (`50/107` files, **43 Python** unsupported) |
| 3 | `sindhujamerugu/AI-Incident-Response-Agent` | GitHub (`/api/github/analyze`) | `caae06b → 0534a67` (`main`) | `Fix incident workflow and connect memory and runbooks` | `Partial` (`20/21` files, 1 `.css`) |

All 5 API calls returned **HTTP `200`**, and both `ResolutionMetrics` invariants held on every response:
- `total_call_sites == resolved_call_sites + ambiguous_call_sites + unsupported_call_sites + unresolved_call_sites` (`True` on 5/5)
- `unresolved_call_sites == external_call_sites + internal_unresolved_call_sites` (`True` on 5/5)

## 2. Cross-Repository Risk & Confidence Summary

| Comparison | Changed Files / Fns | Matched / Skipped | Direct / Indirect | Risk v1 | Risk v2.1 (Guardrail) | Confidence (Band) | Resolution Ratio (Non-Ext) |
|---|---:|---:|---:|---|---|---|---:|
| `ChangeLens` `5670757→d08f52a` | `4 / 81` | `81 / 1` | `1 / 1` (depth 2) | `25 Moderate` | **`43 MEDIUM`** (none) | `68% LOW` (`lang 100%`, `avail 100%`, `res 9%`, `match 99%`) | `9%` (`312 / 3,547`) |
| `ChangeLens` `11b1729→30825c2` | `2 / 27` | `27 / 4` | `1 / 0` (depth 1) | `18 Low` | **`43 MEDIUM`** (none) | `57% LOW` (`lang 67%`, `avail 100%`, `res 9%`, `match 87%`) | `9%` (`344 / 4,017`) |
| `ChangeLens` `30825c2→47988bb` | `67 / 275` | `281 / 49` | `1 / 0` (depth 1) | `15 Low` | **`31 MEDIUM`** (none) | `62% LOW` (`lang 84%`, `avail 100%`, `res 10%`, `match 83%`) | `10%` (`759 / 7,503`) |
| `FoodGuard-AI` `97576c4→04fc450` | `50 / 47` | `47 / 28` | `21 / 2` (depth 2) | `60 High` | **`59 HIGH`** (none) | `55% MEDIUM` (`lang 47%`, `avail 100%`, `res 31%`, `match 53%`) | `31%` (`895 / 2,851`) |
| `AI-Incident-Response-Agent` `caae06b→0534a67` | `20 / 128` | `106 / 71` | `9 / 1` (depth 2) | `63 High` | **`77 CRITICAL`** (none) | `64% LOW` (`lang 95%`, `avail 100%`, `res 15%`, `match 56%`) | `15%` (`143 / 950`) |

## 3. Four Dimension Breakdown (Risk v2.1)

| Comparison | DependencyImpact (w=35) | ChangeComplexity (w=20) | TestProtection (w=20) | ResolutionQuality (w=25) |
|---|---|---|---|---|
| `ChangeLens` `5670757→d08f52a` | `norm=26`, `contrib=9` (2 impacted, depth 2) | `norm=58`, `contrib=12` (`+80/1/0 fn`, `+3026/-3 lines`, churn 3) | `norm=60`, `contrib=12` (related tests exist, none changed) | `norm=41`, `contrib=10` (`312` res, `2,703` int-unres, `532` unsup, `0` ext) |
| `ChangeLens` `11b1729→30825c2` | `norm=15`, `contrib=5` (1 impacted, depth 1) | `norm=59`, `contrib=12` (`+23/4/0 fn`, `+695/-23 lines`, churn 4) | `norm=60`, `contrib=12` (related tests exist, none changed) | `norm=54`, `contrib=14` (`344` res, `3,054` int-unres, `619` unsup, `0` ext) |
| `ChangeLens` `30825c2→47988bb` | `norm=15`, `contrib=5` (1 impacted, depth 1) | `norm=60`, `contrib=12` (`+272/3/0 fn`, `+20072/-44 lines`, churn 5) | `norm=10`, `contrib=2` (inline + 6 assoc test files changed; floor 10) | `norm=48`, `contrib=12` (`759` res, `5,610` int-unres, `1,134` unsup, **`341` ext**) |
| `FoodGuard-AI` `97576c4→04fc450` | `norm=79`, `contrib=28` (23 impacted: 21 direct, 2 indirect, depth 2) | `norm=62`, `contrib=12` (`+34/13/0 fn`, `+3142/-115 lines`, churn 7) | `norm=20`, `contrib=4` (29 assoc test files, changed tests present) | `norm=60`, `contrib=15` (`895` res, `1,954` int-unres, `2` unsup, **`768` ext**, 57 unsup files) |
| `AI-Incident-Response-Agent` `caae06b→0534a67` | `norm=79`, `contrib=28` (10 impacted: 9 direct, 1 indirect, depth 2) | `norm=82`, `contrib=16` (`+72/34/22 fn`, `+2559/-2661 lines`, churn 2) | `norm=100`, `contrib=20` (no detectable automated tests) | `norm=51`, `contrib=13` (`143` res, `807` int-unres, `0` unsup, **`251` ext**, 71 skipped) |

## 4. Verified Dependency Impact Findings

- **`ChangeLens` `5670757→d08f52a`**: Correctly identifies `src/main.rs::run_to_writer` (direct, 1 hop) and `src/main.rs::main` (indirect, 2 hops) via R15 lexical scope tracking. Zero false-positive edges observed.
- **`ChangeLens` `11b1729→30825c2`**: Correctly identifies `src/parser.rs::parser::parse_file_full` as directly impacted (1 hop).
- **`ChangeLens` `30825c2→47988bb`**: Identifies `src/main.rs::main` (direct, 1 hop); `341` external JS/TS package calls cleanly separated from `5,951` unresolved calls.
- **`FoodGuard-AI` `97576c4→04fc450`**: Identifies **23 impacted functions** (`21` direct, `2` indirect), including `AdminDashboard`, `ComplaintCreate`, `ComplaintWizard`, `ComplaintsList`, `FeedbackForm`, `ReportCreate`, and `RestaurantCreatePage`. **`768` external package calls** were cleanly excluded from internal resolution penalties, raising internal resolution ratio to `31%`.
- **`AI-Incident-Response-Agent` `caae06b→0534a67`**: Identifies **10 impacted functions** (`9` direct, `1` indirect), including `App`, `AssignModal`, `IncidentRow`, `ResolveModal`, `ApprovalModal`, and `RecommendationCard`. Verified exact call-site edge:
  - `frontend/src/pages/DashboardPage.jsx::DashboardPage → frontend/src/services/api.js::getIncidents` at `frontend/src/pages/DashboardPage.jsx:39:5`.

## 5. Suspicious / Incorrect Predictions & Root Causes

| # | Severity | Finding | Verified Evidence |
|---|---|---|---|
| 1 | **High** | **Risk underestimation on large mixed commit (`ChangeLens` `30825c2→47988bb`)**: A `67`-file, `275`-function, `+20,072`-line commit scored **`31 MEDIUM`** — *lower* than the `2`-file `11b1729→30825c2` fix (`43 MEDIUM`). | `TestProtection` dropped globally from `60` to `10` because 6 changed test files (`tests/api.rs` + 5 Vitest files) matched changed tokens/stems across the diff, granting the strongest possible test score to the entire 275-function commit (including untested files like `src/github.rs` and `src/lang_js.rs` internals). |
| 2 | **High** | **`summary_explanation` prints total `unresolved_call_count` instead of `internal_unresolved_call_count`**: Contradicts `ResolutionQuality` dimension text on external-heavy repos. | In `FoodGuard-AI`, `ResolutionQuality` correctly says `1954 internal unresolved, 768 external (not penalized)`, while `summary_explanation` says `2724 unresolved call(s)`. Same mismatch on `AI-Incident-Response-Agent` (`1058` vs `807`) and `ChangeLens` (`3235` vs `2703`). |
| 3 | **Medium** | **`FoodGuard-AI` reports `55% MEDIUM` confidence despite `53%` unanalyzed Python files**: Over half of changed files (`43` Python + `14` docs/config) are outside supported analyzers. | Once `768` external calls were excluded, `resolution_ratio_pct` rose to `31%` (bypassing the `<25%` LOW cap), and `is_partial_coverage` only caps confidence at `MEDIUM` even when `language_coverage_pct < 50%` (`47%`). |
| 4 | **Medium** | **`SyntaxError` parse diagnostics do not lower `AnalysisConfidence`**: JSX/TSX files with Tree-sitter syntax errors still contribute `lang=95%` and `avail=100%`. | `FoodGuard-AI` emitted **`5` `SyntaxError` diagnostics** (`ReviewerComplaintDetail.tsx`, `ReviewerComplaintsList.tsx`, `ReviewerReportDetail.tsx`, `ReviewerReportsList.tsx`, `ReviewerRestaurants.tsx`); `AI-Incident-Response-Agent` emitted **`9` `SyntaxError` diagnostics** (`CreateIncidentModal.jsx`, `ResolveModal.jsx`, `ApprovalModal.jsx`, `RecommendationCard.jsx`, `MemoryDetailDrawer.jsx`, `IncidentDashboard.jsx`, `ProjectUpload.jsx`, `RunbookModal.jsx`, `InvestigationPage.jsx`). |
| 5 | **Medium** | **`PossibleLocalShadow` dominates React i18n repos (`998` / `36.7%` of unresolved calls in `FoodGuard-AI`)**: Conservative, not a false-positive edge, but inflates internal unresolved count. | Repeated calls to `t(...)` from `const { t } = useTranslation()` in `AIAnalysisCard.tsx`, `AIDisclaimer.tsx`, etc. are classified as `PossibleLocalShadow`. |
| 6 | **Low/Medium** | **`changed_functions` vs `matched_changed_functions` count divergence and test-file `NotFound` entries**: | `ChangeLens` `30825c2→47988bb` shows `275` changed vs `281` matched (`46` `NotFound`, e.g. `tests/api.rs` test functions excluded from the R14 graph); `AI-Incident-Response-Agent` shows `128` changed vs `106` matched (`15` `NotFound`, e.g. nested arrow handlers `handleClose`, `handleSubmit`, `reset`, `upd`). |

### False Positives vs False Negatives
- **False-positive resolved edges observed:** `0` across spot-checked edges (conservative resolution rules held strictly; `ambiguous_call_sites == 0` across all 5 runs).
- **Potential false negatives (missed callers / impact):**
  - **Rust (`ReceiverTypeUnknown`: `2,293`–`4,648` calls)** and **`UnsupportedBindingForm` (`358`–`689`)**: method calls on non-`self` receivers remain unlinked.
  - **`FoodGuard-AI` Python backend (`43` files)**: completely unanalyzed — any backend API impact caused by frontend/contract changes is invisible.
  - **JS/TS `SyntaxError` files (`5` in FoodGuard-AI, `9` in AI-Incident-Response-Agent)**: symbols inside error regions may be omitted.
  - **Rust external crates (`std::`, `serde::`, `tokio::`)**: still counted in `internal_unresolved_call_sites` because offline snapshots lack Cargo dependency metadata.

## 6. Recommended Fixes (Prioritized, Not Yet Applied)

1. **Fix `build_summary_explanation` (`src/scorer.rs`)**: Print `internal_unresolved_call_count` separately from `external_call_count` and `unsupported_call_count` so summary text matches `ResolutionQuality`.
2. **Per-file test protection aggregation (`src/pipeline.rs` / `src/scorer.rs`)**: Instead of granting `TestProtection = 10` to an entire 67-file diff when *any* associated test changes, compute protection per changed source file (or weight by fraction of changed production files with associated tests changed).
3. **Cap `ConfidenceBand` at `LOW` when `language_coverage_pct < 50%`**: Prevents `FoodGuard-AI` (43 unanalyzed Python files) from claiming `MEDIUM` confidence.
4. **Incorporate `SyntaxError` diagnostics into `AnalysisConfidence`**: Lower confidence when analyzed files emit parse/syntax diagnostics (`5/50` in FoodGuard-AI; `9/20` in AI-Incident-Response-Agent).
5. **Filter `tests/` from `match_completeness_pct` denominator (or report test functions separately)**: Prevents R14-excluded `tests/api.rs` functions from inflating `NotFound` counts and skewing match completeness.
6. **Investigate Tree-sitter JSX/TSX `SyntaxError` files**: Inspect the 9 JSX files in `AI-Incident-Response-Agent` and 5 TSX files in `FoodGuard-AI` to confirm whether they are grammar-version quirks or real syntax issues.

## 7. Frontend & API Verification Status

- **Backend API (`http://127.0.0.1:3000`)**: `/health` and all 5 real repository analyses returned HTTP `200` with valid Risk v2.1 DTOs, additive `external_call_sites`/`internal_unresolved_call_sites` fields, and `guardrail_applied`.
- **Frontend (`http://127.0.0.1:5173`)**: Responded HTTP `200`; `typecheck`, Vitest (`7` files / `37/37` passed), and `vite build` all exited `0` (verified in Phase 3).
- **Automated browser screenshot QA**: **Blocked** (`%LOCALAPPDATA%\Google\Chrome\User Data\DevToolsActivePort` not active), so live visual rendering verification in a headless/attached browser is not claimed as passed.

## 8. Test Suite Status

No source files were modified during Phase 4 validation (only this report was created). Latest passing validation from Phase 3:
- `cargo fmt --all -- --check`: exit `0`
- `cargo check`: exit `0` (0 warnings)
- `cargo test`: exit `0` (`356` passed; `0` failed)
- `cargo build --release`: exit `0`
- `npm --prefix web run typecheck`, `npm --prefix web test` (`37/37`), `npm --prefix web run build`: all exit `0`
