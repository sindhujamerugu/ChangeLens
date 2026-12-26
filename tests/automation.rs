//! Integration tests for Phase 5 GitHub webhooks, HMAC-SHA256 verification,
//! idempotent delivery tracking, repository management, and background jobs.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use changelens::api::{AppState, build_router};
use changelens::automation::{AutomationConfig, AutomationState, format_webhook_signature};
use changelens::github::{GitHubConfig, GitHubState};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

const SECRET: &str = "phase5-test-webhook-secret-value";
const BASE_SHA: &str = "1111111111111111111111111111111111111111";
const HEAD_SHA: &str = "2222222222222222222222222222222222222222";

fn test_app(secret: Option<&str>) -> (axum::Router, AutomationState) {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("automation.json");
    // Leak tempdir handle? No — use memory-only for router tests so temp dir cleanup never races.
    drop(dir);
    let _ = store;
    let automation = AutomationState::new(AutomationConfig::for_testing(
        secret.map(String::from),
        None,
    ));
    let gh = GitHubState::new(GitHubConfig::unconfigured());
    let state = AppState::with_automation(2, gh, automation.clone());
    (build_router(state), automation)
}

async fn read_json(resp: axum::response::Response) -> (StatusCode, Value, String) {
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let text = String::from_utf8_lossy(&bytes).to_string();
    let val = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, val, text)
}

fn push_body(owner: &str, repo: &str, branch: &str, before: &str, after: &str) -> String {
    format!(
        r#"{{"ref":"refs/heads/{branch}","before":"{before}","after":"{after}","repository":{{"full_name":"{owner}/{repo}"}}}}"#
    )
}

#[tokio::test]
async fn webhook_fails_closed_when_secret_unconfigured_and_never_leaks_secret() {
    let (app, _) = test_app(None);
    let body = push_body("octo", "demo", "main", BASE_SHA, HEAD_SHA);
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "push")
                .header("x-github-delivery", "del-unconf")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let (status, json, _) = read_json(resp).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json["error"]["code"], "WEBHOOK_SECRET_NOT_CONFIGURED");

    // Verify status endpoint exposes only boolean webhook_configured, never the secret.
    let (app_sec, _) = test_app(Some(SECRET));
    let st_resp = app_sec
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/automation/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (st, st_json, raw) = read_json(st_resp).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(st_json["webhook_configured"], true);
    assert!(!raw.contains(SECRET));
}

#[tokio::test]
async fn webhook_rejects_invalid_signature_and_handles_ping_and_duplicates() {
    let (app, _) = test_app(Some(SECRET));
    let payload = br#"{"zen":"Keep it logically awesome."}"#;

    // Invalid signature -> 401
    let bad = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "del-bad")
                .header(
                    "x-hub-signature-256",
                    "sha256=0000000000000000000000000000000000000000000000000000000000000000",
                )
                .body(Body::from(payload.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad.status(), StatusCode::UNAUTHORIZED);

    // Valid ping -> 200 pong
    let sig = format_webhook_signature(SECRET, payload);
    let ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "del-ping-1")
                .header("x-hub-signature-256", sig.clone())
                .body(Body::from(payload.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let (st, json, _) = read_json(ok).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(json["status"], "pong");

    // Duplicate delivery ID -> 200 duplicate
    let dup = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "del-ping-1")
                .header("x-hub-signature-256", sig)
                .body(Body::from(payload.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let (dup_st, dup_json, _) = read_json(dup).await;
    assert_eq!(dup_st, StatusCode::OK);
    assert_eq!(dup_json["status"], "duplicate");
}

#[tokio::test]
async fn repo_management_branch_filtering_and_pr_push_job_dedup() {
    let (app, st_handle) = test_app(Some(SECRET));

    // Connect octo/demo monitoring only `main`.
    let connect_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/automation/repos")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"repo_url":"https://github.com/octo/demo","enabled":true,"monitored_branches":["main"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(connect_resp.status(), StatusCode::CREATED);

    // Push to unmonitored branch -> ignored
    let dev_body = push_body("octo", "demo", "dev", BASE_SHA, HEAD_SHA);
    let dev_sig = format_webhook_signature(SECRET, dev_body.as_bytes());
    let dev_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "push")
                .header("x-github-delivery", "del-dev")
                .header("x-hub-signature-256", dev_sig)
                .body(Body::from(dev_body))
                .unwrap(),
        )
        .await
        .unwrap();
    let (dst, djson, _) = read_json(dev_resp).await;
    assert_eq!(dst, StatusCode::OK);
    assert_eq!(djson["status"], "ignored");

    // Pre-seed job via non-dispatched enqueue to test idempotent duplicate prevention cleanly offline.
    let gh = GitHubState::new(GitHubConfig::unconfigured());
    let (seeded, created) = st_handle
        .enqueue_job(
            gh,
            "octo",
            "demo",
            "main",
            "push",
            None,
            BASE_SHA,
            HEAD_SHA,
            Some("del-seed".into()),
            false,
        )
        .await
        .unwrap();
    assert!(created);

    // PR opened with the exact same (repo, base, head) -> duplicate_job (no double run!)
    let pr_body = format!(
        r#"{{"action":"opened","number":42,"repository":{{"full_name":"octo/demo"}},"pull_request":{{"base":{{"ref":"main","sha":"{BASE_SHA}"}},"head":{{"ref":"feat/a","sha":"{HEAD_SHA}"}}}}}}"#
    );
    let pr_sig = format_webhook_signature(SECRET, pr_body.as_bytes());
    let pr_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "pull_request")
                .header("x-github-delivery", "del-pr-1")
                .header("x-hub-signature-256", pr_sig)
                .body(Body::from(pr_body))
                .unwrap(),
        )
        .await
        .unwrap();
    let (pst, pjson, _) = read_json(pr_resp).await;
    assert_eq!(pst, StatusCode::OK);
    assert_eq!(pjson["status"], "duplicate_job");
    assert_eq!(pjson["job_id"], seeded.id);

    // Cancel job
    let cancel_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/automation/jobs/{}/cancel", seeded.id))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (cst, cjson, _) = read_json(cancel_resp).await;
    assert_eq!(cst, StatusCode::OK);
    assert_eq!(cjson["status"], "cancelled");

    // Disable & disconnect repo
    let patch_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PATCH")
                .uri("/api/automation/repos/octo/demo")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"enabled":false}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    let (upst, upjson, _) = read_json(patch_resp).await;
    assert_eq!(upst, StatusCode::OK);
    assert_eq!(upjson["enabled"], false);

    let del_resp = app
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/api/automation/repos/octo/demo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(del_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn automation_endpoints_require_bearer_token_when_configured() {
    let admin_token = "phase52-admin-secret-token";
    let automation = AutomationState::new(
        AutomationConfig::for_testing(Some(SECRET.into()), None).with_admin_token(admin_token),
    );
    let gh = GitHubState::new(GitHubConfig::unconfigured());
    let app = build_router(AppState::with_automation(2, gh, automation));

    // Unauthenticated status & repo list -> 401
    let r_unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/automation/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_unauth.status(), StatusCode::UNAUTHORIZED);

    // Wrong token -> 401
    let r_wrong = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/automation/repos")
                .header("authorization", "Bearer wrong-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_wrong.status(), StatusCode::UNAUTHORIZED);

    // Valid token -> 200 and secret/token never leaked
    let r_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/api/automation/status")
                .header("authorization", format!("Bearer {admin_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let (st, json, raw) = read_json(r_ok).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(json["auth_required"], true);
    assert_eq!(json["persistence_healthy"], true);
    assert!(!raw.contains(admin_token));
    assert!(!raw.contains(SECRET));

    // Webhook remains separately HMAC-authenticated without Bearer token.
    let ping = br#"{"zen":"independent"}"#;
    let sig = format_webhook_signature(SECRET, ping);
    let r_wh = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "del-wh-auth")
                .header("x-hub-signature-256", sig)
                .body(Body::from(ping.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_wh.status(), StatusCode::OK);
}

#[tokio::test]
async fn malformed_payload_does_not_consume_delivery_id_and_bad_sig_flood_isolated() {
    let automation = AutomationState::new(
        AutomationConfig::for_testing(Some(SECRET.into()), None).with_rate_limits(5, 2),
    );
    let gh = GitHubState::new(GitHubConfig::unconfigured());
    let app = build_router(AppState::with_automation(2, gh, automation));

    // 1. Valid signature with malformed JSON push -> 400 (does NOT consume delivery ID).
    let bad_json = b"{not-json";
    let bad_sig = format_webhook_signature(SECRET, bad_json);
    let r1 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-github-event", "push")
                .header("x-github-delivery", "reusable-after-400")
                .header("x-hub-signature-256", bad_sig)
                .body(Body::from(bad_json.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::BAD_REQUEST);

    // 2. Flood attacker IP with invalid signatures -> hits 429 on that IP only.
    for i in 0..3 {
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/github/webhook")
                    .header("content-type", "application/json")
                    .header("x-forwarded-for", "203.0.113.99")
                    .header("x-github-event", "ping")
                    .header("x-github-delivery", format!("atk-{i}"))
                    .header(
                        "x-hub-signature-256",
                        "sha256=0000000000000000000000000000000000000000000000000000000000000000",
                    )
                    .body(Body::from(b"{}".to_vec()))
                    .unwrap(),
            )
            .await
            .unwrap();
        if i < 2 {
            assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        } else {
            assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        }
    }

    // 3. Legitimate delivery reusing `reusable-after-400` succeeds (`200 pong`).
    let ping = br#"{"zen":"ok"}"#;
    let sig = format_webhook_signature(SECRET, ping);
    let r_ok = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/github/webhook")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "140.82.115.10")
                .header("x-github-event", "ping")
                .header("x-github-delivery", "reusable-after-400")
                .header("x-hub-signature-256", sig)
                .body(Body::from(ping.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let (st, json, _) = read_json(r_ok).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(json["status"], "pong");
}
