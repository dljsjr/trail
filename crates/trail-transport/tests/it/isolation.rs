use std::{fs, path::Path};

use trail_fsync::Durability;
use trail_testkit::Fixture;
use trail_transport::{PushStatus, fetch};

use crate::{checked, git_stdout, push_to, remote};

/// `git` would read the relative `GIT_DIR` that it inherits from another
/// directory than Trail did.
#[test]
fn fetch_uses_the_checked_repo_when_a_relative_git_dir_named_it() {
    const CHILD: &str = "TRAIL_TRANSPORT_TEST_RELATIVE_GIT_DIR";
    if std::env::var_os(CHILD).is_some() {
        let repo = checked(Path::new("."));
        let origin = remote(&repo, &"origin".parse().unwrap()).unwrap();
        fetch(&origin, Durability::Off).unwrap();
        return;
    }
    let f = Fixture::new();
    let local = f.git_repo("local");
    f.bare_repo("upstream");
    f.git(&local, &["remote", "add", "origin", "../upstream"]);
    f.git(&local, &["push", "origin", "HEAD:refs/trail/data"]);
    let below = local.join("a");
    fs::create_dir(&below).unwrap();

    let output = f
        .command(std::env::current_exe().unwrap(), &below)
        .args([
            "--exact",
            "isolation::fetch_uses_the_checked_repo_when_a_relative_git_dir_named_it",
        ])
        .env(CHILD, "1")
        .env("GIT_DIR", "../.git")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let tracking = [
        "for-each-ref",
        "--format=%(refname)",
        "refs/trail-remotes/origin/",
    ];
    assert_eq!(
        git_stdout(&f, &local, &tracking),
        "refs/trail-remotes/origin/data"
    );
}

#[test]
fn transport_leaves_plain_git_state_unchanged() {
    round_trip(None);
}

#[test]
fn transport_leaves_colocated_jj_state_unchanged() {
    round_trip(Some("--colocate"));
}

#[test]
fn transport_leaves_non_colocated_jj_state_unchanged() {
    round_trip(Some("--no-colocate"));
}

fn round_trip(jj_mode: Option<&str>) {
    let f = Fixture::new();
    let seed = f.git_repo("seed");
    let upstream = f.bare_repo("upstream");
    let url = upstream.to_str().unwrap();
    f.git(&seed, &["push", url, "HEAD:refs/heads/main"]);
    f.git(&upstream, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    f.git(&seed, &["commit", "--allow-empty", "-m", "Trail config"]);
    let config = git_stdout(&f, &seed, &["rev-parse", "HEAD"]);
    f.git(&seed, &["push", url, "HEAD:refs/trail/data"]);
    f.git(
        &seed,
        &["commit", "--allow-empty", "-m", "Advance Trail data"],
    );
    let code = git_stdout(&f, &seed, &["rev-parse", "HEAD"]);
    if let Some(mode) = jj_mode {
        f.jj(f.root(), &["git", "clone", mode, url, "local"]);
    } else {
        f.git(f.root(), &["clone", url, "local"]);
    }
    let local = f.root().join("local");
    let repo = checked(&local);
    let origin = remote(&repo, &"origin".parse().unwrap()).unwrap();
    let git_dir = origin.git_dir().to_str().unwrap();
    f.git(
        &local,
        &[
            "--git-dir",
            git_dir,
            "fetch",
            seed.to_str().unwrap(),
            &code,
            "--no-write-fetch-head",
        ],
    );
    fs::write(
        origin.git_dir().join("FETCH_HEAD"),
        b"Existing FETCH_HEAD\n",
    )
    .unwrap();
    let before = snapshot(&f, &local, git_dir, jj_mode.is_some());

    fetch(&origin, Durability::On).unwrap();

    assert_eq!(snapshot(&f, &local, git_dir, jj_mode.is_some()), before);
    assert_eq!(
        git_stdout(
            &f,
            &local,
            &[
                "--git-dir",
                git_dir,
                "rev-parse",
                "refs/trail-remotes/origin/data"
            ]
        ),
        config
    );
    f.git(
        &local,
        &["--git-dir", git_dir, "update-ref", "refs/trail/data", &code],
    );

    let report = push_to(&repo, "origin").unwrap();

    assert_eq!(report.status, PushStatus::Updated);
    assert_eq!(
        git_stdout(&f, &upstream, &["rev-parse", "refs/trail/data"]),
        code
    );
    assert_eq!(snapshot(&f, &local, git_dir, jj_mode.is_some()), before);
}

#[derive(Debug, PartialEq, Eq)]
struct Snapshot {
    code_refs: Vec<String>,
    fetch_head: Vec<u8>,
    work_copy: Vec<u8>,
    jj_commits: Vec<u8>,
    jj_operations: Vec<u8>,
}

fn snapshot(f: &Fixture, local: &Path, git_dir: &str, jj: bool) -> Snapshot {
    let code_refs = git_stdout(
        f,
        local,
        &[
            "--git-dir",
            git_dir,
            "for-each-ref",
            "--format=%(refname) %(objectname)",
        ],
    )
    .lines()
    .filter(|line| !line.starts_with("refs/trail/") && !line.starts_with("refs/trail-remotes/"))
    .map(str::to_owned)
    .collect();
    let fetch_head = fs::read(Path::new(git_dir).join("FETCH_HEAD")).unwrap();
    if jj {
        Snapshot {
            code_refs,
            fetch_head,
            work_copy: f.jj(local, &["st", "--no-pager"]).stdout,
            jj_commits: f
                .jj(
                    local,
                    &[
                        "log",
                        "--no-pager",
                        "--no-graph",
                        "-r",
                        "all()",
                        "-T",
                        "commit_id ++ '\\n'",
                    ],
                )
                .stdout,
            jj_operations: f
                .jj(
                    local,
                    &["op", "log", "--no-pager", "--no-graph", "-T", "id ++ '\\n'"],
                )
                .stdout,
        }
    } else {
        Snapshot {
            code_refs,
            fetch_head,
            work_copy: f.git(local, &["status", "--porcelain"]).stdout,
            jj_commits: Vec::new(),
            jj_operations: Vec::new(),
        }
    }
}
