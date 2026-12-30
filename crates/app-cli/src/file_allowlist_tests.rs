use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{ALLOWED_EXACT_PATHS, ALLOWED_EXTENSIONS, check_files, validate_relative_path};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "chromaturm_file_allowlist_{prefix}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn all_allowed_exact_paths_and_extensions_pass() {
    for exact in ALLOWED_EXACT_PATHS {
        assert_eq!(
            validate_relative_path(exact),
            None,
            "expected exact path '{exact}' to be allowed"
        );
    }

    for ext in ALLOWED_EXTENSIONS {
        let lower = format!("crates/slice-demo/sample.{ext}");
        let upper = format!("docs/UPPER.{}", ext.to_ascii_uppercase());
        assert_eq!(
            validate_relative_path(&lower),
            None,
            "expected '{lower}' to be allowed"
        );
        assert_eq!(
            validate_relative_path(&upper),
            None,
            "expected '{upper}' (case-insensitive) to be allowed"
        );
    }
}

#[test]
fn disallowed_extensions_and_dotfiles_fail() {
    let banned_extensions = [
        "scripts/build.sh",
        "scripts/run.bash",
        "scripts/run.zsh",
        "tools/deploy.ps1",
        "tools/win.bat",
        "tools/win.cmd",
        "tools/gen.py",
        "web/app.js",
        "web/app.ts",
        ".claude/watcher.env",
        "config/local.env",
        "foo.json",
        "nested/config/bar.JSON",
        "foo.lock",
        "nested/Cargo.lock",
        "archive.tar.gz",
    ];

    for path in banned_extensions {
        let v = validate_relative_path(path);
        assert!(v.is_some(), "expected '{path}' to be rejected");
        let v = v.unwrap();
        assert_eq!(v.file, path);
        assert_eq!(v.rule, "disallowed_file_extension");
    }

    let banned_extensionless = [
        "README",
        "scripts/run",
        ".env",
        "nested/.env",
        "nested/.gitignore",
        "nested/LICENSE",
        "foo.",
        ".foo.txt",
        ".foo.rs",
        ".secret.toml",
        "nested/.harper-dictionary.txt",
    ];

    for path in banned_extensionless {
        let v = validate_relative_path(path);
        assert!(v.is_some(), "expected '{path}' to be rejected");
        let v = v.unwrap();
        assert_eq!(v.file, path);
        assert_eq!(v.rule, "disallowed_extensionless_file");
    }
}

#[test]
fn check_files_skips_git_target_and_dist_and_catches_nested_violations() {
    let root = temp_dir("walk");

    // Allowed exact paths and extensions.
    fs::write(root.join("LICENSE"), "MIT").unwrap();
    fs::write(root.join("Cargo.lock"), "").unwrap();
    fs::write(root.join(".gitignore"), "/target\n").unwrap();
    fs::write(root.join(".vale.ini"), "").unwrap();
    fs::write(root.join(".harper-dictionary.txt"), "").unwrap();
    fs::create_dir_all(root.join(".github/workflows")).unwrap();
    fs::write(root.join(".github/renovate.json"), "{}").unwrap();
    fs::write(root.join(".github/workflows/ci.yml"), "name: CI\n").unwrap();
    fs::create_dir_all(root.join("crates/slice-a/src")).unwrap();
    fs::write(root.join("crates/slice-a/src/lib.rs"), "").unwrap();
    fs::write(root.join("crates/slice-a/Cargo.toml"), "").unwrap();

    // Skipped directories containing banned files.
    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    fs::write(root.join(".git/hooks/pre-commit.sh"), "#!/bin/sh\n").unwrap();
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::write(root.join("target/debug/output.json"), "{}").unwrap();
    fs::create_dir_all(root.join("dist/slices")).unwrap();
    fs::write(root.join("dist/slices/slice.wasm"), "").unwrap();

    let clean = check_files(&root).expect("check_files clean");
    assert!(
        clean.passed,
        "expected clean pass, got: {:#?}",
        clean.violations
    );
    assert_eq!(clean.files_scanned, 9);

    // Now add banned files including nested ones.
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::write(root.join("scripts/build.sh"), "#!/bin/sh\n").unwrap();
    fs::create_dir_all(root.join(".claude")).unwrap();
    fs::write(root.join(".claude/watcher.env"), "FOO=bar\n").unwrap();
    fs::write(root.join("crates/slice-a/data.json"), "{}").unwrap();
    fs::write(root.join("README"), "no ext").unwrap();

    let dirty = check_files(&root).expect("check_files dirty");
    assert!(!dirty.passed);
    let flagged: Vec<&str> = dirty.violations.iter().map(|v| v.file.as_str()).collect();
    assert_eq!(
        flagged,
        vec![
            ".claude/watcher.env",
            "README",
            "crates/slice-a/data.json",
            "scripts/build.sh",
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_files_catches_nested_git_target_and_dist_dirs() {
    let root = temp_dir("nested_skipped_names");
    fs::create_dir_all(root.join("crates/slice-a/dist")).unwrap();
    fs::write(root.join("crates/slice-a/dist/evil.sh"), "#!/bin/sh\n").unwrap();
    fs::create_dir_all(root.join("docs/target")).unwrap();
    fs::write(root.join("docs/target/gen.py"), "print(1)\n").unwrap();
    fs::create_dir_all(root.join("sub/.git")).unwrap();
    fs::write(root.join("sub/.git/config"), "").unwrap();

    let report = check_files(&root).expect("check_files nested");
    assert!(!report.passed);
    let flagged: Vec<&str> = report.violations.iter().map(|v| v.file.as_str()).collect();
    assert_eq!(
        flagged,
        vec![
            "crates/slice-a/dist/evil.sh",
            "docs/target/gen.py",
            "sub/.git/config",
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn check_files_rejects_symlinks_without_following_them() {
    use std::os::unix::fs::symlink;

    let root = temp_dir("symlink");
    fs::write(root.join("LICENSE"), "MIT").unwrap();
    symlink(root.join("LICENSE"), root.join("link.rs")).unwrap();

    let report = check_files(&root).expect("check_files symlink");
    assert!(!report.passed);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].file, "link.rs");
    assert_eq!(report.violations[0].rule, "disallowed_symlink");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_files_allows_worktree_dot_git_file() {
    let root = temp_dir("worktree_git_file");
    fs::write(root.join(".git"), "gitdir: /some/repo/.git/worktrees/wt\n").unwrap();
    fs::write(root.join("LICENSE"), "MIT").unwrap();

    let report = check_files(&root).expect("check_files worktree");
    assert!(
        report.passed,
        "unexpected violations: {:#?}",
        report.violations
    );
    assert_eq!(report.files_scanned, 1);

    let _ = fs::remove_dir_all(&root);
}
