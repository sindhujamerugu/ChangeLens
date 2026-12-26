# ChangeLens — Phase 7.1 Live Browser Validation Report

**Date:** 2026-12-26  
**Project:** `D:\Rust\Projects\ChangeLens`  
**Frontend URL:** `http://127.0.0.1:5173`  
**Backend URL:** `http://127.0.0.1:3000`  
**Overall Live Browser Status:** **PASS (with noted limitations)** — Connected directly to the existing Chrome `159.0.8154.113` instance via its approved CDP WebSocket endpoint using Node.js 22 native `WebSocket` (zero installs, no `web/package.json` or `web/package-lock.json` changes, no second Chrome launched).

---

## 1. Browser Connection Status

| Method | Status | Evidence |
|---|---|---|
| Built-in `chrome_devtools` MCP | **BLOCKED (ENOENT)** | `C:\Users\SINDHUJA\AppData\Local\Google\Chrome\User Data\DevToolsActivePort` does not exist because Chrome was started with `--user-data-dir="C:\Users\SINDHUJA\AppData\Local\Temp\changelens-qa-profile"`. |
| Approved Option 2 — Direct CDP WebSocket (Node.js 22 built-in `WebSocket`) | **PASS** | Connected to `ws://127.0.0.1:9222/devtools/browser/ebac22f2-db4d-448c-8421-df28c88e0596` (`Chrome/159.0.8154.113`, Protocol `1.3`). Dedicated QA tab created and closed cleanly. |
| Project dependencies untouched | **PASS** | `git status --short -- web/package.json web/package-lock.json` returned empty. |

---

## 2. Actual Screenshots Captured (`38` PNGs total)

### Pass 1 — Initial load, Scenario B (`Scholarsync`), Laptop & Mobile (`27` screenshots)
Directory: `C:\Users\SINDHUJA\.gemini\antigravity\brain\3161801e-6bf8-4f3b-9182-4908f2a4a3f3\scratch\phase7_1\`
- Initial 8 pages: `01_initial_dashboard_1440x900.png`, `01_initial_workspace_1440x900.png`, `01_initial_results_1440x900.png`, `01_initial_risk_1440x900.png`, `01_initial_explorer_1440x900.png`, `01_initial_history_1440x900.png`, `01_initial_evidence_1440x900.png`, `01_initial_automation_1440x900.png`
- Scenario B (`Scholarsync` `150b872 → 7a9132d`): `02_workspace_scholarsync_loaded_1440x900.png`, `03_scenarioB_results_1440x900.png`, `04_scenarioB_dashboard_1440x900.png`, `05_scenarioB_risk_1440x900.png`, `06_scenarioB_explorer_1440x900.png`, `07_scenarioB_evidence_1440x900.png`, `08_scenarioB_history_1440x900.png`, `09_scenarioB_automation_1440x900.png`
- Laptop captures: `10_laptop_dashboard_1366x768.png`, `10_laptop_workspace_1366x768.png`, `10_laptop_results_1366x768.png`, `10_laptop_explorer_1366x768.png`
- Mobile (`390 × 844`): `11_mobile_dashboard_390x844.png`, `11_mobile_workspace_390x844.png`, `11_mobile_results_390x844.png`, `11_mobile_risk_390x844.png`, `11_mobile_explorer_390x844.png`, `11_mobile_history_390x844.png`, `11_mobile_automation_390x844.png`

### Pass 2 — Post-Fix Verification & Supported-Code Comparison (`11` screenshots)
Directory: `C:\Users\SINDHUJA\.gemini\antigravity\brain\3161801e-6bf8-4f3b-9182-4908f2a4a3f3\scratch\phase7_1_fixes\`
- Scenario B fixes verified: `fixed_scholarsync_results_1440.png`, `fixed_scholarsync_explorer_1440.png`, `fixed_scholarsync_history_1440.png`
- Supported code (`sindhujamerugu/ChangeLens`, `30825c2 → 47988bb`): `supported_workspace_1440.png`, `supported_results_1440.png`, `supported_dashboard_1440.png`, `supported_risk_1440.png`, `supported_explorer_impact_1440.png`, `supported_explorer_full_1440.png`, `supported_evidence_1440.png`, `supported_dashboard_1366.png`

---

## 3. All 8 Pages — Visual & Functional Status

| Page | Route | Status | Verified Observations |
|---|---|---|---|
| Dashboard | `/` | **PASS** | Hero card, active repo context bar, `NoSupportedFiles` banner with `.md` extension and filename, `Unknown`/`UNKNOWN` risk, `0% NONE` confidence, `1 files · 0 fn` (`0 analyzed · 1 unsupported (.md)`). Supported repo shows `Partial Language Coverage (67/80 files analyzed)`. |
| Workspace | `/workspace` | **PASS** | Auto-discovers `sindhujamerugu/Scholarsync` (`main`, `150b872 → 7a9132d`, `seventh` → `nine`) and `sindhujamerugu/ChangeLens` (`30825c2 → 47988bb`). `OAuth not configured (public URLs active)` badge honest and clear. |
| Results | `/results` | **PASS** (after fix) | `NoSupportedFiles` clearly shows `1 / 0 fn`, `0 analyzed · 1 unsupported (.md)`, `SCHOLARSHIP_REMOVAL_SUMMARY.md`, `N/A` + `Unknown` badge (duplicate `Unknown Unknown` fixed), `Completeness: 0%`. Supported repo shows `80 / 275 fn`, `67 analyzed · 13 unsupported`, `1 direct`, `0 indirect`, `7,085 unresolved`. |
| Risk Intelligence | `/risk` | **PASS** | `NoSupportedFiles`: `Unknown` gauge, `0% NONE` confidence, all 4 dimensions `Excluded`, all 4 legacy factors `Unavailable`. Supported repo: crisp `42/100 MEDIUM` radial gauge, separate `Analysis Confidence` capped at `LOW` (`84%` coverage, `10%` internal resolution ratio), `Dependency Impact 15/100`, `Test Protection 64/100`, `Change Complexity`, `Resolution Quality`. |
| Dependency Explorer | `/explorer` | **PASS** (after fix) | `NoSupportedFiles`: replaced misleading Rust `"No crate roots discovered"` insight with `"No supported source files analyzed"`. Supported repo Full Dependency mode rendered **`239` `.react-flow__node` elements** and **`500` `.react-flow__edge` elements** (`19 components · 500 edges`). |
| History | `/history` | **PASS** (after fix) | Fixed `Changed: 0 file(s)` → `Changed: 1 file(s)` and `Risk: Unknown Unknown` → `Risk: Unknown`. **Open Results** button verified navigating cleanly back to `/results`. |
| Evidence | `/evidence` | **PASS** | Clean empty state (`0 item(s)`) for `NoSupportedFiles`, crisp filter chips (`All`, `Matched`, `Impacted`, `Unresolved`, `Skipped`). |
| Automation | `/automation` | **PASS** | Displays `Webhook Secret Not Set`, `1` monitored repo (`sindhujamerugu/Scholarsync`), `1` completed job (`N/A/100 UNKNOWN`, `Conf: 0% NONE`), Connect form, Refresh, Pause, Delete controls cleanly laid out. |

---

## 4. Repository Comparison Results

### Scenario B — `Scholarsync` `NoSupportedFiles` Regression
- **Repo:** `https://github.com/sindhujamerugu/Scholarsync`
- **Comparison:** `150b872d4b222aef854ab7831739145313615767` → `7a9132d4e625c14d4904222377d032dbd785facd`
- **Status:** **PASS**
  - Total changed files: `1` (`Results`, `Dashboard`, and fixed `History`)
  - Analyzed source files: `0`
  - Unsupported files: `1` (`.md`, `SCHOLARSHIP_REMOVAL_SUMMARY.md`, `Added`)
  - Risk: `UNKNOWN` (`N/A` + `Unknown` badge on Results; no duplicate `Unknown Unknown`)
  - Completeness: `0%`
  - Impact metrics: All 4 factors & dimensions `Unavailable`/`Excluded`

### Scenario A — Supported Source-Code Comparison
- **`Scholarsync`:** **NOT POSSIBLE (docs-only repository)** — Direct GitHub API verification confirmed `Scholarsync` has **1 branch (`main`)**, **8 commits**, and **61 total blobs (`51 .md`, `6 .txt`, `2 .bat`, `2 .json`)** with **0 `.rs`/`.js`/`.jsx`/`.ts`/`.tsx` files**.
- **Alternative real supported repository (`sindhujamerugu/ChangeLens`, `30825c2 → 47988bb`):** **PASS**
  - `80` total changed files (`67` analyzed: `8` Rust, `59` TypeScript; `13` unsupported)
  - `275` changed functions detected, `235` matched
  - `3` crate roots, `688` graph nodes, `759` resolved edges
  - `1` direct impact, `0` indirect, `7,085` unresolved calls
  - Risk: `42/100 MEDIUM` (Confidence capped at `LOW` due to `<25%` internal resolution ratio)
  - Explorer Full Dependency rendered `239` DOM nodes and `500` DOM edges cleanly.

---

## 5. Interactions, Console & Network Errors

- **Console errors:** `0` (Pass 1) / `0` (Pass 2)
- **Console warnings:** `0` (Pass 1)
- **Uncaught exceptions:** `0` (Pass 1) / `0` (Pass 2)
- **Failed HTTP/network requests (`>= 400` or failed load):** `0` (Pass 1) / `0` (Pass 2)
- **Interactions verified:** Repo quick-try chip (`Scholarsync`, `ChangeLens`), `Load Repository`, `Analyze Changes`, SPA sidebar/header navigation across all 8 routes, `History → Open Results`, all 7 Results tabs (`aria-selected="true"`), `Explorer → Full Dependency` mode switch.
- **Backend health indicator:** `Online · v0.1.0` on all 8 pages.

---

## 6. Responsiveness Results

| Viewport | Status | Measurements & Notes |
|---|---|---|
| Mobile (`390 × 844`) | **PASS** | All 7 tested routes (`dashboard`, `workspace`, `results`, `risk`, `explorer`, `history`, `automation`) reported **`390/390` (`overflowX: false`)** with accessible mobile hamburger menu button (`hasMobileMenuBtn: true`). Clean vertical stacking and crisp typography. |
| Desktop / Laptop | **PARTIAL** | `Emulation.setDeviceMetricsOverride` returned `innerWidth: 960` (`scrollWidth: 952`, `overflowX: false`) and `innerWidth: 911` (`scrollWidth: 903`, `overflowX: false`) due to Windows Chrome OS window sizing / 1.25× display scaling. No horizontal overflow occurred, though true `1440px` and `1366px` viewport widths were constrained by the physical Chrome window. |

---

## 7. Bugs Found & Fixed in Phase 7.1

1. **`web/src/pages/HistoryPage.tsx` — Duplicate `Risk: Unknown Unknown`**
   - *Fix:* When `s.riskScore === null`, display `s.riskLevel` once (`Risk: Unknown`) instead of `${formatRiskScore(null)} ${s.riskLevel}`.
2. **`web/src/pages/ResultsPage.tsx` — Duplicate `Unknown` `Unknown` KPI card**
   - *Fix:* Display `N/A` next to the `Unknown` badge when `risk_assessment.score === null`.
3. **`web/src/lib/storage.ts` — History reported `Changed: 0 file(s)` for `NoSupportedFiles`**
   - *Fix:* `buildHistorySummary` now uses `response.analysis_coverage?.total_changed_files ?? response.changed_files.length`.
4. **`web/src/lib/graph-builder.ts` — Misleading Rust `"No crate roots discovered"` insight on `NoSupportedFiles`**
   - *Fix:* Emit `"No supported source files analyzed"` with the exact total and excluded file counts when `analysis_status === "NoSupportedFiles"`.
5. **`web/src/components/shared/AnalysisCoverageBanner.tsx` — Restored corrupted editor write**
   - *Fix:* Restored valid JSX and `marked Unavailable rather than zero` phrasing after a concurrent open-editor write introduced a syntax error.
6. **`web/src/__tests__/no_supported_files_ui.test.tsx` — Added regression tests**
   - Added unit/UI tests verifying History `1 file(s)` + no `Unknown Unknown`, Results `N/A` + `Unknown`, and Explorer `NoSupportedFiles` insight.

No backend logic, risk-scoring formulas, or confidence calculations were modified.

---

## 8. Final Automated Validation Results

### Frontend (`D:\Rust\Projects\ChangeLens\web`)
| Command | Exit Code | Result |
|---|---|---|
| `npm run typecheck` | `0` | **PASS** |
| `npm test` (`vitest run`) | `0` | **PASS** — `9` test files, **`42/42` tests passed** |
| `npm run build` (`tsc -b && vite build`) | `0` | **PASS** — built in `9.16s` (`1718 modules transformed`) |

### Backend & Repo (`D:\Rust\Projects\ChangeLens`, unchanged Rust code)
| Command | Exit Code | Result |
|---|---|---|
| `cargo fmt --all -- --check` | `0` | **PASS** |
| `cargo check` | `0` | **PASS** |
| `cargo test` | `0` | **PASS** — **`371` passed, `0` failed** |
| `cargo build --release` | `101` | **FAIL (file lock only)** — `Access is denied` on running `target\release\changelens-server.exe` daemon (port `3000`). Zero Rust code changed. |
| `git diff --check` | `0` | **PASS** (CRLF warnings only) |

---

## 9. Remaining Limitations

1. **`Scholarsync` contains no supported code** (`51 .md`, `6 .txt`, `2 .bat`, `2 .json`), so supported-code live browser validation used `sindhujamerugu/ChangeLens` (`30825c2 → 47988bb`).
2. **Physical desktop window width:** Desktop/laptop captures rendered at `960×600` / `911×512` CSS px with zero overflow due to the host Chrome window size under 1.25× scaling; mobile (`390×844`) resized accurately to `390/390`.
3. **Minor caveat wording duplication on `ResultsPage`:** For `NoSupportedFiles`, `Caveats & Disclaimers` displays two similar backend strings (one with the trailing sentence about `Unavailable` signals, one without). Left untouched because backend logic was strictly out of scope.
4. **`web/src/components/shared/AnalysisCoverageBanner.tsx` open editor buffer:** Reload from disk if your editor still holds an older buffer.
5. **Nothing was staged, committed, or pushed.**
