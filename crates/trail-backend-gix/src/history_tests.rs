use trail_testkit::Fixture;

use super::*;

#[test]
fn a_history_walk_reuses_a_tree_only_within_its_scope() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let backend = Git::open(&trail_repository::open(&path).unwrap(), Durability::Off).unwrap();
    let guard = backend.lock(|_| {}).unwrap();
    let blob = backend.write_blob(&guard, b"entry\n").unwrap();
    let entries = vec![Entry {
        name: b"entry".to_vec(),
        mode: BLOB_MODE,
        id: blob,
    }];
    let tree = backend.write_tree(&guard, entries.clone()).unwrap();
    let hex = tree.to_string();
    let loose = path.join(".git/objects").join(&hex[..2]).join(&hex[2..]);

    backend.with_cached_history(|history| {
        assert_eq!(history.tree(tree).unwrap(), entries);
        fs::remove_file(&loose).unwrap();
        assert_eq!(history.tree(tree).unwrap(), entries);
    });

    assert!(backend.tree(tree).is_err());
    backend.with_cached_history(|history| assert!(history.tree(tree).is_err()));
}

#[test]
fn a_history_walk_does_not_cache_objects_when_replacements_take_effect() {
    let fixture = Fixture::new();
    let path = fixture.git_repo("repo");
    let checked = trail_repository::open(&path).unwrap();
    let original = b"original\n";
    let replacement = b"replacement\n";
    let (original_id, replacement_id) = {
        let backend = Git::open(&checked, Durability::Off).unwrap();
        let guard = backend.lock(|_| {}).unwrap();
        (
            backend.write_blob(&guard, original).unwrap(),
            backend.write_blob(&guard, replacement).unwrap(),
        )
    };
    fixture.git(
        &path,
        &[
            "replace",
            &original_id.to_string(),
            &replacement_id.to_string(),
        ],
    );
    let backend = Git::open(&checked, Durability::Off).unwrap();

    backend.with_cached_history(|history| {
        assert_eq!(history.blob(original_id).unwrap(), replacement);
        assert!(!history.repo.objects.has_object_cache());
    });
}
