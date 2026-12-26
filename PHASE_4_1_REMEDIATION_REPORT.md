# ChangeLens — Phase 4.1 Real-World Risk Accuracy Remediation Report

All five prioritized findings from [REAL_REPOSITORY_VALIDATION.md](REAL_REPOSITORY_VALIDATION.md) have been inspected, remediated minimally without breaking Risk v1 compatibility or API contracts, regression-tested, and re-validated against the same 5 real repository comparisons.

> **Honesty notice:** No risk thresholds were adjusted for appearance, no accuracy percentages are fabricated, no UI redesign was performed, and no files have been committed or pushed.

## 1. Fixes Implemented

### Priority 1 — Per-File Test Protection Aggregation (`src/pipeline.rs`, `src/scorer.rs`)
- Added `PerFileTestProtection` and `collect_per_file_test_protection(...)`, excluding test files from the changed **production** source-file denominator.
- For each changed production file, associates only test files matching **that file's** language, non-generic stem, or non-generic changed function names, and checks whether those associated test files changed in this diff.
- Aggregates per-file scores (`10` inline+assoc changed floor, `20` changed assoc/inline, `40` inline+assoc static only, `60` static only, `80` none detected, `100` no repo tests) via deterministic half-up mean.
- Preserves `EvidenceStatus::Unavailable` for test-only diffs (`total_production_files == 0`).
- Risk v1 (`score_from_signals` + `collect_test_protection_signal`) remains untouched.

### Priority 2 — Reconciled Summary Explanation (`src/scorer.rs`)
- Updated `build_summary_explanation` to consume the exact partitioned resolution counts (`internal_unresolved_call_count`, `ambiguous_call_count`, `unsupported_call_count`, `external_call_count`) plus `total_files_with_syntax_errors` / `changed_files_with_syntax_errors`.
- Every summary now reconciles directly with `ResolutionQuality` and `graph_stats.resolution_metrics` (no longer summing external + unsupported + internal calls into one `"unresolved"` figure).

### Priority 3 — Language Coverage Confidence Cap (`src/scorer.rs`)
- Documented explicit denominator: `language_coverage_pct = analyzed_changed_files / total_changed_files` (half-up rounded).
- Added a `LOW` confidence cap when `language_coverage_pct < 50%`, keeping the numeric risk score completely independent.
- Verified exact boundary tests at `49%` (`LOW`), `50%` (`MEDIUM`), and `51%` (`MEDIUM`).

### Priority 4 — Syntax Diagnostics & Confidence (`src/pipeline.rs`, `src/scorer.rs`)
- Deduplicated `coverage.diagnostics` by unique file path, counting strictly `SyntaxError`, `ParseError`, and `UnreadableFile` (never warnings or unsupported-language notices).
- Computed `clean_language_coverage_pct` (changed analyzed files minus changed syntax-error files) inside `AnalysisConfidence`.
- Emits explicit `confidence.reasons` and `limitations` entries when snapshot files fail clean parsing, capping confidence at `MEDIUM` for any syntax error and `LOW` when `>= 25%` of changed analyzed files have syntax/parse errors.

### Priority 5 — Diagnostic Noise Investigation (No Unsafe Suppression)
- **React `useTranslation` `PossibleLocalShadow` (`998` calls in `FoodGuard-AI`):** Confirmed as a genuine conservative analyzer limitation — `const { t } = useTranslation()` binds a local runtime identifier pointing to an external package hook (`react-i18next`). No broad name-based suppression was added.
- **R14-excluded `tests/api.rs` `NotFound` entries (`ChangeLens` `30825c2 → 47988bb`):** Confirmed as expected behavior of frozen R14 §3.2 (`build_graph` excludes `tests/` from the dependency graph while Phase 1 extracts changed test functions). Preserved unchanged for R14/API compatibility.

## 2. Before vs After — Real Repository Comparisons

| Comparison | Risk v2 (Before → After) | TestProtection (Before → After) | Confidence (Before → After) | Syntax-Error Files (Total / Changed) | Risk v1 (Preserved) |
|---|---|---|---|---|---|
| `ChangeLens` `5670757→d08f52a` | `43 MEDIUM` → **`43 MEDIUM`** | `60` → **`60`** (`4` prod files: `0` changed, `4` static) | `68% LOW` → **`68% LOW`** (`lang 100%`) | `0 / 0` | `25 Moderate` |
| `ChangeLens` `11b1729→30825c2` | `43 MEDIUM` → **`43 MEDIUM`** | `60` → **`60`** (`2` prod files: `0` changed, `2` static) | `57% LOW` → **`57% LOW`** (`lang 67%`) | `0 / 0` | `18 Low` |
| `ChangeLens` `30825c2→47988bb` | `31 MEDIUM` → **`42 MEDIUM`** | `10` → **`64`** (`61` prod files: `15` changed, `3` static, `43` none) | `62% LOW` → **`62% LOW`** (`lang 84%`) | `0 / 0` | `15 Low` |
| `FoodGuard-AI` `97576c4→04fc450` | `59 HIGH` → **`63 HIGH`** | `20` → **`42`** (`42` prod files: `25` changed, `5` static, `12` none) | `55% MEDIUM` → **`55% LOW`** (`lang 47% < 50%` cap) | `5 / 2` | `60 High` |
| `AI-Incident-Response-Agent` `caae06b→0534a67` | `77 CRITICAL` → **`77 CRITICAL`** | `100` → **`100`** (`20` prod files, no repo tests) | `64% LOW` → **`62% LOW`** (`9` syntax errors, `2` changed) | `9 / 2` | `63 High` |

### Why Each Score / Band Changed
- **`ChangeLens` `30825c2→47988bb` (`31 → 42`):** Per-file test protection stopped 6 matching test files from granting `10/100` across all 61 changed production files (`43` had no detected tests).
- **`FoodGuard-AI` (`59 → 63`, confidence `MEDIUM → LOW`):** Per-file aggregation raised `TestProtection` from `20` to `42` (12 of 42 production files lacked detected tests), and `language_coverage_pct = 47% < 50%` now correctly caps confidence at `LOW`.
- **`AI-Incident-Response-Agent` (confidence `64% → 62%`):** Cleanly parsed changed-file coverage dropped from `20/21` (`95%`) to `18/21` (`86%`) due to `2` changed JSX files emitting `SyntaxError` diagnostics.
- **`ChangeLens` `5670757→d08f52a` & `11b1729→30825c2`:** Numeric scores stayed stable at `43 MEDIUM`, while `summary_explanation` now accurately splits `internal unresolved`, `unsupported`, and `external` calls.

### Sample Reconciled `summary_explanation` Outputs
- **`FoodGuard-AI`**: `HIGH Risk: 47 changed function(s) (34 added, 13 modified, 0 deleted) affected 23 downstream caller(s) (21 direct, 2 indirect, max depth 2 hop(s)). Analysis confidence is LOW (55%): 1954 internal unresolved, 0 ambiguous, 2 unsupported, 768 external call(s) (not penalized); 57 unsupported file(s); 5 file(s) with syntax/parse errors (2 changed); additional manual review is recommended.`
- **`AI-Incident-Response-Agent`**: `CRITICAL Risk: 128 changed function(s) (72 added, 34 modified, 22 deleted) affected 10 downstream caller(s) (9 direct, 1 indirect, max depth 2 hop(s)). Analysis confidence is LOW (62%): 807 internal unresolved, 0 ambiguous, 0 unsupported, 251 external call(s) (not penalized); 1 unsupported file(s); 9 file(s) with syntax/parse errors (2 changed); additional manual review is recommended.`

## 3. Regression Tests Added (`src/scorer.rs`)
- `p41_per_file_test_protection_prevents_large_mixed_diff_distortion`
- `p41_test_only_diff_marks_per_file_test_protection_unavailable`
- `p41_summary_explanation_reconciles_internal_unsupported_and_external_calls`
- `p41_language_coverage_caps_confidence_at_49_vs_50_vs_51`
- `p41_syntax_error_diagnostics_lower_confidence_and_cap_band`

## 4. Verification Results
- `cargo fmt --all -- --check`: **exit 0**
- `cargo check`: **exit 0** (0 warnings)
- `cargo test`: **exit 0** (**361 passed; 0 failed**: lib `309`, bin `28`, `tests/api.rs` `22`, `tests/cli.rs` `2`)
- `cargo build --release`: **exit 0**
- `git diff --check`: **exit 0**
- `npm --prefix web run typecheck`: **exit 0**
- `npm --prefix web test`: **exit 0** (**7 files, 37/37 passed**)
- `npm --prefix web run build`: **exit 0** (`8.56s`)
- Live servers running: updated release API on `http://127.0.0.1:3000`, Vite frontend on `http://127.0.0.1:5173`.
