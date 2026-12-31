//! Source and manifest checks for dynamic discovery. Rust token groups preserve
//! array boundaries even inside macros, while comments never become literals.
use crate::determinism::{GuardrailReport, Violation, is_prod_rs_file, normalize_rel_path};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::{collections::BTreeSet, fs, path::Path};
use syn::{
    spanned::Spanned,
    visit::{self, Visit},
};

pub fn check_no_slice_lists(root: &Path) -> Result<GuardrailReport, String> {
    let mut files = Vec::new();
    crate::file_allowlist::walk_workspace(root, root, &mut files, &mut Vec::new())?;
    let mut report = GuardrailReport {
        name: "check-no-slice-lists".into(),
        files_scanned: 0,
        passed: true,
        violations: Vec::new(),
    };
    let workspace = read_manifest(&root.join("Cargo.toml"))?;
    let mut namespaces = BTreeSet::new();
    for path in &files {
        if path.file_name().is_some_and(|n| n == "manifest.toml")
            && normalize_rel_path(root, path).starts_with("crates/slice-")
        {
            let manifest = read_manifest(path)?;
            if let Some(id) = manifest.get("id").and_then(|id| id.as_str()) {
                namespaces.insert(id.replace('-', "_"));
            }
        }
    }
    for path in files {
        let file = normalize_rel_path(root, &path);
        let mut parts = file.split('/');
        let host = parts.next() == Some("crates")
            && matches!(
                parts.next(),
                Some("core-shell" | "core-sim" | "app-chromaturm")
            );
        if host && parts.clone().eq(["Cargo.toml"]) {
            let manifest = read_manifest(&path)?;
            report.files_scanned += 1;
            for dep in forbidden_dependencies(&manifest, &workspace) {
                report.violations.push(Violation {
                    file: file.clone(),
                    line: 1,
                    rule: "slice_dependency".into(),
                    message: format!("host depends on {dep}"),
                });
            }
        }
        if !is_prod_rs_file(&path) || file.split('/').any(|p| p == "tests") {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
        report.files_scanned += 1;
        report
            .violations
            .extend(scan(&file, &text, host, &namespaces)?);
    }
    report.passed = report.violations.is_empty();
    Ok(report)
}

fn read_manifest(path: &Path) -> Result<toml::Value, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))
}

fn forbidden_dependencies(member: &toml::Value, root: &toml::Value) -> Vec<String> {
    let aliases = root.get("workspace").and_then(|v| v.get("dependencies"));
    let targets = member
        .get("target")
        .and_then(|v| v.as_table())
        .into_iter()
        .flat_map(|t| t.values());
    let mut banned = Vec::new();
    for section in std::iter::once(member).chain(targets) {
        for key in ["dependencies", "build-dependencies"] {
            let Some(deps) = section.get(key).and_then(|v| v.as_table()) else {
                continue;
            };
            for (name, dep) in deps {
                let resolved = if dep.get("workspace").and_then(|v| v.as_bool()) == Some(true) {
                    aliases.and_then(|a| a.get(name)).unwrap_or(dep)
                } else {
                    dep
                };
                let package = resolved
                    .get("package")
                    .and_then(|p| p.as_str())
                    .unwrap_or(name);
                let path = resolved.get("path").and_then(|v| v.as_str()).unwrap_or("");
                if package.starts_with("slice-")
                    || path.split(['/', '\\']).any(|s| s.starts_with("slice-"))
                {
                    banned.push(package.to_owned());
                }
            }
        }
    }
    banned
}

#[derive(Default)]
struct Tests(Vec<std::ops::Range<usize>>);
impl<'ast> Visit<'ast> for Tests {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        let attrs = match item {
            syn::Item::Mod(x) => &x.attrs,
            syn::Item::Fn(x) => &x.attrs,
            syn::Item::Const(x) => &x.attrs,
            syn::Item::Use(x) => &x.attrs,
            syn::Item::Static(x) => &x.attrs,
            _ => return visit::visit_item(self, item),
        };
        if attrs.iter().any(|a| {
            a.path().is_ident("test")
                || (a.path().is_ident("cfg")
                    && a.parse_args::<syn::Ident>().is_ok_and(|i| i == "test"))
        }) {
            self.0.push(item.span().byte_range());
        } else {
            visit::visit_item(self, item);
        }
    }
}

fn scan(
    file: &str,
    raw: &str,
    strict: bool,
    namespaces: &BTreeSet<String>,
) -> Result<Vec<Violation>, String> {
    let tokens = raw
        .parse::<TokenStream>()
        .map_err(|e| format!("{file}: {e}"))?;
    let mut tests = Tests::default();
    let ast = syn::parse2::<syn::File>(tokens.clone()).map_err(|e| format!("{file}: {e}"))?;
    tests.visit_file(&ast);
    let mut scanner = Scanner {
        file,
        strict,
        namespaces,
        tests,
        violations: Vec::new(),
    };
    scanner.group(tokens);
    Ok(scanner.violations)
}

struct Scanner<'a> {
    file: &'a str,
    strict: bool,
    namespaces: &'a BTreeSet<String>,
    tests: Tests,
    violations: Vec<Violation>,
}

fn concrete(s: &str) -> bool {
    s.strip_prefix("slice-")
        .is_some_and(|tail| tail.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

impl Scanner<'_> {
    fn reject(&mut self, span: proc_macro2::Span, rule: &str, message: &str) {
        self.violations.push(Violation {
            file: self.file.into(),
            line: span.start().line,
            rule: rule.into(),
            message: message.into(),
        });
    }

    fn group(&mut self, stream: TokenStream) -> (usize, usize) {
        let tokens: Vec<_> = stream.into_iter().collect();
        let (mut paths, mut ids) = (0, 0);
        for (i, t) in tokens.iter().enumerate() {
            if self
                .tests
                .0
                .iter()
                .any(|r| r.contains(&t.span().byte_range().start))
            {
                continue;
            }
            let punct =
                |n: usize, c| matches!(tokens.get(n),Some(TokenTree::Punct(p)) if p.as_char()==c);
            let ident =
                |n: usize, s: &str| matches!(tokens.get(n),Some(TokenTree::Ident(x)) if x==s);
            match t {
                TokenTree::Group(g) => {
                    if i > 0 && punct(i - 1, '#') {
                        continue;
                    }
                    let (p, n) = self.group(g.stream());
                    let list = g.delimiter() == Delimiter::Bracket
                        || (i >= 2 && punct(i - 1, '!') && ident(i - 2, "vec"));
                    if list && (p >= 2 || n >= 3) {
                        self.reject(g.span(),"slice_list","discover components by manifest instead of enumerating slice IDs or paths");
                    }
                    paths += p;
                    ids += n;
                }
                TokenTree::Literal(lit) => {
                    let Ok(text) = syn::parse_str::<syn::LitStr>(&lit.to_string()) else {
                        continue;
                    };
                    let value = text.value().replace('\\', "/");
                    let path = value
                        .match_indices("crates/")
                        .any(|(i, _)| concrete(&value[i + 7..]));
                    let id = concrete(&value);
                    paths += usize::from(path);
                    ids += usize::from(id);
                    if self.strict
                        && (path
                            || id
                            || value.split('/').any(concrete)
                            || self.namespaces.contains(&value)
                            || value.starts_with("slice_") && value.contains(':'))
                    {
                        self.reject(
                            lit.span(),
                            "slice_reference",
                            "hosts may not name concrete slices",
                        );
                    }
                }
                TokenTree::Ident(x)
                    if self.strict
                        && x.to_string().trim_start_matches("r#").starts_with("slice_")
                        && x != "slice_loader"
                        && (self
                            .namespaces
                            .contains(x.to_string().trim_start_matches("r#"))
                            || (punct(i + 1, ':') && punct(i + 2, ':'))
                            || ident(i + 1, "as")
                            || i > 0 && (ident(i - 1, "use") || ident(i - 1, "crate"))) =>
                {
                    self.reject(
                        x.span(),
                        "slice_import",
                        "hosts may not import concrete slices",
                    );
                }
                _ => {}
            }
        }
        (paths, ids)
    }
}

#[cfg(test)]
#[path = "slice_lists_tests.rs"]
mod tests;
