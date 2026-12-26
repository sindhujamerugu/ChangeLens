# ChangeLens — Technical Interview Questions & Answers

**38 interview questions** grounded directly in the ChangeLens codebase, plus follow-ups.

---

## A. Rust & Systems Engineering

1. **Why did you use Rust (and a shared `src/lib.rs` crate) instead of putting analysis directly in the HTTP handlers?**  
   CPU-bound AST parsing, Git blob traversal, and graph building benefit from Rust's memory safety and predictable performance. Exposing one library pipeline (`pipeline::analyze`) guarantees CLI and HTTP API outputs cannot drift.  
   *Follow-up:* How do you prevent blocking Tokio worker threads? → Every `pipeline::analyze` call runs inside `tokio::task::spawn_blocking`, bounded by an owned `Semaphore` permit.

2. **How do you guarantee deterministic output across repeated analysis runs?**  
   We use `BTreeMap` and `BTreeSet` for symbol tables, module maps, diagnostics, and tie-breaking, sort unresolved/skipped outputs explicitly, and use deterministic half-up integer rounding in `scorer.rs`.  
   *Follow-up:* Why can `HashMap` break reproducibility? → Rust's `RandomState` seeds hash iteration randomly per process, causing non-deterministic traversal/tie-breaking order.

3. **Why move the `OwnedSemaphorePermit` into `spawn_blocking` instead of holding it in the async handler?**  
   If an HTTP client disconnects mid-request, Tokio cancels the handler future and drops anything it owns — freeing the permit while the blocking thread is still running and defeating the concurrency cap. Moving the owned permit into the closure keeps it alive until the analysis actually finishes.

4. **How do you prevent secret leaks in memory and logs?**  
   Tokens/secrets are never logged, never stored in frontend `localStorage` or `.git/config`, and webhook secret handling uses `zeroize` to clear sensitive bytes from memory plus constant-time comparison via `subtle`.

5. **Why `edition = "2024"` and `git2` (`libgit2`) with vendored OpenSSL?**  
   Bundling `libgit2` avoids shelling out to an external `git` binary, prevents command-injection risks from crafted ref names, and lets ChangeLens read commit tree blobs directly without touching the working tree.

---

## B. Tree-sitter & Static Parsing

6. **Why choose `tree-sitter` over regexes or `rustc` / `tsc`?**  
   Regexes miss nesting, shadowing, comments, and syntax structure. Full compiler frontends require installing project dependencies and running build scripts/proc-macros, which is slow and unsafe on untrusted GitHub repos. `tree-sitter` parses arbitrary committed blobs fast, safely, and error-tolerantly.  
   *Follow-up:* What do you lose? → No macro expansion (`#[derive]`, `#[async_trait]`) and no full type inference.

7. **How does ChangeLens handle `#[path]` attributes and `use` trees in Rust?**  
   `#[path]` is detected via tree-sitter AST structure (never substring matching). `use` tree collection preserves `PathAnchor` (`Crate`, `SelfMod`, `Super`, external) and catches `SuperBeyondCrateRoot` instead of silently resetting empty paths.

8. **What did the R15 lexical binding-scope amendment solve?**  
   Previously, a function-wide `has_unsupported_bindings` boolean prevented safe free-function calls elsewhere in the same function from resolving when an unrelated `for`, `match`, or `if let` appeared. R15 records per-call-site `CallSiteBindingState` snapshots using explicit tree-sitter Rust 0.23.3 field traversal while keeping shadowed calls and closures conservative.  
   *Follow-up:* Can a local variable shadow `crate::foo()`? → No. Explicitly anchored paths (`Crate`, `SelfMod`, `Super`) are never shadowed by locals.

9. **How does `src/lang_js.rs` stay isolated from the frozen Rust analyzer?**  
   It is a completely separate module using `tree-sitter-javascript` 0.23 and `tree-sitter-typescript` 0.23, converting results into the shared pipeline representation without changing Rust R14/R15 semantics.

10. **How do you handle malformed or unreadable source files?**  
    They emit structured diagnostics (`SyntaxError`, `ParseError`, `UnreadableFile`) surfaced in `analysis_coverage.diagnostics` and reduce `clean_language_coverage_pct` inside `AnalysisConfidence` — never silently treated as clean files with zero functions.

---

## C. Dependency Graphs & `petgraph`

11. **Why use `petgraph::graph::DiGraph` for the call graph?**  
    It gives compact indexed nodes (`NodeIndex`), fast directed edge traversal (`Direction::Incoming` / `Outgoing`), and clean Rust ownership semantics.

12. **Which direction do graph edges point, and why?**  
    Edges strictly point **`caller → callee`**, matching how code reads and matching call-site evidence. Impact analysis traverses **incoming** edges (`Direction::Incoming`) to answer *"which callers break if this callee changes?"*

13. **Why can't `SymbolId.display` be used as a unique node ID?**  
    Two different files, traits, or `impl` blocks can have identically named methods (e.g., `impl A::save()` and `impl B::save()`). Node identity uses the complete `SymbolId` tuple (crate, file, module path, receiver/trait, fn name, kind).

14. **How do you handle ambiguous calls?**  
    Ambiguous targets (e.g., duplicate free functions or methods matching the same name) are never converted into guessed edges. They are recorded explicitly in `unresolved_calls` with their candidate list and reason.

15. **How does ChangeLens handle old-side / deleted functions (R14 §15.2)?**  
    Every `DiffSide::Old` changed function resolves to `NotFound` and records `SkippedChanged { reason: FunctionDeletedOrMoved }`. We never fabricate a `DiffSide::New` match using old commit line numbers, even when another same-named function survives.

---

## D. Reverse BFS & Impact Analysis

16. **Why BFS instead of DFS for impact analysis?**  
    BFS guarantees **shortest hop distances** (direct callers at hop 1, transitive callers at hop 2+), which directly feeds `DependencyImpact` depth and produces minimal human-readable witness paths.

17. **How do cycles in the call graph get handled?**  
    Visited/distance maps prevent infinite loops and duplicate impacted nodes. A recursive cycle (`A → B → A`) is safe and terminates in `O(V + E)`.

18. **Why is BFS implemented in two passes?**  
    To preserve deterministic shortest-path distances and deterministic predecessor tie-breaking (`PredEntry`) so repeated runs always output the same witness path.

19. **How do you represent multiple changed targets in the graph UI?**  
    If exactly one valid matched target exists, final hops connect to it when supported by path evidence. If multiple valid targets exist and the API step omits the exact target node, edges connect to a neutral **`Matched Change Set`** sink rather than inventing a specific caller→callee edge.

20. **What does "0 direct impacts" mean when there are 7,000 unresolved calls?**  
    It means **0 *verified* callers** were reachable through resolved static edges — **not** that zero code is affected. Both Results and Risk Intelligence show prominent amber warnings explaining this blind spot.

---

## E. Risk Scoring & Analysis Confidence

21. **Why separate Risk Score from Analysis Confidence?**  
    A low score with 10% call resolution is *not* safe — it is *under-observed*. Separating them lets reviewers see both heuristic urgency (`42/100 MEDIUM`) and evidence reliability (`LOW` confidence cap).

22. **Why replace simple weighted averaging with criticality guardrails?**  
    Pure averaging lets low complexity or high test count dilute a catastrophic blast radius. If `DependencyImpact == 100` with weak test protection (`>= 80`), ChangeLens escalates to `CRITICAL`; if `DependencyImpact >= 85`, it escalates to at least `HIGH`.

23. **Why exclude external package calls from `ResolutionQuality` penalties?**  
    Every real JS/TS or Rust app calls `std` or npm packages whose source isn't in the repo. Penalizing those confuses normal library usage with broken internal static resolution.

24. **Why is `TestProtection` floored at `10` instead of `0`?**  
    Static test-file association only confirms tests *exist* and were *touched* — never that they execute the changed branch, assert meaningful behavior, or pass. A floor of `10` avoids claiming zero risk.

25. **Why compute `TestProtection` per production file instead of repo-wide?**  
    In a large mixed diff, changing a few unrelated test files used to drop the entire repository's test-protection risk score. Per-file aggregation (`PerFileTestProtection`) associates tests with each changed production file independently.

26. **Why return `UNKNOWN` (`None`) for `NoSupportedFiles` instead of `0` (`LOW`)?**  
    Reporting `0/100 LOW` for a Markdown-only or Python-only diff implies the change is safe when zero code was actually analyzed. Returning `UNKNOWN`, `0%` completeness, and `0% NONE` confidence is strictly honest.

27. **Why cap line count at `200` and churn at `20` commits?**  
    Caps prevent one huge generated/refactored diff or hyper-active config file from dominating the entire score and flattening differentiation across normal PRs.

---

## F. GitHub APIs, Webhooks & Security

28. **How do you secure GitHub OAuth in ChangeLens?**  
    CSRF `state` tokens are generated via OS CSPRNG (`getrandom`) and consumed once; redirect URIs are validated to point to `/api/github/callback`; tokens live strictly in server memory behind `HttpOnly; SameSite=Lax` cookies with TTL expiration and LRU eviction.

29. **Why use `hmac`, `sha2`, and `subtle` instead of a custom SHA-256/HMAC?**  
    Hand-rolled cryptography invites subtle bugs and timing side-channels. Audited RustCrypto crates verified against RFC 4231 vectors plus `subtle::ConstantTimeEq` protect against forgery and timing attacks.

30. **Why separate rate limiters for invalid signatures vs. valid deliveries?**  
    Otherwise, an attacker spamming bad signatures from the same IP or globally could exhaust the budget and drop legitimate GitHub webhook events.

31. **Why validate JSON before recording a webhook delivery ID?**  
    Recording `X-GitHub-Delivery` before parsing would let a malformed payload permanently block legitimate retries sharing that delivery ID.

32. **What happens if the server restarts while automation jobs are `pending` or `running`?**  
    Atomic state persistence writes outside `RwLock` and propagates errors. On startup, `recover_jobs_on_startup` sweeps persisted state idempotently, requeues eligible pending jobs, and recovers interrupted running jobs without exceeding retry limits.

33. **How do you handle non-loopback server binds safely?**  
    Binding outside loopback (`127.0.0.1` / `::1`) fails closed unless `CHANGELENS_ADMIN_TOKEN` is configured, protecting `/api/automation/*` with constant-time Bearer token authentication.

---

## G. React, TypeScript & Testing

34. **Why preserve exact JSON rejection HTTP statuses (`400`, `413`, `415`)?**  
    Returning `400` for every `JsonRejection` hides body-size overflows (`413 Payload Too Large` over 64 KiB) and wrong `Content-Type` headers (`415 Unsupported Media Type`), making API clients harder to debug.

35. **How does the frontend safeguard `localStorage` history size?**  
    `storage.ts` measures serialized byte length, skips caching full responses over **256 KiB** (keeping summaries only), and evicts oldest cached response bodies on quota errors.

36. **How did you avoid infinite layout/rendering issues in React Flow?**  
    Stable node IDs from full `SymbolId`, memoized graph construction, adaptive Dagre layout, explicit container dimensions, and separate modes (`Impact Paths`, `Full Dependency`, `Isolated Nodes`, `Unresolved Calls`) so large graphs stay navigable.

37. **How is the project tested end-to-end?**  
    **371 Rust tests** (unit, API `Router::oneshot`, webhook/automation HMAC & recovery, real temp Git repos, CLI binary tests) + **42 Vitest/Testing Library tests** across 9 suites covering every page, `NoSupportedFiles`, merge-commit blocking, and evidence drawers.

38. **What is the biggest trade-off of ChangeLens's design?**  
    Choosing **precision over recall** (conservative static analysis). We produce fewer resolved edges than a heuristic/LLM guesser, which means low resolution on heavy dynamic/method-call codebases — but every displayed edge has verifiable `file:line:col` evidence, and blind spots are explicitly quantified rather than hidden.
