//! ChangeLens HTTP API server entry point.
//!
//! Configuration via environment variables:
//! - `CHANGELENS_HOST` (default: `127.0.0.1`)
//! - `CHANGELENS_PORT` (default: `3000`)
//! - `CHANGELENS_MAX_CONCURRENCY` (default: `4`)

use changelens::api::{AppState, DEFAULT_MAX_CONCURRENCY, build_router};
use std::net::SocketAddr;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    let host = std::env::var("CHANGELENS_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = std::env::var("CHANGELENS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3000);
    let max_concurrency: usize = std::env::var("CHANGELENS_MAX_CONCURRENCY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_MAX_CONCURRENCY);

    let addr: SocketAddr = match format!("{host}:{port}").parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Invalid server address '{host}:{port}': {e}");
            std::process::exit(1);
        }
    };

    let state = AppState::new(max_concurrency);

    // Fail closed for non-loopback deployment without CHANGELENS_ADMIN_TOKEN.
    if !addr.ip().is_loopback() && !state.automation.auth_required() {
        eprintln!(
            "Security error: refusing to bind non-loopback address {addr} without CHANGELENS_ADMIN_TOKEN set."
        );
        std::process::exit(1);
    }
    if addr.ip().is_loopback() && !state.automation.auth_required() {
        eprintln!(
            "Notice: running in single-user local mode on {addr} (set CHANGELENS_ADMIN_TOKEN to enforce auth on /api/automation/*)."
        );
    }

    // Recover persisted pending / interrupted running jobs before accepting traffic.
    let recovery = state
        .automation
        .recover_jobs_on_startup(state.github.clone())
        .await;
    if recovery.requeued_pending > 0 || recovery.recovered_running > 0 || recovery.marked_failed > 0
    {
        println!(
            "Automation recovery sweep: {} pending requeued, {} running recovered, {} marked failed",
            recovery.requeued_pending, recovery.recovered_running, recovery.marked_failed
        );
    }

    let app = build_router(state);

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Failed to bind {addr}: {e}");
            std::process::exit(1);
        }
    };

    println!(
        "ChangeLens API server v{} listening on http://{addr} (max concurrency: {max_concurrency})",
        env!("CARGO_PKG_VERSION")
    );

    if let Err(e) = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
    {
        eprintln!("Server error: {e}");
        std::process::exit(1);
    }
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
