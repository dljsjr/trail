use std::fs::{self, File};
use std::time::{Duration, UNIX_EPOCH};

use trail_file_manifest::{FileEntry, Hash};

use crate::id;

const SECOND: u128 = 1_000_000_000;

fn mtime_ns(path: &std::path::Path) -> u128 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

#[test]
fn a_hash_prints_and_parses_as_64_lowercase_hex_digits() {
    let hash = Hash::of(b"abc");

    let text = hash.to_string();

    assert_eq!(
        text,
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
    );
    assert_eq!(text.parse(), Ok(hash));
}

#[test]
fn the_hash_of_a_file_is_the_hash_of_its_bytes_and_a_missing_file_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    assert_eq!(Hash::of_file(&path).unwrap(), None);

    fs::write(&path, b"hello").unwrap();

    assert_eq!(Hash::of_file(&path).unwrap(), Some(Hash::of(b"hello")));
}

#[test]
fn text_that_is_not_a_hash_does_not_parse() {
    for text in ["", "abc", &"g".repeat(64), &"A".repeat(64), &"a".repeat(65)] {
        assert!(text.parse::<Hash>().is_err(), "{text}");
    }
}

#[test]
fn an_entry_of_a_file_holds_its_size_and_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    fs::write(&path, b"hello").unwrap();

    let entry = FileEntry::of_file(id("a"), Hash::of(b"hello"), &path, u128::MAX).unwrap();

    assert_eq!(entry.size, 5);
    assert_eq!(entry.mtime_ns, mtime_ns(&path));
    assert_eq!(entry.hash, Hash::of(b"hello"));
}

#[test]
fn a_file_changed_within_three_seconds_of_the_record_is_racy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    fs::write(&path, b"hello").unwrap();
    let written = mtime_ns(&path);
    let entry = |now| FileEntry::of_file(id("a"), Hash::of(b"hello"), &path, now).unwrap();

    assert!(entry(written + SECOND).racy);
    assert!(entry(written).racy);
    assert!(entry(written - SECOND).racy);
    assert!(!entry(written + 3 * SECOND).racy);
}

#[test]
fn a_refreshed_entry_is_racy_by_the_time_of_the_new_record() {
    let racy = crate::entry("a", b"x");
    let racy = FileEntry { racy: true, ..racy };

    let later = racy.clone().refreshed(racy.mtime_ns + 3 * SECOND);
    let soon = FileEntry {
        racy: false,
        ..racy
    }
    .refreshed(racy.mtime_ns + SECOND);

    assert!(!later.racy);
    assert!(soon.racy);
}

fn recorded(path: &std::path::Path, content: &[u8]) -> FileEntry {
    fs::write(path, content).unwrap();
    FileEntry::of_file(id("a"), Hash::of(content), path, u128::MAX / 2)
        .map(|entry| FileEntry {
            racy: false,
            ..entry
        })
        .unwrap()
}

#[test]
fn a_missing_file_has_no_hash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    let entry = recorded(&path, b"hello");
    fs::remove_file(&path).unwrap();

    assert_eq!(entry.current_hash(&path).unwrap(), None);
}

#[test]
fn a_file_with_the_same_size_and_time_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    let entry = recorded(&path, b"hello");
    fs::write(&path, b"HELLO").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_nanos(entry.mtime_ns as u64))
        .unwrap();

    assert_eq!(entry.current_hash(&path).unwrap(), Some(entry.hash));
}

#[test]
fn a_racy_entry_is_always_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    let entry = FileEntry {
        racy: true,
        ..recorded(&path, b"hello")
    };
    fs::write(&path, b"HELLO").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_nanos(entry.mtime_ns as u64))
        .unwrap();

    assert_eq!(entry.current_hash(&path).unwrap(), Some(Hash::of(b"HELLO")));
}

#[test]
fn a_file_of_another_size_or_time_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("page.md");
    let entry = recorded(&path, b"hello");

    fs::write(&path, b"hello!").unwrap();
    assert_eq!(
        entry.current_hash(&path).unwrap(),
        Some(Hash::of(b"hello!"))
    );

    fs::write(&path, b"hello").unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1))
        .unwrap();
    assert_eq!(entry.current_hash(&path).unwrap(), Some(entry.hash));
}

#[test]
fn a_bad_hash_says_what_a_hash_is() {
    assert_eq!(
        "xyz".parse::<Hash>().unwrap_err().to_string(),
        "Not a valid hash: expected 64 hexadecimal digits"
    );
}
