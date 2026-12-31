use super::*;

fn scan(file: &str, raw: &str, strict: bool) -> Result<Vec<Violation>, String> {
    super::scan(
        file,
        raw,
        strict,
        &BTreeSet::from(["slice_needs".to_owned()]),
    )
}

fn violations(expr: &str, strict: bool) -> Vec<Violation> {
    scan(
        "fixture.rs",
        &format!("fn example(){{ let _ = {expr}; }}"),
        strict,
    )
    .unwrap()
}

#[test]
fn list_thresholds_across_macros_and_groups() {
    for bad in [
        r#"["slice-a","slice-b","slice-c"]"#,
        r#"&["crates/slice-a/a", "../crates/slice-b/b"]"#,
        r#"vec![String::from("slice-a"), ("slice-b",1), "slice-c"]"#,
        r#"vec!{"slice-a","slice-b","slice-c"}"#,
        r#"outer!([["slice-a"], ["slice-b","slice-c"]])"#,
        r##"vec!(r"crates/slice-a", r#"crates/slice-b"#)"##,
        r#"["slice-\x61", /* separator */ "slice-b", "slice-c"]"#,
    ] {
        let report = violations(bad, false);
        assert_eq!(report.len(), 1, "{bad}: {report:?}");
        assert_eq!(report[0].rule, "slice_list");
    }
}

#[test]
fn discovery_and_single_component_examples_are_valid() {
    for valid in [
        r#"["slice-a","slice-b"]"#,
        r#"["crates/slice-a", "other"]"#,
        r#"(["slice-a","slice-b"], ["slice-c"])"#,
        r#"["slice-a"; 3]"#,
        r#"["slice-", "slice-*", "crates/slice-*/manifest.toml"]"#,
        r#"["slice-a" /* "slice-b", "slice-c" */]"#,
    ] {
        assert!(violations(valid, false).is_empty(), "{valid}");
    }
    assert!(
        scan(
            "host.rs",
            r#"
 use chromaturm_slice_sdk::Slice;
 fn load(){ slice_loader::discover_slices(root); name.starts_with("slice-"); }
 #[cfg(test)] mod example { fn fixture(){ let ids=["slice-a","slice-b","slice-c"]; } }
 #[test] fn fixture(){ use slice_a::Thing; }
 "#,
            true
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn strict_hosts_reject_even_one_reference() {
    for raw in [
        r#"fn load(){TypedKey::new("slice_needs", 1);}"#,
        r#"fn load(){let _ = slice_needs;}"#,
        r#"const FILE:&str="../slice-needs/manifest.toml";"#,
        r#"const FILE:&str=r"..\slice-needs\manifest.toml";"#,
        "use slice_a::Thing;",
        "use slice_a as guest;",
        "use {slice_a as guest};",
        "extern crate slice_a;",
        r#"fn load(){::slice_b::factory();}"#,
        r#"fn load(){println!("slice-needs");}"#,
        r#"const P:&str=r"../crates/slice-c/manifest.toml";"#,
        r#"const E:&str="slice_c:thing";"#,
    ] {
        assert_eq!(scan("host.rs", raw, true).unwrap().len(), 1, "{raw}");
        assert!(scan("guest.rs", raw, false).unwrap().is_empty());
    }
}

#[test]
fn cargo_aliases_targets_and_dev_dependencies() {
    let root = toml::from_str(
        r#"[workspace.dependencies]
 rain={package="slice-weather",version="1"}"#,
    )
    .unwrap();
    let member = toml::from_str(
        r#"[dependencies]
 rain.workspace=true
 hidden={package="slice-building",version="1"}
 chromaturm-slice-sdk.workspace=true
 [target.'cfg(unix)'.dependencies]
 renamed={path="../slice-other"}
 [dev-dependencies]
 slice-fixture="1"
 "#,
    )
    .unwrap();
    let mut names = forbidden_dependencies(&member, &root);
    names.sort();
    assert_eq!(names, ["renamed", "slice-building", "slice-weather"]);
}
