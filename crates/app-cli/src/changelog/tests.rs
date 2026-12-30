use std::fs;
use std::path::Path;
use std::process::Command;

use super::*;

#[test]
fn parses_conventional_commits_and_maps_sections() {
    let f = parse_commit_subject("feat(common-sense): Pawn Common Sense AI slice (#34) (#51)")
        .expect("feat");
    assert_eq!(f.section, Section::Features);
    assert_eq!(f.scope.as_deref(), Some("common-sense"));
    assert!(!f.breaking);
    assert_eq!(f.description, "Pawn Common Sense AI slice (#34) (#51)");

    let brk = parse_commit_subject("feat(save)!: bump save schema v2").expect("breaking");
    assert_eq!(brk.section, Section::Features);
    assert!(brk.breaking);

    let fx = parse_commit_subject("fix: clamp camera zoom").expect("fix");
    assert_eq!(fx.section, Section::Fixes);
    assert_eq!(fx.scope, None);

    let pf = parse_commit_subject("perf: zero-alloc pathfinding").expect("perf");
    assert_eq!(pf.section, Section::Performance);

    let rf = parse_commit_subject("refactor(hygiene): enforce 500-LOC cap").expect("refactor");
    assert_eq!(rf.section, Section::Performance);

    let ci = parse_commit_subject("ci: enforce zero soft gates").expect("ci");
    assert_eq!(ci.section, Section::CiAndTooling);

    let ch = parse_commit_subject("chore(ci,cli): add guardrails").expect("chore");
    assert_eq!(ch.section, Section::CiAndTooling);
    assert_eq!(ch.scope.as_deref(), Some("ci,cli"));

    let dc = parse_commit_subject("docs(architecture): update rig spec").expect("docs");
    assert_eq!(dc.section, Section::Documentation);

    let ot = parse_commit_subject("Initial commit without prefix").expect("other");
    assert_eq!(ot.section, Section::Other);
    assert_eq!(ot.description, "Initial commit without prefix");
}

#[test]
fn strips_noisy_commits_and_skip_ci_tags() {
    assert!(parse_commit_subject("Merge branch 'main' into feat/x").is_none());
    assert!(parse_commit_subject("Merge pull request #12 from org/branch").is_none());
    assert!(parse_commit_subject("chore(release): v0.1.0").is_none());
    assert!(parse_commit_subject("WIP: temporary hack").is_none());
    assert!(parse_commit_subject("   ").is_none());

    let cleaned = parse_commit_subject("docs: refresh README [Skip CI]").expect("docs");
    assert_eq!(cleaned.description, "refresh README");

    let cleaned2 = parse_commit_subject("ci: tweak cache [CI skip]").expect("ci");
    assert_eq!(cleaned2.description, "tweak cache");
}

#[test]
fn linkifies_pr_and_issue_refs_without_corrupting_words() {
    let url = Some("https://github.com/Coarisfinia/chromaturm/");
    assert_eq!(
        linkify_issue_refs("Pawn Common Sense AI slice (#34) (#51)", url),
        "Pawn Common Sense AI slice ([#34](https://github.com/Coarisfinia/chromaturm/issues/34)) ([#51](https://github.com/Coarisfinia/chromaturm/issues/51))"
    );
    // Avoid linking inside identifiers or hex-like tokens or already-linked refs.
    assert_eq!(
        linkify_issue_refs("color #ff00aa and foo#12 and [#5](url)", url),
        "color #ff00aa and foo#12 and [#5](url)"
    );
    // Without repo URL, leave untouched.
    assert_eq!(linkify_issue_refs("fix (#9)", None), "fix (#9)");
}

#[test]
fn parses_checksums_and_renders_artifact_table() {
    let sha_lin = "a".repeat(64);
    let sha_win = "B".repeat(64);
    let sha_mac_arm = "c".repeat(64);
    let sha_mac_x64 = "d".repeat(64);
    let raw = format!(
        "\
{sha_win}  chromaturm-windows-x86_64.zip
{sha_lin}  ./chromaturm-linux-x86_64.tar.gz
{sha_mac_arm} *chromaturm-macos-arm64.tar.gz
{sha_mac_x64}  chromaturm-macos-x86_64.tar.gz
{sha_lin}  SHA256SUMS.txt
invalid-line
"
    );
    let parsed = parse_checksums(&raw);
    assert_eq!(parsed.len(), 4);
    assert_eq!(parsed[0].filename, "chromaturm-linux-x86_64.tar.gz");
    assert_eq!(parsed[3].filename, "chromaturm-windows-x86_64.zip");
    assert_eq!(parsed[3].sha256, "b".repeat(64));

    let commits = vec![
        CommitEntry {
            full_sha: "1111111111111111111111111111111111111111".into(),
            short_sha: "1111111".into(),
            subject: "feat(ai): smart colonists (#51)".into(),
        },
        CommitEntry {
            full_sha: "2222222222222222222222222222222222222222".into(),
            short_sha: "2222222".into(),
            subject: "fix: avoid crash on resize (#52)".into(),
        },
    ];

    let md = render_changelog(
        &commits,
        Some("main-10-aaaaaaa"),
        Some("main-11-1111111"),
        "HEAD",
        Some("https://github.com/Coarisfinia/chromaturm"),
        Some("https://github.com/Coarisfinia/chromaturm/actions/runs/999"),
        &parsed,
    );

    assert!(md.contains("# Chromaturm `main-11-1111111`"));
    assert!(md.contains("compare/main-10-aaaaaaa...main-11-1111111"));
    assert!(md.contains("## Features"));
    assert!(md.contains("**ai:** smart colonists ([#51]("));
    assert!(md.contains("## Fixes"));
    assert!(md.contains("## Artifacts & Verification"));
    assert!(md.contains("Linux (`x86_64-unknown-linux-gnu`)"));
    assert!(md.contains("Windows (`x86_64-pc-windows-msvc`)"));
    assert!(md.contains("macOS Apple Silicon (`aarch64-apple-darwin`)"));
    assert!(md.contains("macOS Intel (`x86_64-apple-darwin`)"));
    assert!(md.contains("actions/runs/999"));
}

#[test]
fn handles_empty_commit_list_gracefully() {
    let md = render_changelog(&[], Some("main-1-abcdef0"), None, "HEAD", None, None, &[]);
    assert!(md.contains("No user-facing changes since `main-1-abcdef0`"));

    let initial = render_changelog(&[], None, Some("main-1-abcdef0"), "HEAD", None, None, &[]);
    assert!(initial.contains("Initial automated release build from `main`."));
    assert!(initial.contains("No commits found in range."));
}

fn git_in(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("run git");
    assert!(status.success(), "git {:?} failed", args);
}

#[test]
fn git_repo_auto_detects_previous_tag_and_first_release() {
    let tmp = std::env::temp_dir().join(format!(
        "chromaturm_changelog_git_test_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    git_in(&tmp, &["init", "-b", "main"]);
    fs::write(tmp.join("a.txt"), "1\n").unwrap();
    git_in(&tmp, &["add", "a.txt"]);
    git_in(&tmp, &["commit", "-m", "feat: initial engine (#1)"]);

    // First release: no prior main-* tag exists.
    let first = generate_changelog(&ChangelogOptions {
        repo_root: tmp.clone(),
        tag: Some("main-1-first".into()),
        repo_url: Some("https://github.com/Coarisfinia/chromaturm".into()),
        ..ChangelogOptions::default()
    })
    .expect("first changelog");
    assert!(first.contains("Initial automated release build from `main`."));
    assert!(first.contains("initial engine"));

    // Tag commit 1 as main-9, add commit 2 tagged main-10, then add commit 3.
    // Verifies numeric version-sort ordering (main-10-* > main-9-*).
    git_in(&tmp, &["tag", "main-9-first"]);
    fs::write(tmp.join("b.txt"), "2\n").unwrap();
    git_in(&tmp, &["add", "b.txt"]);
    git_in(&tmp, &["commit", "-m", "fix(hud): crisp borders (#2)"]);
    git_in(&tmp, &["tag", "main-10-second"]);

    fs::write(tmp.join("c.txt"), "3\n").unwrap();
    git_in(&tmp, &["add", "c.txt"]);
    git_in(&tmp, &["commit", "-m", "perf(sim): faster tick loop (#3)"]);
    // Also tag HEAD with the new tag to ensure exclude_tag / same-commit skipping works.
    git_in(&tmp, &["tag", "main-11-third"]);

    let third = generate_changelog(&ChangelogOptions {
        repo_root: tmp.clone(),
        tag: Some("main-11-third".into()),
        repo_url: Some("https://github.com/Coarisfinia/chromaturm".into()),
        ..ChangelogOptions::default()
    })
    .expect("third changelog");
    assert!(third.contains("main-10-second...main-11-third"));
    assert!(third.contains("faster tick loop"));
    assert!(!third.contains("crisp borders"));
    assert!(!third.contains("initial engine"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn parses_crlf_checksums_and_validates_cli_error_paths() {
    let sha = "e".repeat(64);
    let crlf = format!("{sha}  chromaturm-windows-x86_64.zip\r\n");
    let parsed = parse_checksums(&crlf);
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].filename, "chromaturm-windows-x86_64.zip");

    assert_eq!(run_cli(&["--help".into()]), ExitCode::SUCCESS);
    assert_eq!(run_cli(&["--unknown-flag".into()]), ExitCode::from(2));
    assert_eq!(run_cli(&["--tag".into()]), ExitCode::from(2));
}
