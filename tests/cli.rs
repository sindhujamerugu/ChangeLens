// libgit2-sys (via git2 0.19) calls Registry/CryptoAPI/Security functions
// from advapi32 without emitting rustc-link-lib=advapi32 on Windows MSVC.
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {}

use std::path::Path;
use std::process::Command;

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

#[test]
fn cli_binary_valid_end_to_end_and_invalid_ref() {
    let bin = env!("CARGO_BIN_EXE_changelens");
    let r = TestRepo::new();
    r.write(
        "src/lib.rs",
        "fn base_fn() {}\nfn mid_fn() {\n    base_fn();\n}\nfn top_fn() {\n    mid_fn();\n}\n",
    );
    let base = r.commit("base");

    r.write(
        "src/lib.rs",
        "fn base_fn() {\n    let _v = 1;\n}\nfn mid_fn() {\n    base_fn();\n}\nfn top_fn() {\n    mid_fn();\n}\n",
    );
    let target = r.commit("target");

    let ok = Command::new(bin)
        .args([
            "--repo",
            r.path().to_str().unwrap(),
            "--from",
            &base,
            "--to",
            &target,
        ])
        .output()
        .expect("failed to run changelens binary");
    assert!(
        ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("src/lib.rs::mid_fn"), "{stdout}");
    assert!(stdout.contains("src/lib.rs::top_fn"), "{stdout}");
    assert!(
        stdout.contains("Directly impacted functions (1):"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Indirectly impacted functions (1):"),
        "{stdout}"
    );

    let bad = Command::new(bin)
        .args([
            "--repo",
            r.path().to_str().unwrap(),
            "--from",
            "does-not-exist",
            "--to",
            &target,
        ])
        .output()
        .expect("failed to run changelens binary");
    assert!(!bad.status.success());
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(stderr.contains("Error:"), "{stderr}");
}

#[test]
fn cli_binary_no_graph_flag() {
    let bin = env!("CARGO_BIN_EXE_changelens");
    let r = TestRepo::new();
    r.write("src/lib.rs", "fn foo() {}\nfn bar() { foo(); }\n");
    let base = r.commit("base");
    r.write(
        "src/lib.rs",
        "fn foo() {\n    let _x = 1;\n}\nfn bar() { foo(); }\n",
    );
    let target = r.commit("target");

    let ok = Command::new(bin)
        .args([
            "--repo",
            r.path().to_str().unwrap(),
            "--from",
            &base,
            "--to",
            &target,
            "--no-graph",
        ])
        .output()
        .expect("failed to run changelens binary");
    assert!(ok.status.success());
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("foo [modified]"), "{stdout}");
    assert!(
        !stdout.contains("Dependency Graph & Impact Analysis"),
        "{stdout}"
    );
}
