use trail_id::EntityId;

#[derive(Clone, Copy)]
pub struct KeyRow<'a> {
    pub id: EntityId,
    pub project_key: Option<&'a str>,
    pub legacy_keys: &'a [String],
}

/// Names one row by trying each spelling against the entire board.
pub fn whole_board_key(task: KeyRow<'_>, board: &[KeyRow<'_>]) -> String {
    let id = task.id.to_string();
    let Some(project) = task.project_key else {
        return id;
    };
    for length in 4..id.len() {
        let prefix = &id[..length];
        let key = format!("{project}-{prefix}");
        if !board.iter().any(|other| {
            other.id != task.id
                && ((other.project_key == Some(project)
                    && other.id.to_string().starts_with(prefix))
                    || other.legacy_keys.contains(&key))
        }) {
            return key;
        }
    }
    format!("{project}-{id}")
}
