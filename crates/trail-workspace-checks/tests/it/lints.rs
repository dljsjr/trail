use std::fs;

use cargo_metadata::{Metadata, Package};

use crate::fixture::{Fixture, trail_workspace};

/// A crate that leaves out the workspace's lints escapes the denial of panics
/// (AGENTS.md, TRAIL-syy1), and new manifests are copied from old ones.
fn lint_violations(workspace: &Metadata) -> Vec<String> {
    workspace
        .packages
        .iter()
        .filter(|package| !takes_workspace_lints(package))
        .map(|package| {
            format!(
                "{} doesn't take the workspace's lints: add `[lints] workspace = true`",
                package.name
            )
        })
        .collect()
}

fn takes_workspace_lints(package: &Package) -> bool {
    let manifest: toml::Table = fs::read_to_string(&package.manifest_path)
        .unwrap()
        .parse()
        .unwrap();
    manifest
        .get("lints")
        .and_then(|lints| lints.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

#[test]
fn a_crate_that_does_not_take_the_workspace_lints_is_a_violation() {
    let fixture = Fixture::new();
    fixture.add_crate("silent", Some("core")).create();
    fixture
        .add_crate("own", Some("core"))
        .lints("clippy.unwrap_used = \"allow\"")
        .create();
    fixture
        .add_crate("good", Some("core"))
        .lints("workspace = true")
        .create();

    let violations = lint_violations(&fixture.metadata());

    assert_eq!(violations.len(), 2, "{violations:?}");
    assert!(violations.iter().any(|text| text.starts_with("silent ")));
    assert!(violations.iter().any(|text| text.starts_with("own ")));
}

#[test]
fn every_crate_of_the_trail_workspace_takes_its_lints() {
    let violations = lint_violations(&trail_workspace());

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}
