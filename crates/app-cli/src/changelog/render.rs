//! Commit subject parsing, linkification, checksum parsing, and Markdown rendering.

use std::collections::BTreeMap;

use super::CommitEntry;

/// Parsed SHA-256 checksum entry for a release artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactChecksum {
    pub filename: String,
    pub sha256: String,
}

/// Ordered changelog sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Features,
    Fixes,
    Performance,
    CiAndTooling,
    Documentation,
    Other,
}

impl Section {
    pub fn heading(self) -> &'static str {
        match self {
            Self::Features => "Features",
            Self::Fixes => "Fixes",
            Self::Performance => "Performance & Refactoring",
            Self::CiAndTooling => "CI & Tooling",
            Self::Documentation => "Documentation",
            Self::Other => "Other",
        }
    }
}

/// Parsed representation of a single commit subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCommit {
    pub section: Section,
    pub scope: Option<String>,
    pub breaking: bool,
    pub description: String,
}

/// Parses a single commit subject into a structured changelog entry, or `None` for noisy commits.
pub fn parse_commit_subject(raw: &str) -> Option<ParsedCommit> {
    let cleaned = strip_ci_skip_tags(raw).trim().to_string();
    if cleaned.is_empty() || is_noisy_subject(&cleaned) {
        return None;
    }

    if let Some(parsed) = try_parse_conventional(&cleaned) {
        return Some(parsed);
    }

    Some(ParsedCommit {
        section: Section::Other,
        scope: None,
        breaking: false,
        description: cleaned,
    })
}

fn is_noisy_subject(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.starts_with("merge branch ")
        || lower.starts_with("merge remote-tracking branch ")
        || lower.starts_with("merge pull request ")
        || lower.starts_with("chore(release):")
        || lower.starts_with("chore(release)!:")
        || lower == "wip"
        || lower.starts_with("wip:")
        || lower.starts_with("wip ")
}

fn strip_ci_skip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        if lower.starts_with("[skip ci]") {
            rest = &rest["[skip ci]".len()..];
        } else if lower.starts_with("[ci skip]") {
            rest = &rest["[ci skip]".len()..];
        } else {
            let ch = rest.chars().next().unwrap_or('\0');
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn try_parse_conventional(s: &str) -> Option<ParsedCommit> {
    let (prefix, rest) = s.split_once(':')?;
    let description = rest.trim();
    if description.is_empty() {
        return None;
    }

    let (prefix, breaking) = match prefix.strip_suffix('!') {
        Some(p) => (p, true),
        None => (prefix, false),
    };

    let (kind, scope) = if let Some((k, sc_rest)) = prefix.split_once('(') {
        let sc = sc_rest.strip_suffix(')')?.trim();
        if sc.is_empty() || sc.contains('(') || sc.contains(')') {
            return None;
        }
        (k, Some(sc.to_string()))
    } else {
        (prefix, None)
    };

    if kind.is_empty() || !kind.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }

    let section = match kind.to_ascii_lowercase().as_str() {
        "feat" => Section::Features,
        "fix" | "revert" => Section::Fixes,
        "perf" | "refactor" => Section::Performance,
        "ci" | "chore" | "build" | "test" | "style" => Section::CiAndTooling,
        "docs" => Section::Documentation,
        _ => return None,
    };

    Some(ParsedCommit {
        section,
        scope,
        breaking,
        description: description.to_string(),
    })
}

/// Converts `#123` references into GitHub issue/PR links when `repo_url` is set.
pub fn linkify_issue_refs(text: &str, repo_url: Option<&str>) -> String {
    let Some(base) = repo_url.map(|u| u.trim_end_matches('/')) else {
        return text.to_string();
    };
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 32);
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'#' {
            let prev_ok = i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b'[');
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let next_ok =
                j == bytes.len() || !(bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_');
            if prev_ok && j > i + 1 && next_ok {
                let num = &text[i + 1..j];
                out.push_str(&format!("[#{num}]({base}/issues/{num})"));
                i = j;
                continue;
            }
        }
        let ch = text[i..].chars().next().unwrap_or('\0');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Parses a `SHA256SUMS.txt` file into sorted `(filename, sha256)` entries.
pub fn parse_checksums(content: &str) -> Vec<ArtifactChecksum> {
    let mut items = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((sha, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let fname = rest.trim().trim_start_matches('*').trim_start_matches("./");
        if fname.is_empty() || fname == "SHA256SUMS.txt" {
            continue;
        }
        items.push(ArtifactChecksum {
            filename: fname.to_string(),
            sha256: sha.to_ascii_lowercase(),
        });
    }
    items.sort_by(|a, b| a.filename.cmp(&b.filename));
    items
}

fn target_label_for_artifact(filename: &str) -> &'static str {
    if filename.contains("linux-x86_64") {
        "Linux (`x86_64-unknown-linux-gnu`)"
    } else if filename.contains("windows-x86_64") {
        "Windows (`x86_64-pc-windows-msvc`)"
    } else if filename.contains("macos-arm64") {
        "macOS Apple Silicon (`aarch64-apple-darwin`)"
    } else if filename.contains("macos-x86_64") {
        "macOS Intel (`x86_64-apple-darwin`)"
    } else {
        "Archive"
    }
}

/// Renders the final Markdown release notes from structured inputs.
pub fn render_changelog(
    commits: &[CommitEntry],
    prev_ref: Option<&str>,
    tag: Option<&str>,
    to_ref: &str,
    repo_url: Option<&str>,
    run_url: Option<&str>,
    checksums: &[ArtifactChecksum],
) -> String {
    let mut md = String::new();
    let clean_repo = repo_url.map(|u| u.trim_end_matches('/'));

    match tag {
        Some(t) => md.push_str(&format!("# Chromaturm `{t}`\n\n")),
        None => md.push_str("# Chromaturm Release Notes\n\n"),
    }

    match (prev_ref, clean_repo) {
        (Some(prev), Some(base)) => {
            let end_ref = tag.unwrap_or(to_ref);
            md.push_str(&format!(
                "**Full Changelog:** [`{prev}...{end_ref}`]({base}/compare/{prev}...{end_ref})\n\n"
            ));
        }
        (Some(prev), None) => {
            let end_ref = tag.unwrap_or(to_ref);
            md.push_str(&format!("**Range:** `{prev}..{end_ref}`\n\n"));
        }
        (None, _) => {
            md.push_str("Initial automated release build from `main`.\n\n");
        }
    }

    let mut grouped: BTreeMap<Section, Vec<String>> = BTreeMap::new();
    for entry in commits {
        let Some(parsed) = parse_commit_subject(&entry.subject) else {
            continue;
        };
        let desc = linkify_issue_refs(&parsed.description, clean_repo);
        let commit_ref = match clean_repo {
            Some(base) => format!("[`{}`]({base}/commit/{})", entry.short_sha, entry.full_sha),
            None => format!("`{}`", entry.short_sha),
        };
        let mut bullet = String::from("- ");
        if parsed.breaking {
            bullet.push_str("**BREAKING:** ");
        }
        if let Some(scope) = parsed.scope {
            bullet.push_str(&format!("**{scope}:** "));
        }
        bullet.push_str(&format!("{desc} ({commit_ref})"));
        grouped.entry(parsed.section).or_default().push(bullet);
    }

    if grouped.is_empty() {
        match prev_ref {
            Some(prev) => md.push_str(&format!("_No user-facing changes since `{prev}`._\n\n")),
            None => md.push_str("_No commits found in range._\n\n"),
        }
    } else {
        for (section, bullets) in &grouped {
            md.push_str(&format!("## {}\n\n", section.heading()));
            for b in bullets {
                md.push_str(b);
                md.push('\n');
            }
            md.push('\n');
        }
    }

    if !checksums.is_empty() || run_url.is_some() {
        md.push_str("## Artifacts & Verification\n\n");
        if !checksums.is_empty() {
            md.push_str("| Platform | Archive | SHA-256 |\n");
            md.push_str("| --- | --- | --- |\n");
            for item in checksums {
                md.push_str(&format!(
                    "| {} | `{}` | `{}` |\n",
                    target_label_for_artifact(&item.filename),
                    item.filename,
                    item.sha256
                ));
            }
            md.push_str(
                "\nVerify downloads with `sha256sum -c SHA256SUMS.txt` (Linux), `shasum -a 256 -c SHA256SUMS.txt` (macOS), or `Get-FileHash -Algorithm SHA256 <archive>` (Windows PowerShell).\n\n",
            );
        }
        if let Some(url) = run_url {
            md.push_str(&format!("- **CI Build Run:** {url}\n"));
        }
    }

    md
}
