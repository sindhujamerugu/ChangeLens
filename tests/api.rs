use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use changelens::api::{AppState, MAX_REQUEST_BODY_BYTES, build_router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::Path;
use tower::ServiceExt;

struct TestRepo {
    _dir: tempfile::TempDir,
    repo: git2::Repository,
}

impl TestRepo {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir failed");
        let repo = git2::Repository::init(dir.path()).expect("git init failed");
        {
            let mut config = repo.config().unwrap();
            config.set_str("user.name", "Test").unwrap();
            config.set_str("user.email", "test@test.com").unwrap();
        }
        TestRepo { _dir: dir, repo }
    }

    fn path(&self) -> &Path {
        self._dir.path()
    }

    fn write(&self, rel: &str, content: &str) {
        let full = self.path().join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&full, content).unwrap();
        let mut idx = self.repo.index().unwrap();
        idx.add_path(Path::new(rel)).unwrap();
        idx.write().unwrap();
    }

    fn commit(&self, msg: &str) -> String {
        let sig = self.repo.signature().unwrap();
        let tree_oid = self.repo.index().unwrap().write_tree().unwrap();
        let tree = self.repo.find_tree(tree_oid).unwrap();
        let parents: Vec<git2::Commit> = self
            .repo
            .head()
            .ok()
            .and_then(|h| h.peel_to_commit().ok())
            .map(|c| vec![c])
            .unwrap_or_default();
        let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
        self.repo
            .commit(Some("HEAD"), &sig, &sig, msg, &tree, &parent_refs)
            .unwrap()
            .to_string()
    }
}

async fn send_json(
    app: axum::Router,
    method: Method,
    uri: &str,
    body: Option<String>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    let req = match body {
        Some(raw) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(raw))
            .unwrap(),
        None => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            builder.body(Body::empty()).unwrap()
        }
    };

    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        panic!(
            "invalid JSON body ({e}): {}",
            String::from_utf8_lossy(&bytes)
        )
    });
    (status, json)
}

#[tokio::test]
async fn health_returns_ok_and_version() {
    let app = build_router(AppState::default());
    let (status, body) = send_json(app, Method::GET, "/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn analyze_valid_repo_returns_direct_and_indirect_impact_and_risk() {
    let r = TestRepo::new();
    r.write(
        "src/lib.rs",
        "fn calculate_price() -> i32 {\n    10\n}\n\nfn generate_invoice() -> i32 {\n    calculate_price()\n}\n\nfn send_payment() -> i32 {\n    generate_invoice()\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn smoke() {}\n}\n",
    );
    let base = r.commit("base");

    r.write(
        "src/lib.rs",
        "fn calculate_price() -> i32 {\n    20\n}\n\nfn generate_invoice() -> i32 {\n    calculate_price()\n}\n\nfn send_payment() -> i32 {\n    generate_invoice()\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn smoke() {}\n}\n",
    );
    let target = r.commit("target");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Metadata
    assert_eq!(body["metadata"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["metadata"]["any_changed_files"], true);
    assert_eq!(body["metadata"]["total_changed_functions"], 1);
    assert_eq!(body["metadata"]["files_with_function_hits"], 1);
    assert!(body["metadata"]["snapshot_ref"].as_str().is_some());

    // Changed files & functions
    assert_eq!(body["changed_files"].as_array().unwrap().len(), 1);
    assert_eq!(body["changed_files"][0]["status"], "Modified");
    assert_eq!(body["changed_functions"][0]["name"], "calculate_price");
    assert_eq!(body["changed_functions"][0]["change_kind"], "Modified");

    // Matched changed function
    assert_eq!(
        body["matched_changed_functions"][0]["match_status"],
        "Confirmed"
    );
    assert_eq!(
        body["matched_changed_functions"][0]["matched_symbol"]["fn_name"],
        "calculate_price"
    );

    // Direct impact with exact call-site evidence
    let direct = body["directly_impacted"].as_array().unwrap();
    assert_eq!(direct.len(), 1, "{body}");
    assert_eq!(direct[0]["symbol"]["fn_name"], "generate_invoice");
    assert_eq!(direct[0]["hop_distance"], 1);
    assert_eq!(
        direct[0]["path_to_changed"][0]["call_site"]["file"],
        "src/lib.rs"
    );
    assert_eq!(
        direct[0]["path_to_changed"][0]["call_site"]["start_line"],
        6
    );
    assert_eq!(direct[0]["path_to_changed"][0]["call_site"]["start_col"], 5);

    // Indirect impact with 2-hop path evidence
    let indirect = body["indirectly_impacted"].as_array().unwrap();
    assert_eq!(indirect.len(), 1, "{body}");
    assert_eq!(indirect[0]["symbol"]["fn_name"], "send_payment");
    assert_eq!(indirect[0]["hop_distance"], 2);
    assert_eq!(
        indirect[0]["path_to_changed"][0]["call_site"]["start_line"],
        10
    );
    assert_eq!(
        indirect[0]["path_to_changed"][1]["call_site"]["start_line"],
        6
    );

    // Risk assessment serialization
    let risk = &body["risk_assessment"];
    assert_eq!(
        risk["disclaimer"],
        "Risk score is a review-priority heuristic, not a probability that the code contains a bug."
    );
    assert!(risk["score"].as_u64().is_some());
    assert_eq!(risk["data_completeness_pct"], 100);
    let factors = risk["factors"].as_array().unwrap();
    assert_eq!(factors.len(), 4);
    assert_eq!(factors[0]["kind"], "DependencyFanOut");
    assert_eq!(factors[0]["nature"], "MeasuredFact");
    assert_eq!(factors[0]["status"], "Available");
    assert_eq!(factors[0]["evidence"][0]["type"], "FanOut");
    assert_eq!(factors[0]["evidence"][0]["unique_impacted_count"], 2);
    assert_eq!(factors[1]["kind"], "ImpactDepth");
    assert_eq!(factors[1]["evidence"][0]["type"], "Depth");
    assert_eq!(factors[1]["evidence"][0]["max_impact_depth"], 2);
    assert_eq!(factors[2]["kind"], "CodeChurn");
    assert_eq!(factors[2]["evidence"][0]["type"], "FileChurn");
    assert_eq!(factors[3]["kind"], "TestProtection");
    assert_eq!(factors[3]["nature"], "Heuristic");
    assert_eq!(factors[3]["evidence"][0]["type"], "TestProtection");
    assert_eq!(
        factors[3]["evidence"][0]["disclaimer"],
        "Static test presence does not establish execution or coverage."
    );

    // Top-level caveats include static reachability disclaimer
    assert!(body["caveats"].as_array().unwrap().iter().any(|c| {
        c.as_str()
            .unwrap_or("")
            .contains("not a confirmed runtime bug")
    }));
}

#[tokio::test]
async fn analyze_invalid_repo_path_returns_400() {
    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": "Z:/definitely/does/not/exist/changelens_missing",
        "base_ref": "HEAD~1",
        "target_ref": "HEAD",
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_REPO_PATH");
}

#[tokio::test]
async fn analyze_invalid_git_ref_returns_404() {
    let r = TestRepo::new();
    r.write("src/lib.rs", "fn a() {}\n");
    let target = r.commit("init");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": "nonexistent-ref-xyz",
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_GIT_REF");
}

#[tokio::test]
async fn analyze_empty_and_malformed_json_returns_400() {
    // Empty body
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_JSON");

    // Malformed JSON syntax
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some("{not valid json".to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_JSON");

    // Missing required field (Axum JsonDataError returns 422 Unprocessable Entity)
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(json!({ "repo_path": "." }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_JSON");

    // Empty base_ref string
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(
            json!({
                "repo_path": ".",
                "base_ref": "   ",
                "target_ref": "HEAD",
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "INVALID_REQUEST");
}

#[tokio::test]
async fn analyze_changed_function_kinds_added_modified_deleted() {
    let r = TestRepo::new();
    r.write(
        "src/lib.rs",
        "fn keep_mod() -> i32 {\n    1\n}\nfn removed_fn() {}\n",
    );
    let base = r.commit("base");

    r.write(
        "src/lib.rs",
        "fn keep_mod() -> i32 {\n    2\n}\nfn added_fn() {}\n",
    );
    let target = r.commit("mix");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let funcs = body["changed_functions"].as_array().unwrap();
    assert_eq!(funcs.len(), 3, "{body}");
    assert!(
        funcs
            .iter()
            .any(|f| f["name"] == "added_fn" && f["change_kind"] == "Added")
    );
    assert!(
        funcs
            .iter()
            .any(|f| f["name"] == "keep_mod" && f["change_kind"] == "Modified")
    );
    assert!(
        funcs
            .iter()
            .any(|f| f["name"] == "removed_fn" && f["change_kind"] == "Deleted")
    );

    // Deleted function must appear in skipped_changes with FunctionDeletedOrMoved.
    let skipped = body["skipped_changes"].as_array().unwrap();
    assert!(
        skipped
            .iter()
            .any(|s| s["fn_name"] == "removed_fn" && s["reason"] == "FunctionDeletedOrMoved"),
        "{body}"
    );
}

#[tokio::test]
async fn analyze_unavailable_evidence_serialization_without_crate_roots() {
    let r = TestRepo::new();
    r.write("math.rs", "fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n");
    let base = r.commit("base");
    r.write(
        "math.rs",
        "fn add(a: i32, b: i32) -> i32 {\n    a + b + 1\n}\n",
    );
    let target = r.commit("modify standalone");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let risk = &body["risk_assessment"];
    assert_eq!(risk["data_completeness_pct"], 40, "{body}");
    let factors = risk["factors"].as_array().unwrap();
    assert_eq!(factors[0]["kind"], "DependencyFanOut");
    assert_eq!(factors[0]["status"], "Unavailable");
    assert!(factors[0]["normalized_score"].is_null());
    assert!(factors[0]["weighted_contribution"].is_null());
    assert_eq!(factors[0]["evidence"][0]["type"], "Unavailable");

    assert_eq!(factors[1]["kind"], "ImpactDepth");
    assert_eq!(factors[1]["status"], "Unavailable");
    assert!(factors[1]["normalized_score"].is_null());
    assert!(factors[1]["weighted_contribution"].is_null());
    assert_eq!(factors[1]["evidence"][0]["type"], "Unavailable");

    assert_eq!(factors[2]["kind"], "CodeChurn");
    assert_eq!(factors[2]["status"], "Available");
    assert_eq!(factors[3]["kind"], "TestProtection");
    assert_eq!(factors[3]["status"], "Available");
    assert_eq!(factors[3]["evidence"][0]["repo_has_tests"], false);

    assert!(
        body["skipped_changes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["reason"] == "CrateNotDiscovered")
    );
}

#[tokio::test]
async fn analyze_unresolved_calls_never_become_resolved_impacts() {
    let r = TestRepo::new();
    r.write(
        "src/lib.rs",
        "use std::fs::read_to_string;\nfn helper() {}\nfn caller() {\n    read_to_string(\"x\");\n    helper();\n}\n",
    );
    let base = r.commit("base");
    r.write(
        "src/lib.rs",
        "use std::fs::read_to_string;\nfn helper() {\n    let _z = 1;\n}\nfn caller() {\n    read_to_string(\"x\");\n    helper();\n}\n",
    );
    let target = r.commit("modify helper");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let unresolved = body["unresolved_calls"].as_array().unwrap();
    assert_eq!(unresolved.len(), 1, "{body}");
    assert_eq!(unresolved[0]["callee_name"], "read_to_string");
    assert_eq!(unresolved[0]["reason"], "UnresolvableImport");
    assert_eq!(unresolved[0]["call_site"]["start_line"], 6);

    let direct = body["directly_impacted"].as_array().unwrap();
    assert_eq!(direct.len(), 1);
    assert_eq!(direct[0]["symbol"]["fn_name"], "caller");
    assert!(body["indirectly_impacted"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn analyze_include_flags_match_cli_modes() {
    let r = TestRepo::new();
    r.write("src/lib.rs", "fn a() {}\nfn b() { a(); }\n");
    let base = r.commit("base");
    r.write(
        "src/lib.rs",
        "fn a() {\n    let _x = 1;\n}\nfn b() { a(); }\n",
    );
    let target = r.commit("modify");

    // include_graph = false -> graph_stats null, risk_assessment null
    let p_no_graph = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
        "include_graph": false,
    })
    .to_string();
    let (s1, b1) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(p_no_graph),
    )
    .await;
    assert_eq!(s1, StatusCode::OK);
    assert!(b1["graph_stats"].is_null());
    assert!(b1["risk_assessment"].is_null());

    // include_risk = false -> graph_stats present, risk_assessment null
    let p_no_risk = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
        "include_risk": false,
    })
    .to_string();
    let (s2, b2) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(p_no_risk),
    )
    .await;
    assert_eq!(s2, StatusCode::OK);
    assert!(b2["graph_stats"].is_object());
    assert!(b2["risk_assessment"].is_null());
}

#[tokio::test]
async fn analyze_concurrent_requests_are_safe_and_deterministic() {
    let r = TestRepo::new();
    r.write(
        "src/lib.rs",
        "mod a;\nmod b;\nfn root() {\n    crate::a::one();\n}\n",
    );
    r.write("src/a.rs", "pub fn one() {\n    crate::b::two();\n}\n");
    r.write("src/b.rs", "pub fn two() {}\n");
    let base = r.commit("base");
    r.write("src/b.rs", "pub fn two() {\n    let _x = 1;\n}\n");
    let target = r.commit("change two");

    // Deliberately cap concurrency at 2 while firing 6 parallel requests.
    let app = build_router(AppState::new(2));
    let payload = json!({
        "repo_path": r.path().to_string_lossy(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let mut handles = Vec::new();
    for _ in 0..6 {
        let app_clone = app.clone();
        let body_clone = payload.clone();
        handles.push(tokio::spawn(async move {
            send_json(app_clone, Method::POST, "/api/analyze", Some(body_clone)).await
        }));
    }

    let mut first: Option<Value> = None;
    for h in handles {
        let (status, body) = h.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
        match &first {
            None => first = Some(body),
            Some(expected) => assert_eq!(&body, expected),
        }
    }
}

#[tokio::test]
async fn analyze_demo_repo_if_present() {
    let demo = Path::new("D:/Rust/Samples/ChangeLensDemo");
    if !demo.is_dir() {
        return;
    }

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": "D:/Rust/Samples/ChangeLensDemo",
        "base_ref": "HEAD~1",
        "target_ref": "HEAD",
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["graph_stats"]["crate_root_count"], 0);
    assert_eq!(body["risk_assessment"]["data_completeness_pct"], 40);
    assert_eq!(
        body["risk_assessment"]["factors"][0]["status"],
        "Unavailable"
    );
    assert_eq!(
        body["risk_assessment"]["factors"][1]["status"],
        "Unavailable"
    );
    assert_eq!(body["risk_assessment"]["factors"][2]["status"], "Available");
    assert_eq!(body["risk_assessment"]["factors"][3]["status"], "Available");
}

#[tokio::test]
async fn analyze_oversized_body_returns_413() {
    let app = build_router(AppState::default());
    let padding = "a".repeat(MAX_REQUEST_BODY_BYTES + 128);
    let oversized = format!(r#"{{"repo_path":".","base_ref":"HEAD~1","target_ref":"{padding}"}}"#);

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(oversized)).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
    assert_eq!(body["error"]["code"], "PAYLOAD_TOO_LARGE");
    assert!(body["error"]["message"].as_str().is_some());
}

#[tokio::test]
async fn analyze_unsupported_content_type_returns_415() {
    let app = build_router(AppState::default());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/analyze")
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from(
            r#"{"repo_path":".","base_ref":"HEAD~1","target_ref":"HEAD"}"#,
        ))
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();

    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{body}");
    assert_eq!(body["error"]["code"], "UNSUPPORTED_MEDIA_TYPE");
    assert!(body["error"]["message"].as_str().is_some());
}

#[tokio::test]
async fn analyze_exports_resolved_edges_even_when_all_callers_also_changed() {
    let repo = TestRepo::new();
    repo.write(
        "src/lib.rs",
        "mod helper;\npub fn entry() {\n    helper::work();\n}\n",
    );
    repo.write("src/helper.rs", "pub fn work() {}\n");
    let base = repo.commit("base");

    // Modify both caller and callee in the same commit range.
    repo.write(
        "src/lib.rs",
        "mod helper;\npub fn entry() {\n    helper::work();\n    let _x = 1;\n}\n",
    );
    repo.write("src/helper.rs", "pub fn work() {\n    let _y = 2;\n}\n");
    let target = repo.commit("modify both");

    let app = build_router(AppState::default());
    let payload = json!({
        "repo_path": repo.path().to_str().unwrap(),
        "base_ref": base,
        "target_ref": target,
    })
    .to_string();

    let (status, body) = send_json(app, Method::POST, "/api/analyze", Some(payload)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // No unchanged external callers exist, so reverse BFS impact arrays are empty.
    assert_eq!(body["directly_impacted"].as_array().unwrap().len(), 0);
    assert_eq!(body["indirectly_impacted"].as_array().unwrap().len(), 0);
    // Yet the verified cross-file edge entry -> helper::work is exported faithfully.
    let edges = body["resolved_edges"].as_array().unwrap();
    assert_eq!(edges.len(), 1, "{body}");
    assert_eq!(body["graph_stats"]["edge_count"], 1);
    assert_eq!(edges[0]["caller"]["fn_name"], "entry");
    assert_eq!(edges[0]["callee"]["fn_name"], "work");
    assert_eq!(edges[0]["call_site"]["file"], "src/lib.rs");
    assert_eq!(edges[0]["resolution_method"], "UnambiguousFreeCall");
}

#[tokio::test]
async fn discover_normal_repo_refresh_and_uncommitted_changes() {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn a() {}\n");
    let c1 = repo.commit("initial commit");
    repo.write("src/lib.rs", "pub fn a() { let _x = 1; }\n");
    let c2 = repo.commit("second commit");

    let payload = json!({ "repo_path": repo.path().to_str().unwrap() }).to_string();
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["is_empty"], false);
    assert_eq!(body["detached_head"], false);
    assert_eq!(body["working_tree_dirty"], false);
    assert_eq!(body["head_commit"]["hash"], c2);
    assert_eq!(body["recent_commits"].as_array().unwrap().len(), 2);
    assert_eq!(body["suggested_comparison"]["base_hash"], c1);
    assert_eq!(body["suggested_comparison"]["target_hash"], c2);
    assert_eq!(
        body["suggested_comparison"]["label"],
        "Previous Commit → Current HEAD"
    );

    // Add a new commit and an uncommitted change, then refresh discovery.
    repo.write("src/lib.rs", "pub fn a() { let _x = 2; }\n");
    let c3 = repo.commit("third commit");
    std::fs::write(repo.path().join("README.md"), "uncommitted\n").unwrap();

    let (status2, body2) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(payload),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "{body2}");
    assert_eq!(body2["head_commit"]["hash"], c3);
    assert_eq!(body2["suggested_comparison"]["base_hash"], c2);
    assert_eq!(body2["suggested_comparison"]["target_hash"], c3);
    assert_eq!(body2["working_tree_dirty"], true);
    assert!(body2["working_tree_changed_count"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn discover_branch_switch_and_detached_head() {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn a() {}\n");
    let c1 = repo.commit("base");
    let c1_oid = git2::Oid::from_str(&c1).unwrap();
    let c1_commit = repo.repo.find_commit(c1_oid).unwrap();
    repo.repo.branch("feature", &c1_commit, false).unwrap();
    repo.repo.set_head("refs/heads/feature").unwrap();
    repo.write("src/lib.rs", "pub fn a() { let _f = 1; }\n");
    let c2 = repo.commit("feature work");

    let payload = json!({ "repo_path": repo.path().to_str().unwrap() }).to_string();
    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["current_branch"], "feature");
    assert_eq!(body["detached_head"], false);
    assert_eq!(body["head_commit"]["hash"], c2);
    assert!(body["branches"].as_array().unwrap().len() >= 2);

    // Switch to detached HEAD.
    repo.repo.set_head_detached(c1_oid).unwrap();
    let (status2, body2) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(payload),
    )
    .await;
    assert_eq!(status2, StatusCode::OK, "{body2}");
    assert_eq!(body2["detached_head"], true);
    assert!(body2["current_branch"].is_null());
    assert_eq!(body2["head_commit"]["hash"], c1);
}

#[tokio::test]
async fn discover_initial_commit_empty_repo_and_invalid_path() {
    // 1. Empty repository
    let empty = TestRepo::new();
    let (s_empty, b_empty) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(json!({ "repo_path": empty.path().to_str().unwrap() }).to_string()),
    )
    .await;
    assert_eq!(s_empty, StatusCode::OK, "{b_empty}");
    assert_eq!(b_empty["is_empty"], true);
    assert!(b_empty["head_commit"].is_null());
    assert!(b_empty["suggested_comparison"].is_null());
    assert_eq!(b_empty["recent_commits"].as_array().unwrap().len(), 0);

    // 2. Initial commit (no parent)
    empty.write("src/lib.rs", "pub fn init() {}\n");
    let _c1 = empty.commit("only commit");
    let (s_init, b_init) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(json!({ "repo_path": empty.path().to_str().unwrap() }).to_string()),
    )
    .await;
    assert_eq!(s_init, StatusCode::OK, "{b_init}");
    assert_eq!(b_init["is_empty"], false);
    assert_eq!(b_init["head_commit"]["is_initial"], true);
    assert!(b_init["suggested_comparison"].is_null());

    // 3. Invalid path
    let (s_bad, b_bad) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(json!({ "repo_path": "Z:/does/not/exist/changelens" }).to_string()),
    )
    .await;
    assert_eq!(s_bad, StatusCode::BAD_REQUEST, "{b_bad}");
    assert_eq!(b_bad["error"]["code"], "INVALID_REPO_PATH");
}

#[tokio::test]
async fn discover_merge_commit_uses_first_parent() {
    let repo = TestRepo::new();
    repo.write("src/lib.rs", "pub fn base() {}\n");
    let base = repo.commit("base");
    let base_oid = git2::Oid::from_str(&base).unwrap();
    let base_commit = repo.repo.find_commit(base_oid).unwrap();

    // Advance main/default branch (first parent).
    repo.write("src/lib.rs", "pub fn base() { let _m = 1; }\n");
    let p1 = repo.commit("main change");
    let p1_oid = git2::Oid::from_str(&p1).unwrap();
    let p1_commit = repo.repo.find_commit(p1_oid).unwrap();

    // Create side branch commit (second parent).
    repo.repo.branch("side", &base_commit, false).unwrap();
    let sig = repo.repo.signature().unwrap();
    let side_tree = {
        let mut idx = repo.repo.index().unwrap();
        std::fs::write(repo.path().join("side.rs"), "pub fn s() {}\n").unwrap();
        idx.add_path(Path::new("side.rs")).unwrap();
        idx.write().unwrap();
        let oid = idx.write_tree().unwrap();
        repo.repo.find_tree(oid).unwrap()
    };
    let side_oid = repo
        .repo
        .commit(
            Some("refs/heads/side"),
            &sig,
            &sig,
            "side change",
            &side_tree,
            &[&base_commit],
        )
        .unwrap();
    let side_commit = repo.repo.find_commit(side_oid).unwrap();

    // Merge commit on HEAD with parents [p1, side].
    let merge_tree = {
        let mut idx = repo.repo.index().unwrap();
        let oid = idx.write_tree().unwrap();
        repo.repo.find_tree(oid).unwrap()
    };
    let merge_oid = repo
        .repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            "merge side",
            &merge_tree,
            &[&p1_commit, &side_commit],
        )
        .unwrap();

    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(json!({ "repo_path": repo.path().to_str().unwrap() }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["head_commit"]["hash"], merge_oid.to_string());
    assert_eq!(body["head_commit"]["is_merge"], true);
    assert_eq!(body["suggested_comparison"]["is_merge_commit"], true);
    assert_eq!(body["suggested_comparison"]["base_hash"], p1);
    assert_eq!(
        body["suggested_comparison"]["label"],
        "First Parent → Merge HEAD"
    );
}

#[tokio::test]
async fn legacy_local_endpoints_reject_github_urls_explicitly() {
    let url = "https://github.com/sindhujamerugu/AI-Incident-Response-Agent";

    let (s1, b1) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/repo/discover",
        Some(json!({ "repo_path": url }).to_string()),
    )
    .await;
    assert_eq!(s1, StatusCode::BAD_REQUEST, "{b1}");
    assert_eq!(b1["error"]["code"], "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT");

    let (s2, b2) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(
            json!({
                "repo_path": url,
                "base_ref": "HEAD~1",
                "target_ref": "HEAD"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(s2, StatusCode::BAD_REQUEST, "{b2}");
    assert_eq!(b2["error"]["code"], "INVALID_GITHUB_URL_ON_LOCAL_ENDPOINT");
}

#[tokio::test]
async fn unsupported_only_diff_reports_no_supported_files_and_unknown_risk() {
    let repo = TestRepo::new();
    repo.write("app.py", "def run():\n    return 1\n");
    repo.write("styles.css", "body { color: black; }\n");
    repo.write("README.md", "# Demo\n");
    repo.commit("base");

    repo.write("app.py", "def run():\n    return 2\n");
    repo.write("styles.css", "body { color: white; }\n");
    repo.write("README.md", "# Updated Demo\n");
    repo.commit("target");

    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(
            json!({
                "repo_path": repo.path().to_str().unwrap(),
                "base_ref": "HEAD~1",
                "target_ref": "HEAD",
                "include_graph": true,
                "include_risk": true
            })
            .to_string(),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["metadata"]["any_changed_files"], true);
    assert_eq!(
        body["analysis_coverage"]["analysis_status"],
        "NoSupportedFiles"
    );
    assert_eq!(body["analysis_coverage"]["total_changed_files"], 3);
    assert_eq!(body["analysis_coverage"]["analyzed_file_count"], 0);
    assert_eq!(body["analysis_coverage"]["unsupported_file_count"], 3);
    assert!(body["risk_assessment"]["score"].is_null());
    assert_eq!(body["risk_assessment"]["level"], "Unknown");
    assert_eq!(body["risk_assessment"]["data_completeness_pct"], 0);
    assert_eq!(body["risk_assessment"]["risk_category"], "UNKNOWN");
    assert!(body["risk_assessment"]["intelligence_score"].is_null());
    assert_eq!(body["risk_assessment"]["confidence"]["band"], "NONE");
    assert_eq!(body["risk_assessment"]["confidence"]["score_pct"], 0);
    assert_eq!(
        body["risk_assessment"]["historical_validation"]["feasible"],
        false
    );
    for f in body["risk_assessment"]["factors"].as_array().unwrap() {
        assert_eq!(
            f["status"], "Unavailable",
            "factor must be Unavailable: {f}"
        );
    }
}

#[tokio::test]
async fn js_ts_end_to_end_impact_added_modified_deleted_renamed_and_partial() {
    let repo = TestRepo::new();
    repo.write("package.json", "{}");
    repo.write(
        "src/api.js",
        "export async function getIncidents() {\n  return [];\n}\nexport function obsolete() {\n  return 0;\n}\n",
    );
    repo.write(
        "src/service.ts",
        "import { getIncidents } from './api';\nexport function loadBoard() {\n  return getIncidents();\n}\n",
    );
    repo.write(
        "src/DashboardPage.tsx",
        "import { loadBoard } from './service';\nexport const DashboardPage = () => {\n  return loadBoard();\n};\n",
    );
    repo.write(
        "src/legacy.js",
        "export function removedFn() { return 1; }\n",
    );
    repo.write("src/oldUtil.js", "export function util() { return 1; }\n");
    repo.write("src/app.css", "body { margin: 0; }\n");
    let base_sha = repo.commit("base");

    repo.write(
        "src/api.js",
        "export async function getIncidents() {\n  return ['updated'];\n}\nexport function addedHelper() {\n  return 42;\n}\n",
    );
    repo.write("src/newUtil.js", "export function util() { return 1; }\n");
    repo.write(
        "src/added.jsx",
        "export function AddedComp() { return null; }\n",
    );
    repo.write("src/app.css", "body { margin: 8px; }\n");
    std::fs::remove_file(repo.path().join("src/legacy.js")).unwrap();
    std::fs::remove_file(repo.path().join("src/oldUtil.js")).unwrap();
    {
        let mut idx = repo.repo.index().unwrap();
        idx.remove_path(Path::new("src/legacy.js")).unwrap();
        idx.remove_path(Path::new("src/oldUtil.js")).unwrap();
        idx.write().unwrap();
    }
    let target_sha = repo.commit("target");

    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(
            json!({
                "repo_path": repo.path().to_str().unwrap(),
                "base_ref": base_sha,
                "target_ref": target_sha,
                "include_graph": true,
                "include_risk": true
            })
            .to_string(),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["analysis_coverage"]["analysis_status"], "Partial");
    assert_eq!(body["analysis_coverage"]["unsupported_file_count"], 1);
    assert_eq!(
        body["analysis_coverage"]["unsupported_files"][0]["new_path"],
        "src/app.css"
    );

    let file_statuses: Vec<(&str, &str)> = body["changed_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let p = if f["new_path"].as_str().unwrap().is_empty() {
                f["old_path"].as_str().unwrap()
            } else {
                f["new_path"].as_str().unwrap()
            };
            (p, f["status"].as_str().unwrap())
        })
        .collect();
    assert!(
        file_statuses.contains(&("src/api.js", "Modified")),
        "{file_statuses:?}"
    );
    assert!(
        file_statuses.contains(&("src/added.jsx", "Added")),
        "{file_statuses:?}"
    );
    assert!(
        file_statuses.contains(&("src/legacy.js", "Deleted")),
        "{file_statuses:?}"
    );
    assert!(
        file_statuses.contains(&("src/newUtil.js", "Renamed")),
        "{file_statuses:?}"
    );

    let direct: Vec<&str> = body["directly_impacted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["symbol"]["fn_name"].as_str().unwrap())
        .collect();
    let indirect: Vec<&str> = body["indirectly_impacted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["symbol"]["fn_name"].as_str().unwrap())
        .collect();
    assert!(
        direct.contains(&"loadBoard"),
        "expected direct impact loadBoard: {body}"
    );
    assert!(
        indirect.contains(&"DashboardPage"),
        "expected indirect impact DashboardPage: {body}"
    );
    assert!(body["risk_assessment"]["score"].as_u64().is_some());
}

#[tokio::test]
async fn real_ai_incident_response_agent_snapshot_if_cached() {
    let bare = std::path::Path::new(
        ".changelens-cache/public/sindhujamerugu__AI-Incident-Response-Agent.git",
    );
    if !bare.exists() {
        return;
    }

    let (status, body) = send_json(
        build_router(AppState::default()),
        Method::POST,
        "/api/analyze",
        Some(
            json!({
                "repo_path": bare.to_str().unwrap(),
                "base_ref": "caae06b096edd77cba7cbc258bae7837a2a31a63",
                "target_ref": "0534a6702b5a8c08184e68af1478e1f44827635b",
                "include_graph": true,
                "include_risk": true
            })
            .to_string(),
        ),
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["analysis_coverage"]["total_changed_files"], 21);
    assert_eq!(body["analysis_coverage"]["analyzed_file_count"], 20);
    assert_eq!(body["analysis_coverage"]["unsupported_file_count"], 1);
    assert_eq!(body["analysis_coverage"]["analysis_status"], "Partial");
    assert_eq!(
        body["analysis_coverage"]["unsupported_files"][0]["new_path"],
        "frontend/src/index.css"
    );

    let edges = body["resolved_edges"].as_array().unwrap();
    let has_dashboard_to_get_incidents = edges.iter().any(|e| {
        e["caller"]["file"] == "frontend/src/pages/DashboardPage.jsx"
            && e["caller"]["fn_name"] == "DashboardPage"
            && e["callee"]["file"] == "frontend/src/services/api.js"
            && e["callee"]["fn_name"] == "getIncidents"
    });
    assert!(
        has_dashboard_to_get_incidents,
        "expected DashboardPage.jsx -> api.js::getIncidents edge; total edges = {}",
        edges.len()
    );
    assert!(
        body["risk_assessment"]["intelligence_score"]
            .as_u64()
            .is_some()
    );
    assert!(matches!(
        body["risk_assessment"]["risk_category"].as_str(),
        Some("MEDIUM" | "HIGH" | "CRITICAL")
    ));
    assert_eq!(body["risk_assessment"]["confidence"]["band"], "LOW");
    assert_eq!(
        body["risk_assessment"]["dimensions"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        body["risk_assessment"]["historical_validation"]["feasible"],
        false
    );
    let rm = &body["graph_stats"]["resolution_metrics"];
    let sum = rm["resolved_call_sites"].as_u64().unwrap()
        + rm["ambiguous_call_sites"].as_u64().unwrap()
        + rm["unsupported_call_sites"].as_u64().unwrap()
        + rm["unresolved_call_sites"].as_u64().unwrap();
    assert_eq!(sum, rm["total_call_sites"].as_u64().unwrap());
}
