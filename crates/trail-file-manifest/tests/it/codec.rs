use std::fs;

use trail_file_manifest::{Manifest, ManifestFile, TaskPath};

use crate::manifest;

fn file(dir: &tempfile::TempDir) -> ManifestFile {
    ManifestFile::for_working_tree(dir.path(), std::path::Path::new("/work/tree"))
}

fn saved(manifest: &Manifest) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().unwrap();
    file(&dir).save(manifest).unwrap();
    let text = fs::read_to_string(file(&dir).path()).unwrap();
    (dir, text)
}

/// What loads after `from` in the saved manifest is replaced by `to`.
fn loaded_after(from: &str, to: &str) -> Option<Manifest> {
    let (dir, text) = saved(&manifest());
    assert!(text.contains(from), "{from} isn't in {text}");
    fs::write(file(&dir).path(), text.replacen(from, to, 1)).unwrap();
    file(&dir).load().unwrap()
}

#[test]
fn a_manifest_reads_back_as_saved() {
    let mut precise = manifest();
    precise
        .files
        .values_mut()
        .for_each(|entry| entry.mtime_ns = (1 << 100) + 7);
    let complete = Manifest {
        intended: Default::default(),
        ..manifest()
    };
    for expected in [manifest(), precise, complete] {
        let (dir, _) = saved(&expected);

        assert_eq!(file(&dir).load().unwrap(), Some(expected));
    }
}

#[test]
fn saving_is_deterministic_and_starts_with_the_header() {
    let (_, first) = saved(&manifest());
    let (_, second) = saved(&manifest());

    assert_eq!(first, second);
    assert!(first.starts_with("trail-file-manifest 1\n{"), "{first}");
    assert!(first.ends_with("}\n"), "{first}");
}

#[test]
fn an_absent_value_is_left_out() {
    let nothing = Manifest {
        tip: [0xaa; 20].into(),
        intended: Default::default(),
        files: Default::default(),
    };

    let (_, text) = saved(&nothing);

    assert_eq!(
        text,
        "trail-file-manifest 1\n{\"tip\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"files\":[]}\n"
    );
}

#[test]
fn bytes_that_are_not_a_manifest_give_no_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    fs::create_dir_all(file.path().parent().unwrap()).unwrap();
    for bytes in [
        &b""[..],
        b"garbage",
        b"trail-file-manifest\n{}\n",
        b"trail-file-manifest x\n{}\n",
        b"trail-file-manifest 0\n{\"tip\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"files\":[]}\n",
        b"trail-file-manifest 1\n{\"tip\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}\n",
        b"trail-file-manifest 1\n{\"tip\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"files\":[]",
    ] {
        fs::write(file.path(), bytes).unwrap();

        assert_eq!(file.load().unwrap(), None, "{bytes:?}");
    }
}

#[test]
fn an_unknown_member_or_a_duplicate_one_gives_no_manifest() {
    for (from, to) in [
        ("{\"tip\"", "{\"extra\":0,\"tip\""),
        ("\"racy\":true", "\"racy\":true,\"extra\":0"),
        ("\"racy\":true", "\"racy\":true,\"racy\":true"),
        ("APP/PROJECT.md", "APP/APP-abcd.md"),
    ] {
        assert_eq!(loaded_after(from, to), None, "{to}");
    }
}

#[test]
fn a_value_of_the_wrong_form_gives_no_manifest() {
    let tasks = format!("\"tip\":\"{}\"", "a".repeat(40));
    let hash = manifest().files["APP/APP-abcd.md"].hash.to_string();
    let entity = crate::id("b").to_string();
    for (from, to) in [
        (tasks.as_str(), "\"tip\":\"not a Git object ID\""),
        (tasks.as_str(), "\"tip\":null,\"tip\":null"),
        (hash.as_str(), "xyz"),
        (entity.as_str(), "xyz"),
        ("\"size\":3", "\"size\":-3"),
        ("\"racy\":true", "\"racy\":1"),
    ] {
        assert_eq!(loaded_after(from, to), None, "{to}");
    }
}

#[test]
fn a_path_that_could_leave_the_task_directory_gives_no_manifest() {
    for path in [
        "../../victim.md",
        "/tmp/victim.md",
        "APP/../victim.md",
        "APP/sub/victim.md",
        "APP/.rejected.md",
        "victim.md",
        "APP/victim.txt",
        "APP/.md",
        "",
    ] {
        assert_eq!(loaded_after("APP/PROJECT.md", path), None, "{path:?}");
        assert!(path.parse::<TaskPath>().is_err(), "{path:?}");
    }
}

#[test]
fn the_paths_that_trail_writes_are_task_paths() {
    for path in [
        "APP/APP-abcd.md",
        "APP/PROJECT.md",
        "APP/PROJECT-0a1b.md",
        "0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg/0123456789abcdefghjkmnpqrstvwxyz0123456789abcdefghjg.md",
    ] {
        assert_eq!(path.parse::<TaskPath>().unwrap().as_str(), path);
    }
}

#[test]
fn an_intended_path_that_occurs_twice_gives_no_manifest() {
    let mut intended = manifest();
    intended.intended = [
        ("APP/A.md".parse().unwrap(), crate::intended("a", "one")),
        ("APP/B.md".parse().unwrap(), crate::intended("b", "two")),
    ]
    .into();
    let (dir, text) = saved(&intended);
    fs::write(file(&dir).path(), text.replacen("APP/B.md", "APP/A.md", 1)).unwrap();

    assert_eq!(file(&dir).load().unwrap(), None);
}
