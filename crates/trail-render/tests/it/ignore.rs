use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use trail_testkit::Fixture;

use crate::{Checkout, modified, set_modified, store_view, task};

fn assert_ignore_file_hides_every_rendered_file(checkout: &mut Checkout, version_control: &str) {
    checkout.render(&store_view(vec![task("APP-abcd", "abcd", "First")], vec![]));

    assert_eq!(
        fs::read_to_string(checkout.tasks_dir().join(".gitignore")).unwrap(),
        "*\n"
    );
    let output = match version_control {
        "git" => checkout
            .fixture
            .git(&checkout.root, &["status", "--porcelain"]),
        _ => checkout.fixture.jj(&checkout.root, &["diff", "--summary"]),
    };
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

fn assert_no_exclude_rules(git_dir: &Path) {
    let exclude = fs::read_to_string(git_dir.join("info/exclude")).unwrap_or_default();
    assert!(!exclude.contains("trail"), "{exclude}");
}

#[test]
fn plain_git_ignores_the_rendered_files() {
    let mut checkout = Checkout::plain_git();

    assert_ignore_file_hides_every_rendered_file(&mut checkout, "git");

    assert_no_exclude_rules(&checkout.root.join(".git"));
}

#[test]
fn colocated_jj_ignores_the_rendered_files() {
    let fixture = Fixture::new();
    let root = fixture.jj_repo("repo", true);
    let mut checkout = Checkout::of(fixture, root);

    assert_ignore_file_hides_every_rendered_file(&mut checkout, "jj");

    assert_no_exclude_rules(&checkout.root.join(".git"));
}

#[test]
fn non_colocated_jj_ignores_the_rendered_files() {
    let fixture = Fixture::new();
    let root = fixture.jj_repo("repo", false);
    let mut checkout = Checkout::of(fixture, root);

    assert_ignore_file_hides_every_rendered_file(&mut checkout, "jj");

    assert_no_exclude_rules(&checkout.root.join(".jj/repo/store/git"));
}

#[test]
fn a_render_that_changes_nothing_leaves_the_ignore_file_alone() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.render(&view);
    let ignore = checkout.tasks_dir().join(".gitignore");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    set_modified(&ignore, long_ago);

    checkout.render(&view);

    assert_eq!(modified(&ignore), long_ago);
}

#[test]
fn a_deleted_ignore_file_is_written_again() {
    let mut checkout = Checkout::plain_git();
    let view = store_view(vec![task("APP-abcd", "abcd", "First")], vec![]);
    checkout.render(&view);
    let ignore = checkout.tasks_dir().join(".gitignore");
    fs::remove_file(&ignore).unwrap();

    checkout.render(&view);

    assert_eq!(fs::read_to_string(&ignore).unwrap(), "*\n");
}
