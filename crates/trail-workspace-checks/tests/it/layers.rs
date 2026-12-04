use std::collections::HashMap;

use cargo_metadata::{DependencyKind, Metadata, Package};

use crate::fixture::{Fixture, trail_workspace};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    Storage,
    Core,
    Domain,
    CommandLine,
}

/// `Unlayered` is `layer = "none"`: tests-only and tooling crates. They may
/// depend on any layer, and only as a dev-dependency may a layered crate
/// depend on them.
#[derive(Clone, Copy)]
pub enum Declared {
    Layered(Layer),
    Unlayered,
}

const DECLARABLE: [(&str, Declared); 5] = [
    ("storage", Declared::Layered(Layer::Storage)),
    ("core", Declared::Layered(Layer::Core)),
    ("domain", Declared::Layered(Layer::Domain)),
    ("cli", Declared::Layered(Layer::CommandLine)),
    ("none", Declared::Unlayered),
];

pub fn declared_layer(package: &Package) -> Result<Declared, String> {
    let Some(name) = package.metadata["trail"]["layer"].as_str() else {
        return Err(format!(
            "{} declares no layer: add [package.metadata.trail] layer (SDD 3.2, 3.4)",
            package.name
        ));
    };
    DECLARABLE
        .iter()
        .find_map(|(declarable, declared)| (*declarable == name).then_some(*declared))
        .ok_or_else(|| {
            let accepted: Vec<&str> = DECLARABLE.iter().map(|(name, _)| *name).collect();
            format!(
                "{} declares the unknown layer {name:?}; accepted: {} (SDD 3.2)",
                package.name,
                accepted.join(", ")
            )
        })
}

fn layer_violations(workspace: &Metadata) -> Vec<String> {
    let mut violations = Vec::new();
    let mut layers = HashMap::new();
    for package in &workspace.packages {
        match declared_layer(package) {
            Ok(declared) => {
                layers.insert(package.name.as_str(), declared);
            }
            Err(violation) => violations.push(violation),
        }
    }
    for package in &workspace.packages {
        let Some(&Declared::Layered(layer)) = layers.get(package.name.as_str()) else {
            continue;
        };
        for dependency in &package.dependencies {
            let problem = match layers.get(dependency.name.as_str()) {
                Some(Declared::Layered(dependency_layer)) if *dependency_layer > layer => {
                    "a crate of a higher layer (SDD 3.4, D1)"
                }
                Some(Declared::Unlayered) if dependency.kind != DependencyKind::Development => {
                    "a layer-none crate, which only dev-dependencies may name (SDD 3.4)"
                }
                _ => continue,
            };
            violations.push(format!(
                "{} depends on {}, {problem}",
                package.name, dependency.name
            ));
        }
    }
    violations
}

/// The process check and the layer check skip layer-none crates, so the crate
/// that builds the shipped binary must declare a real layer.
fn binary_violations(workspace: &Metadata) -> Vec<String> {
    workspace
        .packages
        .iter()
        .filter(|package| builds_shipped_binary(package))
        .filter(|package| matches!(declared_layer(package), Ok(Declared::Unlayered)))
        .map(|package| {
            format!(
                "{} builds the {SHIPPED_BINARY} binary but declares layer none (SDD 3.2, 3.4)",
                package.name
            )
        })
        .collect()
}

const SHIPPED_BINARY: &str = "trail";

fn builds_shipped_binary(package: &Package) -> bool {
    package
        .targets
        .iter()
        .any(|target| target.is_bin() && target.name == SHIPPED_BINARY)
}

#[test]
fn a_crate_that_depends_on_a_higher_layer_is_a_violation() {
    let fixture = Fixture::new();
    fixture
        .add_crate("low", Some("storage"))
        .depends_on("high")
        .create();
    fixture.add_crate("high", Some("domain")).create();

    let violations = layer_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("low"), "{violations:?}");
    assert!(violations[0].contains("high"), "{violations:?}");
}

#[test]
fn a_crate_with_no_layer_is_a_violation() {
    let fixture = Fixture::new();
    fixture.add_crate("lost", None).create();

    let violations = layer_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("lost"), "{violations:?}");
    assert!(violations[0].contains("no layer"), "{violations:?}");
}

#[test]
fn a_crate_with_an_unknown_layer_is_a_violation() {
    let fixture = Fixture::new();
    fixture.add_crate("odd", Some("basement")).create();

    let violations = layer_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("odd"), "{violations:?}");
    assert!(violations[0].contains("basement"), "{violations:?}");
    assert!(
        violations[0].contains("storage, core, domain, cli, none"),
        "{violations:?}"
    );
}

#[test]
fn a_dev_dependency_on_a_higher_layer_is_a_violation() {
    let fixture = Fixture::new();
    fixture
        .add_crate("low", Some("storage"))
        .dev_depends_on("high")
        .create();
    fixture.add_crate("high", Some("domain")).create();

    let violations = layer_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
}

#[test]
fn dependencies_on_the_same_or_a_lower_layer_are_fine() {
    let fixture = Fixture::new();
    fixture.add_crate("a-storage", Some("storage")).create();
    fixture
        .add_crate("b-storage", Some("storage"))
        .depends_on("a-storage")
        .create();
    fixture
        .add_crate("c-core", Some("core"))
        .depends_on("b-storage")
        .create();
    fixture
        .add_crate("d-domain", Some("domain"))
        .depends_on("c-core")
        .depends_on("a-storage")
        .create();
    fixture
        .add_crate("e-cli", Some("cli"))
        .depends_on("d-domain")
        .depends_on("c-core")
        .create();

    let violations = layer_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn a_layered_crate_may_not_depend_on_a_layer_none_crate() {
    let fixture = Fixture::new();
    fixture.add_crate("testkit", Some("none")).create();
    fixture
        .add_crate("prod", Some("storage"))
        .depends_on("testkit")
        .create();

    let violations = layer_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("prod"), "{violations:?}");
    assert!(violations[0].contains("testkit"), "{violations:?}");
}

#[test]
fn layer_none_crates_may_be_dev_dependencies_and_may_depend_on_any_layer() {
    let fixture = Fixture::new();
    fixture.add_crate("cli", Some("cli")).create();
    fixture
        .add_crate("testkit", Some("none"))
        .depends_on("cli")
        .create();
    fixture
        .add_crate("prod", Some("storage"))
        .dev_depends_on("testkit")
        .create();

    let violations = layer_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn conflict_detection_does_not_need_the_operation_index() {
    let workspace = trail_workspace();
    let detector = workspace
        .packages
        .iter()
        .find(|package| package.name.as_str() == "trail-conflict-detect")
        .unwrap();
    assert!(
        !detector
            .dependencies
            .iter()
            .any(|dependency| dependency.name == "trail-opindex"),
        "conflict detection uses a causal order, not a repository index"
    );
}

#[test]
fn the_trail_workspace_respects_its_layers() {
    let violations = layer_violations(&trail_workspace());

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn the_crate_that_builds_the_trail_binary_may_not_be_layer_none() {
    let fixture = Fixture::new();
    fixture
        .add_crate("shell", Some("none"))
        .builds_binary("trail")
        .create();

    let violations = binary_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("shell"), "{violations:?}");
}

#[test]
fn a_layered_binary_crate_and_a_layer_none_crate_with_another_binary_are_fine() {
    let fixture = Fixture::new();
    fixture
        .add_crate("shell", Some("cli"))
        .builds_binary("trail")
        .create();
    fixture
        .add_crate("tool", Some("none"))
        .builds_binary("generate")
        .create();

    let violations = binary_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn the_trail_workspace_builds_the_trail_binary_from_a_layered_crate() {
    let workspace = trail_workspace();

    let builders = workspace
        .packages
        .iter()
        .filter(|package| builds_shipped_binary(package))
        .count();

    assert_eq!(builders, 1);
    let violations = binary_violations(&workspace);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}
