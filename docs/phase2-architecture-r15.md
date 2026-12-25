# ChangeLens Phase 2 Architecture — R15 Amendment (Lexical Binding-Scope Tracking)

This document records a **narrowly scoped amendment** to the frozen R14 specification
([phase2-architecture-r14.md](phase2-architecture-r14.md), which remains unchanged).

## Scope of Amendment

Only **R14 §9.1 Rule 0.3–0.5** (function-wide `has_unsupported_bindings` and flat `shadow_names`)
is relaxed to lexical call-site tracking. All other R14 rules — including symbol identity,
crate ownership, module resolution, imports, method receiver resolution, `InsideClosure`,
`FunctionBodyImport`, `has_unsupported_params`, BFS impact propagation, and scoring — remain
unchanged.

## 1. Data Model Addition (`src/parser.rs`)

Each `RawCallSite` carries a deterministic two-boolean snapshot computed from the active
lexical frame stack at the exact moment the `call_expression` is visited:

```rust
pub struct CallSiteBindingState {
    pub in_unsupported_binding_scope: bool,
    pub shadowed_by_local: bool,
}
```

`FunctionBodyAnalysis` retains all R14 summary fields unchanged for compatibility.

## 2. Exact `PathAnchor` Shadowing Rules

| `PathAnchor` | Lookup Target | Local Shadowing Allowed? |
|---|---|---|
| `None` | `callee_name` | Yes |
| `Crate` | *(none)* | No (explicitly anchored) |
| `SelfMod` | *(none)* | No (explicitly anchored) |
| `Super(n)` | *(none)* | No (explicitly anchored) |
| `LocalMod` | `path_prefix.first()` | Yes |
| `ModuleAlias` | `path_prefix.first()` | Yes |
| `Unknown` | `path_prefix.first()` | Yes |

## 3. Explicit Lexical Traversal Rules (Tree-sitter Rust 0.23.3)

- **`function_item`** (top-level or nested): fresh `LexicalBindingEnv` seeded with parameters only.
- **`block`**: push clean frame, walk named children in source order, pop on exit.
- **`let_declaration`**: walk `value` before applying `pattern` to current frame. For `let-else`, walk `alternative` in an isolated child frame (cannot see `pattern`). Simple identifiers (`x`, `mut x`, `ref x`) insert into `shadow_names` (do **not** taint subsequent statements); `_` is ignored; other patterns set `has_unsupported_binding = true` on the current frame.
- **`for_expression`**: walk `value` in current frame; push child frame for `body`; simple identifiers insert into `body` frame `shadow_names` (do **not** taint loop body); `_` ignored; other patterns set `has_unsupported_binding = true` on the loop frame only.
- **`match_expression`**: walk `value` (scrutinee) in current frame; each `match_arm` runs `match_pattern.condition` (guard) and `value` (arm body) in a pushed tainted child frame.
- **`if_expression` / `while_expression`**:
  - Ordinary expression condition: walk condition in current frame, body in clean child frame, `else_clause` in current outer frame.
  - `let_condition`: walk `value` in current frame, body in tainted child frame, `else_clause` in current outer frame.
  - `let_chain`: walk operands in order; once the first `let_condition` is seen, its `value` runs in current frame and all subsequent operands plus the body run in a tainted child frame; `else_clause` runs in current outer frame.
- **`closure_expression`**: push isolated frame, walk `body` with `in_closure = true`, pop on exit.
- **`use_declaration` in function body**: keeps function-wide `has_function_body_use = true`.

## 4. Rule 0 Priority (`src/graph.rs`)

1. `call.inside_closure` → `InsideClosure`
2. `body.has_function_body_use` → `FunctionBodyImport`
3. `body.has_unsupported_params` → `UnsupportedBindingForm`
4. `call.binding_state.in_unsupported_binding_scope` → `UnsupportedBindingForm`
5. `call.binding_state.shadowed_by_local` → `PossibleLocalShadow`
6. Proceed to R14 Rules 1–3 (`resolve_method_call` unchanged).

## 5. Known Limitations

- Opaque macro invocations (`foo!(...)`) are not expanded.
- Complex `match` / `if let` / `while let` / `let_chain` / destructuring patterns remain conservatively tainted within their lexical scope.
- Non-`self` method calls remain `ReceiverTypeUnknown`.
