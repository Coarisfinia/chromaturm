//! Deterministic pure-Rust changelog & release-notes generator (`chromaturm-cli changelog`).

mod render;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub use render::{
    ArtifactChecksum, ParsedCommit, Section, linkify_issue_refs, parse_checksums,
    parse_commit_subject, render_changelog,
};

/// Options controlling changelog generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangelogOptions {
    pub repo_root: PathBuf,
    pub from: Option<String>,
    pub to: String,
    pub tag: Option<String>,
    pub tag_prefix: String,
    pub repo_url: Option<String>,
    pub run_url: Option<String>,
    pub checksums_path: Option<PathBuf>,
}

impl Default for ChangelogOptions {
    fn default() -> Self {
        Self {
            repo_root: PathBuf::from("."),
            from: None,
            to: "HEAD".to_string(),
            tag: None,
            tag_prefix: "main-".to_string(),
            repo_url: None,
            run_url: None,
            checksums_path: None,
        }
    }
}

/// Raw git commit metadata extracted from `git log`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitEntry {
    pub full_sha: String,
    pub short_sha: String,
    pub subject: String,
}

/// CLI entrypoint for `chromaturm-cli changelog`.
pub fn run_cli(args: &[String]) -> ExitCode {
    let mut opts = ChangelogOptions::default();
    let mut output: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        let flag = args[i].as_str();
        let next = |flag: &str, idx: usize| -> Result<String, String> {
            args.get(idx + 1)
                .cloned()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        let res: Result<(), String> = match flag {
            "-h" | "--help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "--repo-root" => next(flag, i).map(|v| {
                opts.repo_root = PathBuf::from(v);
                i += 1;
            }),
            "--from" => next(flag, i).map(|v| {
                opts.from = (!v.is_empty()).then_some(v);
                i += 1;
            }),
            "--to" => next(flag, i).map(|v| {
                opts.to = v;
                i += 1;
            }),
            "--tag" => next(flag, i).map(|v| {
                opts.tag = (!v.is_empty()).then_some(v);
                i += 1;
            }),
            "--tag-prefix" => next(flag, i).map(|v| {
                opts.tag_prefix = v;
                i += 1;
            }),
            "--repo-url" => next(flag, i).map(|v| {
                opts.repo_url = (!v.is_empty()).then_some(v);
                i += 1;
            }),
            "--run-url" => next(flag, i).map(|v| {
                opts.run_url = (!v.is_empty()).then_some(v);
                i += 1;
            }),
            "--checksums" => next(flag, i).map(|v| {
                opts.checksums_path = Some(PathBuf::from(v));
                i += 1;
            }),
            "--output" => next(flag, i).map(|v| {
                output = Some(PathBuf::from(v));
                i += 1;
            }),
            other => Err(format!("unknown argument '{other}' for changelog")),
        };
        if let Err(e) = res {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
        i += 1;
    }

    match generate_changelog(&opts) {
        Ok(md) => {
            if let Some(path) = output {
                if let Err(e) = fs::write(&path, &md) {
                    eprintln!("error: failed to write '{}': {e}", path.display());
                    return ExitCode::from(1);
                }
            } else {
                print!("{md}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn print_help() {
    eprintln!(
        "Usage: chromaturm-cli changelog [options]

Options:
  --repo-root <dir>     Git repository root (default: .)
  --from <ref>          Starting git ref, exclusive (auto-detects latest <tag-prefix>* tag if omitted)
  --to <ref>            Ending git ref, inclusive (default: HEAD)
  --tag <name>          Release tag name for heading and compare link
  --tag-prefix <pfx>    Prefix for previous-tag auto-detection (default: main-)
  --repo-url <url>      GitHub repository URL for PR/issue/commit links
  --run-url <url>       CI workflow run URL for the verification section
  --checksums <path>    Path to SHA256SUMS.txt to include artifact table
  --output <path>       Write Markdown output to a file instead of stdout"
    );
}

/// Generates a complete Markdown changelog from git history and optional checksums.
pub fn generate_changelog(opts: &ChangelogOptions) -> Result<String, String> {
    let prev_ref = match &opts.from {
        Some(r) => Some(r.clone()),
        None => find_previous_tag(
            &opts.repo_root,
            &opts.to,
            &opts.tag_prefix,
            opts.tag.as_deref(),
        )?,
    };
    let commits = read_git_commits(&opts.repo_root, prev_ref.as_deref(), &opts.to)?;
    let checksums = match &opts.checksums_path {
        Some(path) => {
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("failed to read checksums '{}': {e}", path.display()))?;
            parse_checksums(&raw)
        }
        None => Vec::new(),
    };

    Ok(render_changelog(
        &commits,
        prev_ref.as_deref(),
        opts.tag.as_deref(),
        &opts.to,
        opts.repo_url.as_deref(),
        opts.run_url.as_deref(),
        &checksums,
    ))
}

/// Finds the most recent tag matching `<tag_prefix>*` merged into `to_ref`
/// that does not point to the same commit as `to_ref` and is not `exclude_tag`.
pub fn find_previous_tag(
    repo_root: &Path,
    to_ref: &str,
    tag_prefix: &str,
    exclude_tag: Option<&str>,
) -> Result<Option<String>, String> {
    let to_sha = run_git(repo_root, &["rev-parse", &format!("{to_ref}^{{commit}}")])?;
    let to_sha = to_sha.trim();
    let pattern = format!("{tag_prefix}*");
    let tags_out = run_git(
        repo_root,
        &[
            "tag",
            "--merged",
            to_ref,
            "--sort=-v:refname",
            "--list",
            &pattern,
        ],
    )?;

    for raw_tag in tags_out.lines() {
        let tag = raw_tag.trim();
        if tag.is_empty() || exclude_tag == Some(tag) {
            continue;
        }
        let tag_sha = run_git(repo_root, &["rev-parse", &format!("{tag}^{{commit}}")])?;
        if tag_sha.trim() == to_sha {
            continue;
        }
        return Ok(Some(tag.to_string()));
    }
    Ok(None)
}

/// Reads non-merge commits in `(from_ref..to_ref]` (or all commits reachable from `to_ref`).
pub fn read_git_commits(
    repo_root: &Path,
    from_ref: Option<&str>,
    to_ref: &str,
) -> Result<Vec<CommitEntry>, String> {
    let range = match from_ref {
        Some(from) => format!("{from}..{to_ref}"),
        None => to_ref.to_string(),
    };
    let out = run_git(
        repo_root,
        &["log", "--no-merges", "--format=%H%x1f%h%x1f%s", &range],
    )?;

    let mut entries = Vec::new();
    for line in out.lines() {
        let mut parts = line.splitn(3, '\x1f');
        let (Some(full), Some(short), Some(subject)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if full.is_empty() || subject.trim().is_empty() {
            continue;
        }
        entries.push(CommitEntry {
            full_sha: full.trim().to_string(),
            short_sha: short.trim().to_string(),
            subject: subject.trim().to_string(),
        });
    }
    Ok(entries)
}

fn run_git(repo_root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to execute git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git {} failed: {}", args.join(" "), stderr.trim()));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("non-UTF-8 git output: {e}"))
}

#[cfg(test)]
mod tests;
