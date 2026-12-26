//! ChangeLens library crate.
//!
//! Exposes the frozen Phase 1–3 analysis modules alongside the shared
//! [`pipeline`] orchestrator and the Phase 4 Axum REST [`api`].

pub mod api;
pub mod automation;
pub mod diff;
pub mod git;
pub mod github;
pub mod graph;
pub mod impact;
pub mod lang_js;
pub mod parser;
pub mod pipeline;
pub mod scorer;
