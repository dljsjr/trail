use std::{io, path::PathBuf, time::SystemTime};

use trail_files::Error;
use trail_recovery::{Recover, Recovery};

#[test]
fn each_error_names_the_file_and_the_fix() {
    let path = PathBuf::from("/work/repo/.trail/tasks/APP/APP-abcd.md");
    let entity = "0".repeat(52).parse().unwrap();
    let clock = SystemTime::UNIX_EPOCH
        .duration_since(SystemTime::now())
        .unwrap_err();
    let cases = [
        (
            Error::Format {
                entity,
                source: trail_file_format::Error::NoOpeningRule,
            },
            format!("Couldn't write the task file for {entity}"),
        ),
        (
            Error::Remove {
                path,
                source: io::Error::other("bad"),
            },
            "Couldn't remove an old task file: /work/repo/.trail/tasks/APP/APP-abcd.md".to_owned(),
        ),
        (
            Error::Clock(clock),
            "Couldn't read the system clock".to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}

#[test]
fn a_manifest_failure_has_the_class_of_the_manifest_error() {
    let newer = Error::from(trail_file_manifest::Error::NewerManifest {
        path: PathBuf::from("/work/repo/.git/trail/files/0"),
        version: 2,
    });

    assert_eq!(newer.recovery(), Some(Recovery::UpdateTrail));
    assert_eq!(Error::Link(PathBuf::from("/x")).recovery(), None);
}
