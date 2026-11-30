use std::{cell::Cell, error::Error as _, fs, io, path::Path};

use trail_fsync::{Durability, Error, Event, Method, Syncer};

#[test]
fn durability_parses_all_documented_values() {
    assert_eq!("full".parse::<Durability>().unwrap(), Durability::Full);
    assert_eq!(
        "ordered".parse::<Durability>().unwrap(),
        Durability::Ordered
    );
    assert_eq!("off".parse::<Durability>().unwrap(), Durability::Off);
    assert!("on".parse::<Durability>().is_err());
}

#[test]
fn durability_defaults_to_full() {
    assert_eq!(Durability::default(), Durability::Full);
}

#[test]
fn full_flushes_the_ref_lock_on_the_native_platform() {
    let file = tempfile::NamedTempFile::new().unwrap();
    #[cfg(target_os = "linux")]
    let method = Method::Fsync;
    #[cfg(target_os = "macos")]
    let method = Method::FullFsync;

    assert_sync(Durability::Full, file.path(), method, |syncer, path| {
        syncer.flush(path)
    });
}

#[test]
fn ordered_flushes_the_ref_directory_on_the_native_platform() {
    let directory = tempfile::tempdir().unwrap();
    #[cfg(target_os = "linux")]
    let method = Method::Fsync;
    #[cfg(target_os = "macos")]
    let method = Method::BarrierFsync;

    assert_sync(
        Durability::Ordered,
        directory.path(),
        method,
        |syncer, path| syncer.flush(path),
    );
}

#[test]
fn object_files_are_written_out_without_a_drive_cache_flush() {
    let file = tempfile::NamedTempFile::new().unwrap();
    #[cfg(target_os = "linux")]
    let method = Method::SyncFileRange;
    #[cfg(target_os = "macos")]
    let method = Method::Fsync;

    assert_sync(Durability::Full, file.path(), method, |syncer, path| {
        syncer.write_out_file(path)
    });
}

#[test]
fn object_directories_are_synced() {
    let directory = tempfile::tempdir().unwrap();

    assert_sync(
        Durability::Full,
        directory.path(),
        Method::Fsync,
        |syncer, path| syncer.write_out_directory(path),
    );
}

#[test]
fn off_skips_syncs_without_even_opening_the_path() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("not-written");
    let syncer = Syncer::new(Durability::Off).with_observer(&|event| {
        panic!("unexpected event with durability off: {event:?}");
    });

    syncer.write_out_file(&missing).unwrap();
    syncer.write_out_directory(&missing).unwrap();
    syncer.flush(&missing).unwrap();
}

#[test]
fn a_failed_sync_reports_path_context_and_retains_its_cause() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("not-written");
    let syncer = Syncer::new(Durability::Full).with_observer(&|event| {
        panic!("reported a sync that failed: {event:?}");
    });

    let error = syncer.flush(&missing).unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("Couldn't flush {} to disk", missing.display())
    );
    let cause = error.source().unwrap().downcast_ref::<io::Error>().unwrap();
    assert_eq!(cause.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_successful_rename_is_observed_even_with_durability_off() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("ref.lock");
    let destination = directory.path().join("ref");
    fs::write(&source, "new value").unwrap();
    let observed = Cell::new(false);
    let observe = |event: Event<'_>| {
        assert_eq!(
            event,
            Event::Renamed {
                destination: &destination
            }
        );
        assert_eq!(fs::read_to_string(&destination).unwrap(), "new value");
        observed.set(true);
    };

    Syncer::new(Durability::Off)
        .with_observer(&observe)
        .rename(&destination, || fs::rename(&source, &destination))
        .unwrap();

    assert!(observed.get());
}

fn assert_sync(
    durability: Durability,
    path: &Path,
    method: Method,
    run: impl FnOnce(&Syncer<'_>, &Path) -> Result<(), Error>,
) {
    let observed = Cell::new(false);
    let observe = |event: Event<'_>| {
        assert_eq!(event, Event::Sync { path, method });
        assert!(!observed.replace(true), "the sync was reported twice");
    };
    let syncer = Syncer::new(durability).with_observer(&observe);

    run(&syncer, path).unwrap();

    assert!(observed.get(), "no sync was reported");
}

#[test]
fn an_unknown_durability_names_the_setting_and_the_values_that_work() {
    let error = "sometimes".parse::<Durability>().unwrap_err();

    assert_eq!(
        error.to_string(),
        "Git setting `trail.durability` must be `full`, `ordered`, or `off`, not `sometimes`"
    );
}

#[test]
fn a_durability_value_with_a_control_character_is_shown_escaped() {
    assert_eq!(
        Error::InvalidDurability("a\nb".to_owned()).to_string(),
        "Git setting `trail.durability` must be `full`, `ordered`, or `off`, not `a\\nb`"
    );
}
