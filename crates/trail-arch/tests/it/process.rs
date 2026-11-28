use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use cargo_metadata::{Metadata, Package};
use proc_macro2::{TokenStream, TokenTree};
use walkdir::WalkDir;

use crate::fixture::{Fixture, trail_workspace};
use crate::layers::{Declared, declared_layer};

/// Invariant 2 covers shipped code: the sources of the library, binary, and
/// proc-macro targets of every crate that declares a layer other than "none".
/// Tests build real Git and jj repositories, so integration tests and the
/// layer-none crates may start processes. The layer check keeps shipped crates
/// from depending on a layer-none crate.
fn process_violations(workspace: &Metadata) -> Vec<String> {
    let mut violations = Vec::new();
    for package in &workspace.packages {
        if matches!(declared_layer(package), Ok(Declared::Unlayered)) {
            continue;
        }
        let crate_dir = package
            .manifest_path
            .parent()
            .expect("a manifest path has a parent")
            .as_std_path();
        for path in shipped_sources(package) {
            let relative = path
                .strip_prefix(crate_dir)
                .expect("sources are in the crate");
            if may_start_processes(&package.name, relative) {
                continue;
            }
            let text = fs::read_to_string(&path).expect("read crate source");
            let tokens: TokenStream = text
                .parse()
                .unwrap_or_else(|e| panic!("tokenize {}: {e}", path.display()));
            if names_process_command(tokens) {
                violations.push(format!(
                    "{} starts a process in {} (SDD invariant 2, 3.4)",
                    package.name,
                    relative.display()
                ));
            }
        }
    }
    violations
}

fn shipped_sources(package: &Package) -> BTreeSet<PathBuf> {
    let source_dirs: BTreeSet<&Path> = package
        .targets
        .iter()
        .filter(|target| target.is_lib() || target.is_bin() || target.is_proc_macro())
        .map(|target| {
            target
                .src_path
                .parent()
                .expect("a target path has a parent")
                .as_std_path()
        })
        .collect();
    source_dirs
        .into_iter()
        .flat_map(WalkDir::new)
        .map(|entry| entry.expect("walk crate sources").into_path())
        .filter(|path| path.extension() == Some(OsStr::new("rs")))
        .collect()
}

fn may_start_processes(package: &str, relative_to_crate: &Path) -> bool {
    match package {
        "trail-transport" => true,
        "trail-cli" => {
            relative_to_crate == Path::new("src/search.rs")
                || relative_to_crate.starts_with("src/search")
        }
        _ => false,
    }
}

/// Finds `process::Command`, `process::*`, `process::{.., Command, ..}`, and
/// `process as alias` anywhere in the tokens, macro arguments included.
fn names_process_command(tokens: TokenStream) -> bool {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    trees.iter().enumerate().any(|(i, tree)| match tree {
        TokenTree::Group(group) => names_process_command(group.stream()),
        TokenTree::Ident(ident) if ident == "process" => match &trees[i + 1..] {
            [TokenTree::Ident(keyword), ..] => keyword == "as",
            [TokenTree::Punct(first), TokenTree::Punct(second), next, ..]
                if first.as_char() == ':' && second.as_char() == ':' =>
            {
                match next {
                    TokenTree::Ident(name) => name == "Command",
                    TokenTree::Punct(star) => star.as_char() == '*',
                    TokenTree::Group(group) => mentions_command_or_glob(group.stream()),
                    TokenTree::Literal(_) => false,
                }
            }
            _ => false,
        },
        _ => false,
    })
}

fn mentions_command_or_glob(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|tree| match tree {
        TokenTree::Group(group) => mentions_command_or_glob(group.stream()),
        TokenTree::Ident(ident) => ident == "Command",
        TokenTree::Punct(punct) => punct.as_char() == '*',
        TokenTree::Literal(_) => false,
    })
}

const SPAWN: &str = "pub fn run() { std::process::Command::new(\"git\"); }";

#[test]
fn a_crate_that_starts_a_process_is_a_violation() {
    let fixture = Fixture::new();
    fixture.add_crate("stray", Some("storage")).create();
    fixture.write("crates/stray/src/lib.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("stray"), "{violations:?}");
    assert!(violations[0].contains("lib.rs"), "{violations:?}");
}

#[test]
fn command_in_std_process_is_a_violation_however_it_is_spelled() {
    let spellings = [
        "use std::process::Command;",
        "use std::process::{self, Command};",
        "use std::process::Command as Cmd;",
        "use std::process::*;",
        "use std::process; fn f() { process::Command::new(\"git\"); }",
        "fn f() -> std::process::Command { todo!() }",
        "use std::{process::Command};",
        "use std::process as p; fn f() { p::Command::new(\"git\"); }",
        "fn f() { let v = vec![std::process::Command::new(\"git\")]; }",
    ];
    for source in spellings {
        let fixture = Fixture::new();
        fixture.add_crate("stray", Some("storage")).create();
        fixture.write("crates/stray/src/lib.rs", source);

        let violations = process_violations(&fixture.metadata());

        assert_eq!(violations.len(), 1, "{source}: {violations:?}");
    }
}

#[test]
fn other_uses_of_std_process_and_other_commands_are_fine() {
    let fixture = Fixture::new();
    fixture.add_crate("fine", Some("cli")).create();
    fixture.write(
        "crates/fine/src/lib.rs",
        "use std::process::ExitCode;\nstruct Command;\nfn f() { std::process::exit(2); }",
    );

    let violations = process_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn transport_and_the_search_module_of_the_cli_may_start_processes() {
    let fixture = Fixture::new();
    fixture
        .add_crate("trail-transport", Some("storage"))
        .create();
    fixture.write("crates/trail-transport/src/deep/spawn.rs", SPAWN);
    fixture.add_crate("trail-cli", Some("cli")).create();
    fixture.write("crates/trail-cli/src/search.rs", SPAWN);
    fixture.write("crates/trail-cli/src/search/rg.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn layer_none_crates_may_start_processes() {
    let fixture = Fixture::new();
    fixture.add_crate("helper", Some("none")).create();
    fixture.write("crates/helper/src/lib.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn sources_outside_src_are_scanned() {
    let fixture = Fixture::new();
    fixture.add_crate("stray", Some("storage")).create();
    fixture.write(
        "crates/stray/Cargo.toml",
        "[package]\nname = \"stray\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n\
         [package.metadata.trail]\nlayer = \"storage\"\n\n[lib]\npath = \"elsewhere/lib.rs\"\n",
    );
    fixture.write("crates/stray/elsewhere/lib.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
}

#[test]
fn the_rest_of_the_cli_may_not_start_processes() {
    let fixture = Fixture::new();
    fixture.add_crate("trail-cli", Some("cli")).create();
    fixture.write("crates/trail-cli/src/main.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(violations[0].contains("main.rs"), "{violations:?}");
}

#[test]
fn integration_tests_may_start_processes() {
    let fixture = Fixture::new();
    fixture.add_crate("tested", Some("storage")).create();
    fixture.write("crates/tested/tests/it/main.rs", SPAWN);

    let violations = process_violations(&fixture.metadata());

    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn the_trail_workspace_starts_no_stray_process() {
    let violations = process_violations(&trail_workspace());

    assert!(violations.is_empty(), "{}", violations.join("\n"));
}
