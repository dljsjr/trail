use trail_op::Record;

// Two throwaway clones: init, project/create task, sync --push, give the task
// different priorities, sync --push from right, sync from left. Capture with
// `git ls-tree -r --name-only refs/trail/<ref>` then `git show <ref>:<path>`.
// IDs are from project show and task history, or the stored author for identities.
const LIVE: &str = include_str!("fixtures/live.jsonl");
const IDS: &[&str] = &[
    "jhnaj4z414jxvs2nby0d17v203nmtkyej8d9mc3yxy9thxf1gb5g",
    "s47qtrtzg5tarvkbp79ryw3hm9zt4yy89dkjyes1tjzbk69we980",
    "6st8hp1f17sh9351pg9p8m89neqec2g5vjbn9pqnm2znz4sgwppg",
    "rc0cjr5hhjg0c35bs5jc69e7ry3pkw8jywsmt43av736h06br30g",
    "2r708xtc3b03zgt2z0gmkh7dnzb8d190jkhqm6eztkyj8856x5hg",
    "952vf6cxnp1q7hj6qgjy7xws7fyqsxwjp0ktfrzsbkqst9w4k7c0",
    "nfzftpcrxmyk6phdy38c5j2g4nzwa6xvtd7fg2v61vwjjna33tvg",
];

#[test]
fn live_records_keep_their_bytes_and_ids() {
    assert_eq!(LIVE.lines().count(), IDS.len());
    for (line, &id) in LIVE.lines().zip(IDS) {
        let decoded = Record::parse(line.as_bytes()).unwrap();
        assert_eq!(decoded.id().to_string(), id);
        let encoded = decoded.operation().clone().encode().unwrap();
        assert_eq!(encoded.as_bytes(), line.as_bytes());
        assert_eq!(encoded.id(), decoded.id());
    }
}
