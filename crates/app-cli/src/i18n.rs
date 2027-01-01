//! Validate all contributions together, including independent language packs.
use crate::determinism::{GuardrailReport, Violation, normalize_rel_path};
use lib_i18n_contract::{Bundle, message};
use std::{collections::BTreeMap, fs, path::Path};

pub fn check_i18n(root: &Path) -> Result<GuardrailReport, String> {
    let mut files = vec![];
    crate::file_allowlist::walk_workspace(root, root, &mut files, &mut vec![])?;
    files.sort();
    let mut locales = vec![];
    for path in files {
        if path.extension().is_some_and(|ext| ext == "toml")
            && path.parent().is_some_and(|p| p.ends_with("assets/locales"))
        {
            let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            locales.push((normalize_rel_path(root, &path), text));
        }
    }
    Ok(validate(locales))
}

fn validate(locales: Vec<(String, String)>) -> GuardrailReport {
    let mut report = GuardrailReport {
        name: "check-i18n".into(),
        passed: true,
        files_scanned: locales.len(),
        violations: vec![],
    };
    let mut fail = |file: &str, message: String| {
        report.violations.push(Violation {
            file: file.into(),
            line: 1,
            rule: "i18n".into(),
            message,
        });
    };
    let mut definitions = BTreeMap::new();
    for (file, text) in locales {
        let lang = Path::new(&file)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let bundle = match Bundle::parse(&text) {
            Ok(bundle) => bundle,
            Err(error) => {
                fail(&file, error);
                continue;
            }
        };
        for (id, template) in bundle.messages {
            let parts = message::parse(&template).expect("validated bundle");
            let vars = message::variables(&parts)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if let Some((previous, _)) =
                definitions.insert((lang.clone(), id.clone()), (file.clone(), vars))
            {
                fail(&file, format!("duplicate {lang} key {id} in {previous}"));
            }
        }
    }
    for ((lang, id), (file, vars)) in &definitions {
        if lang == "en" {
            continue;
        }
        match definitions.get(&("en".to_string(), id.clone())) {
            None => fail(file, format!("{id} has no English definition")),
            Some((_, base)) if base != vars => fail(
                file,
                format!("{id} placeholder mismatch: expected {base:?}, found {vars:?}"),
            ),
            _ => {}
        }
    }
    report.passed = report.violations.is_empty();
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair(de: &str) -> GuardrailReport {
        validate(vec![
            (
                "a/en.toml".into(),
                "[messages]\norder='{pawn} opens {door}'".into(),
            ),
            ("b/de.toml".into(), format!("[messages]\n{de}")),
        ])
    }
    #[test]
    fn reordering() {
        assert!(pair("order='{door} öffnet {pawn}'").passed);
    }
    #[test]
    fn duplicate() {
        assert!(!pair("order='a'\norder='b'").passed);
    }
    #[test]
    fn mismatch() {
        assert!(
            pair("order='{pwan} {door}'").violations[0]
                .message
                .contains("placeholder mismatch")
        );
    }
    #[test]
    fn plural_branches() {
        assert!(!pair("order='{pawn, plural, one {{door}} other {{typo}}}'").passed);
    }
}
