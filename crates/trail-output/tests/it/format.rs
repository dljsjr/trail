use trail_commands::SyncReport;
use trail_output::Format;

#[test]
fn parses_text_and_json_ignoring_case() {
    assert_eq!("text".parse(), Ok(Format::Text));
    assert_eq!("JSON".parse(), Ok(Format::Json));
}

#[test]
fn names_the_accepted_formats_for_an_unknown_one() {
    let error = "toon".parse::<Format>().unwrap_err();

    assert_eq!(error.to_string(), "must be 'text' or 'json'");
}

#[test]
fn reports_the_repository_that_init_prepared() {
    let path = std::path::Path::new("/work/repo/.git");

    assert_eq!(
        Format::Text.initialized(path).unwrap(),
        "Initialized Trail in /work/repo/.git"
    );
    assert_eq!(
        Format::Json.initialized(path).unwrap(),
        r#"{"path":"/work/repo/.git"}"#
    );
}

#[test]
fn a_sync_names_the_remotes_it_fetched_and_where_it_pushed() {
    let report =
        |first: &str, also: &[&str], integrated, pushed_to: Option<&str>, pushed| SyncReport {
            first_fetched: first.parse().unwrap(),
            also_fetched: also.iter().map(|name| name.parse().unwrap()).collect(),
            joined: false,
            integrated,
            pushed_to: pushed_to.map(|name| name.parse().unwrap()),
            pushed,
        };

    assert_eq!(
        Format::Text
            .synced(&report("a", &["b"], 0, None, 0))
            .unwrap(),
        "Trail data is up to date with Git remotes `a` and `b`."
    );
    assert_eq!(
        Format::Text
            .synced(&report("a", &["b", "c"], 1, Some("d"), 1))
            .unwrap(),
        "Synced Trail data with Git remotes `a`, `b`, and `c`.\nPushed Trail data to Git remote `d`."
    );
    assert_eq!(
        Format::Text
            .synced(&report("a", &[], 0, Some("a"), 0))
            .unwrap(),
        "Trail data is up to date with Git remote `a`.\nGit remote `a` already has this Trail data."
    );
    assert_eq!(
        Format::Json.synced(&report("a", &[], 0, None, 0)).unwrap(),
        r#"{"fetched":["a"],"integrated":0,"joined":false,"pushed":0}"#
    );
    assert_eq!(
        Format::Json
            .synced(&report("a", &["b", "c"], 1, Some("d"), 1))
            .unwrap(),
        r#"{"fetched":["a","b","c"],"integrated":1,"joined":false,"pushed":1,"pushed_to":"d"}"#
    );
}
