use std::{io, path::PathBuf, time::SystemTime};

use trail_render::Error;

#[test]
fn each_error_names_the_file_and_the_fix() {
    let path = PathBuf::from("/work/repo/.trail/tasks/APP/APP-abcd.md");
    let entity = "0".repeat(52).parse().unwrap();
    let clock = SystemTime::UNIX_EPOCH
        .duration_since(SystemTime::now())
        .unwrap_err();
    let cases = [
        (
            Error::HandEdited { path: path.clone() },
            "/work/repo/.trail/tasks/APP/APP-abcd.md was changed by hand. Undo the change, or delete the file.".to_owned(),
        ),
        (
            Error::Page {
                entity,
                source: trail_page::Error::NoOpeningRule,
            },
            format!("Cannot write the task file for {entity}."),
        ),
        (
            Error::Remove {
                path,
                source: io::Error::other("bad"),
            },
            "Cannot remove the file: /work/repo/.trail/tasks/APP/APP-abcd.md".to_owned(),
        ),
        (
            Error::Clock(clock),
            "Cannot read the system clock.".to_owned(),
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.to_string(), message);
    }
}
