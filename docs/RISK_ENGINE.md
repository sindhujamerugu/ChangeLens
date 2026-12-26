# ChangeLens Risk Engine & Analysis Confidence (v2.1)

This document accurately reflects the implemented scoring logic in [`src/scorer.rs`](../src/scorer.rs) and evidence collection in [`src/pipeline.rs`](../src/pipeline.rs).

> **Core semantics:** The `0..=100` risk score is a **deterministic heuristic review-priority indicator**, **not** a statistically calibrated probability of a defect, safety rating, or code-quality grade. **Analysis Confidence** is measured independently and reflects static evidence completeness only.

All integer divisions use deterministic half-up rounding:

```text
round_div(num, den) = (num + den / 2) / den
linear_cap_score(value, cap) = round_div(min(value, cap) * 100, cap)
```

---

## 1. Risk Intelligence v2.1 — Four Dimensions & Default Weights

| Dimension | Default Weight | Status Rule | Purpose |
|---|---:|---|---|
| `DependencyImpact` | **35** | `Unavailable` if no changed functions matched graph nodes | Unified blast radius + propagation depth (no double-counting) |
| `ChangeComplexity` | **20** | `Available` with complete 90-day churn; `Partial` otherwise | Size and churn of the code change |
| `TestProtection` | **20** | `Unavailable` if test discovery failed or 0 production files changed | Per-file static test presence (not runtime coverage) |
| `ResolutionQuality` | **25** | `Unavailable` if 0 internal calls, 0 unsupported files, and 0 skipped | Uncertainty from unresolved internal calls, unsupported files, and skipped matches |
| **Total** | **100** | Usable weight must be `>= 35` to emit a numeric score | Re-normalized across usable dimensions |

---

## 2. Exact Dimension Calculations

### A. `DependencyImpact` (Weight 35)
- `weighted_callers = 2 * direct_impacted_count + indirect_impacted_count`
- `blast_norm = linear_cap_score(weighted_callers, 16)`
- `depth_norm = linear_cap_score(max_impact_depth, 5)` (`DEPTH_CAP = 5`)
- `normalized_score = round_div(blast_norm * 65 + depth_norm * 35, 100)`

If `!input.impact_available` (no changed functions uniquely matched graph nodes), `DependencyImpact` is marked `Unavailable` — never measured as `0`.

### B. `ChangeComplexity` (Weight 20)
- `fn_weight = added + 2 * modified + 3 * deleted`
- `fn_norm = linear_cap_score(fn_weight, 20)`
- `del_norm = linear_cap_score(deleted, 5)`
- `line_norm = linear_cap_score(lines_added + lines_deleted, 200)` (capped at 200 lines so one large generated/refactored diff does not dominate)
- **With complete 90-day churn (`Status = Available`):**
  - `churn_norm = linear_cap_score(max_file_churn_90d, 20)` (`CHURN_CAP_COMMITS = 20`)
  - `normalized_score = round_div(fn_norm * 35 + del_norm * 25 + line_norm * 20 + churn_norm * 20, 100)`
- **With partial/unavailable churn (`Status = Partial`):**
  - `normalized_score = round_div(fn_norm * 45 + del_norm * 30 + line_norm * 25, 100)`
  - Does **not** inflate `factor_availability_pct` (strictly counts `Available` weight only).

### C. `TestProtection` (Weight 20)
Higher score means **higher risk** (weaker detected static test protection).
- Preferred mode: **per-file aggregation** (`PerFileTestProtection` computed in `pipeline.rs`) across changed production source files so unrelated test-file changes in a mixed diff cannot artificially lower repository-wide risk.
- Fallback single-change tier mapping (static signal only, conservative **floor of `10`** — never `0`):
  - `100`: No detectable automated tests in repository (not proof of zero testing).
  - `80`: Repository has tests, but no associated test files detected for this change.
  - `60`: Inline *or* associated tests exist, none changed in this diff.
  - `40`: Inline *and* associated tests exist, none changed in this diff.
  - `20`: Associated/inline tests detected and associated test files changed.
  - `10`: Both inline and associated tests detected and associated test files changed (static floor `10`).

### D. `ResolutionQuality` (Weight 25)
Separates external package/built-in calls from genuine internal uncertainty:
- `internal_total_calls = resolved_edges + ambiguous_calls + unsupported_calls + internal_unresolved_calls`
- **External calls (`external_call_count`) are excluded from `internal_total_calls` and are NOT penalized.**
- `call_uncertainty = round_div(internal_unres * 100 + ambig * 70 + unsup * 30, internal_total_calls)` (or `0` if `internal_total_calls == 0`).
- `unsupported_ratio = round_div(unsupported_changed_files * 100, total_changed_files)`
- `skipped_ratio = round_div(skipped_change_count * 100, matched + skipped)`
- `normalized_score = round_div(call_uncertainty * 50 + unsupported_ratio * 35 + skipped_ratio * 15, 100)`

If `internal_total_calls == 0 && unsupported_changed_files == 0 && skipped_change_count == 0`, the dimension is marked `Unavailable` rather than awarding `0` risk.

---

## 3. Overall Score, Categories & `UNKNOWN` Classification

- `avail_weight` = sum of base weights of dimensions with status `Available` or `Partial`.
- If `avail_weight < 35`: `score = None`, `category = UNKNOWN`.
- Otherwise:
  ```text
  score = round_div(sum(normalized_score * base_weight for usable dimensions), avail_weight)
  ```
- Category bands:
  - `None` → **`UNKNOWN`**
  - `0..=24` → **`LOW`**
  - `25..=49` → **`MEDIUM`**
  - `50..=74` → **`HIGH`**
  - `75..=100` → **`CRITICAL`**

### Criticality Guardrails
So averaging cannot hide severe downstream blast radius:
1. If `DependencyImpact == 100` **and** `TestProtection >= 80`, escalate category to at least **`CRITICAL`**.
2. Else if `DependencyImpact >= 85`, escalate category to at least **`HIGH`**.

Whenever a guardrail triggers, `guardrail_applied` records the exact explanation and surfaces it in both the API response and UI.

---

## 4. `UNKNOWN` & `NoSupportedFiles` Handling

- **No changes (`total_changed_files == 0`):** `score = None`, `category = UNKNOWN`, `confidence = 0% NONE`, all dimensions `Unavailable`.
- **No supported files (`no_supported_files || analyzed_changed_files == 0`):** `score = None`, `category = UNKNOWN`, `confidence = 0% NONE`, `data_completeness_pct = 0`, all dimensions and legacy factors `Unavailable`. Never reported as `LOW` risk!

---

## 5. Analysis Confidence (Separate from Risk)

`AnalysisConfidence` measures **completeness and reliability of static evidence**, never defect likelihood.

### Weighted Components
- `clean_language_coverage_pct` (**30%**) — analyzed changed files minus changed files emitting `SyntaxError` / `ParseError` / `UnreadableFile`, divided by `total_changed_files`.
- `factor_availability_pct` (**25%**) — strictly `Available` dimension weight divided by `total_weight` (`Partial` does **not** inflate this).
- `resolution_ratio_pct` (**35%**) — `resolved_edges / internal_total_calls` (external calls excluded; neutral `50%` when `internal_total_calls == 0`).
- `match_completeness_pct` (**10%**) — `matched / (matched + skipped)` (neutral `50%` when `0` items).

```text
raw_conf = round_div(clean_lang * 30 + factor_avail * 25 + res_ratio * 35 + match_comp * 10, 100)
```

Initial band: `0 → NONE`, `1..=44 → LOW`, `45..=74 → MEDIUM`, `75..=100 → HIGH`.

### Confidence Caps (Applied in Priority Order)
- Capped at **`LOW`** if:
  1. `!impact_available` (no matched graph targets), OR
  2. `language_coverage_pct < 50`, OR
  3. `resolution_ratio_pct < 25` and `internal_unresolved_calls > 0`, OR
  4. `changed_files_with_syntax_errors / analyzed_changed_files >= 0.25` (1 in 4+ analyzed changed files failed to parse).
- Capped at **`MEDIUM`** if:
  5. Any snapshot file reported `SyntaxError` / `ParseError` / `UnreadableFile`, OR
  6. `is_partial_coverage` (some changed files used unsupported languages).

---

## 6. Legacy v1 Factors (`RiskAssessment`)

For backwards compatibility, `score_from_signals` continues to compute the four fixed-weight v1 factors:
- `DependencyFanOut` (weight `35`, cap `10` unique impacted callers)
- `ImpactDepth` (weight `25`, cap `5` hops)
- `CodeChurn` (weight `25`, cap `20` distinct commits in `90`-day window, first-parent cap `500` commits)
- `TestProtection` (weight `15`, static test presence)

`data_completeness_pct` in v1 is the sum of base weights of strictly `Available` v1 factors — it does **not** represent the percentage of repository code analyzed.

---

## 7. Known Limitations

- **Not calibrated:** Weights and caps are transparent, hand-selected engineering heuristics — not trained on historical incident rates.
- **No runtime visibility:** Cannot see reflection, dynamic imports, proc-macros, trait objects, runtime config, or production traffic volume.
- **Static test presence ≠ coverage:** Detecting a test file associated with a production file does not verify that tests pass or execute changed branches.
- **AST visibility limits:** Public/exported API visibility change count is not guessed when unavailable from AST metadata.
- **Historical validation:** Excluded from the risk score itself (reported separately as feasibility metadata).
