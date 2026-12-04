use std::fs;

use trail_file_manifest::{Error, ManifestFile};
use trail_recovery::{Recover, Recovery};

use crate::manifest;

fn file(dir: &tempfile::TempDir) -> ManifestFile {
    ManifestFile::for_working_tree(dir.path(), std::path::Path::new("/work/tree"))
}

#[test]
fn the_manifest_path_is_derived_from_the_working_tree_path() {
    let dir = tempfile::tempdir().unwrap();

    let path = file(&dir).path().to_owned();
    let other = ManifestFile::for_working_tree(dir.path(), std::path::Path::new("/work/other"));

    assert_eq!(path.parent().unwrap(), dir.path().join("trail/files"));
    let name = path.file_name().unwrap().to_str().unwrap();
    assert_eq!(name.len(), 16);
    assert!(
        name.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_ne!(path, other.path());
}

#[test]
fn a_missing_manifest_loads_as_absent() {
    let dir = tempfile::tempdir().unwrap();

    assert_eq!(file(&dir).load().unwrap(), None);
}

#[test]
fn a_saved_record_loads_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);

    file.save(&manifest()).unwrap();

    assert_eq!(file.load().unwrap(), Some(manifest()));
}

#[test]
fn an_unreadable_record_file_and_a_failed_save_name_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    fs::create_dir_all(file.path()).unwrap();

    let error = file.load().unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Couldn't access {}", file.path().display())
    );
    let error = file.save(&manifest()).unwrap_err();
    assert_eq!(
        error.to_string(),
        format!("Couldn't write {}", file.path().display())
    );
}

#[test]
fn a_record_from_a_newer_trail_says_to_update_trail_and_not_to_delete_the_record() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    file.save(&manifest()).unwrap();
    let bytes = fs::read(file.path()).unwrap();
    let header = b"trail-file-manifest 1\n".len();
    fs::write(
        file.path(),
        [b"trail-file-manifest 2\n".as_slice(), &bytes[header..]].concat(),
    )
    .unwrap();

    let error = file.load().unwrap_err();

    assert!(matches!(error, Error::NewerManifest { version: 2, .. }));
    assert_eq!(
        error.to_string(),
        format!(
            "Trail's record of the task files was written by a newer version of Trail: {}",
            file.path().display()
        )
    );
}

#[test]
fn a_removed_manifest_is_gone_and_removing_none_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    let file = file(&dir);
    file.save(&manifest()).unwrap();

    file.remove().unwrap();
    file.remove().unwrap();

    assert_eq!(file.load().unwrap(), None);
}

#[test]
fn only_a_newer_manifest_needs_a_newer_trail() {
    let path = std::path::PathBuf::from("/work/tree/manifest");
    let newer = Error::NewerManifest {
        path: path.clone(),
        version: 2,
    };
    let unreadable = Error::Io {
        path,
        source: std::io::Error::other("bad"),
    };

    assert_eq!(newer.recovery(), Some(Recovery::UpdateTrail));
    assert_eq!(unreadable.recovery(), None);
}
