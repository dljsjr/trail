use std::fs;

use trail_atomic_write::write;

#[test]
fn a_new_file_gets_the_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");

    write(dir.path(), "file", b"one").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"one");
}

#[test]
fn an_existing_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, b"a much longer old content").unwrap();

    write(dir.path(), "file", b"new").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"new");
}

#[test]
fn a_missing_directory_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("a/b");

    write(&nested, "file", b"x").unwrap();

    assert_eq!(fs::read(nested.join("file")).unwrap(), b"x");
}

#[test]
fn no_other_file_stays_in_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "file", b"one").unwrap();
    write(dir.path(), "file", b"two").unwrap();

    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();

    assert_eq!(names, ["file"]);
}

#[test]
fn a_failed_write_names_the_path_and_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("target");
    fs::create_dir(&path).unwrap();

    let error = write(dir.path(), "target", b"x").unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Couldn't write {}", path.display())
    );
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["target"]);
}

#[test]
fn a_write_does_not_use_a_temporary_name_that_another_writer_could_hold() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::create_dir(dir.path().join(".file.tmp")).unwrap();

    write(dir.path(), "file", b"x").unwrap();

    assert_eq!(fs::read(&path).unwrap(), b"x");
}

#[test]
fn the_current_directory_can_be_the_destination() {
    let dir = tempfile::tempdir().unwrap();
    // No other test sees this: nextest runs each test in its own process.
    std::env::set_current_dir(dir.path()).unwrap();

    write(".".as_ref(), "file", b"x").unwrap();

    assert_eq!(fs::read(dir.path().join("file")).unwrap(), b"x");
}

#[test]
fn writers_of_one_path_at_once_all_succeed_and_one_whole_content_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    let contents: Vec<Vec<u8>> = (b'a'..b'i').map(|byte| vec![byte; 64 * 1024]).collect();

    std::thread::scope(|scope| {
        for content in &contents {
            let directory = dir.path();
            scope.spawn(move || {
                for _ in 0..50 {
                    write(directory, "file", content).unwrap();
                }
            });
        }
    });

    assert!(contents.contains(&fs::read(&path).unwrap()));
}

#[test]
fn a_written_file_gets_the_permissions_of_any_new_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    let usual = dir.path().join("usual");
    fs::write(&usual, b"x").unwrap();

    write(dir.path(), "file", b"x").unwrap();

    assert_eq!(
        fs::metadata(&path).unwrap().permissions(),
        fs::metadata(&usual).unwrap().permissions()
    );
}
