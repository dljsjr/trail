use jiff::Timestamp;
use serde::Deserialize;
use trail_keys::ProjectKey;
use trail_one_line::Title;
use trail_op::ImportPath;
use trail_schema::{Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus};
use trail_task::Body;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LegacyKey(String);

impl LegacyKey {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn parse(text: &str) -> Result<Self, DataError> {
        let Some((project, number)) = text.split_once('-') else {
            return Err(DataError::Key(text.to_owned()));
        };
        if !project_spelling(project) || !task_number(number) {
            return Err(DataError::Key(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }
}

fn project_spelling(text: &str) -> bool {
    text.len() >= 2 && text.bytes().all(|byte| byte.is_ascii_uppercase())
}

fn task_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// A project folder uses only letters, unlike a native Trail project key.
pub(crate) struct LegacyProjectKey(ProjectKey);

impl LegacyProjectKey {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let key: ProjectKey = text.parse().ok()?;
        (!key.as_str().bytes().any(|byte| byte.is_ascii_digit())).then_some(Self(key))
    }

    pub(crate) fn project_key(&self) -> &ProjectKey {
        &self.0
    }

    pub(crate) fn into_key(self) -> ProjectKey {
        self.0
    }

    pub(crate) fn task_key(&self, number: &str) -> Result<LegacyKey, DataError> {
        let key = format!("{}-{number}", self.0);
        if !task_number(number) {
            return Err(DataError::Key(key));
        }
        Ok(LegacyKey(key))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Task {
    pub path: ImportPath,
    pub key: LegacyKey,
    order: usize,
    pub archived: bool,
    pub title: Title,
    pub status: TaskStatus,
    pub kind: TaskKind,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: Option<Participant>,
    pub reporter: Participant,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub body: Body,
    pub depends_on: Vec<LegacyKey>,
    pub blocked_by: Vec<LegacyKey>,
    pub related: Vec<LegacyKey>,
}

impl Task {
    /// The position at which the source tree walk read this task file.
    pub fn source_order(&self) -> usize {
        self.order
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Participant(String);

impl Participant {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

struct PrintablePerson<'a> {
    trimmed: &'a str,
    field: &'static str,
}

impl<'a> PrintablePerson<'a> {
    fn parse(field: &'static str, text: &'a str) -> Result<Self, DataError> {
        if !text
            .bytes()
            .all(|byte| byte == b' ' || byte.is_ascii_graphic())
        {
            return Err(DataError::ParticipantSpelling(field));
        }
        Ok(Self {
            trimmed: text.trim(),
            field,
        })
    }

    fn name(self) -> Result<Participant, DataError> {
        if self.trimmed.is_empty() {
            return Err(DataError::Field(self.field));
        }
        Ok(Participant(self.trimmed.to_owned()))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("The file isn't UTF-8 text")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("The file needs a frontmatter block between `---` lines")]
    Frontmatter,
    #[error("The task frontmatter isn't valid YAML")]
    TaskYaml(#[source] Box<serde_saphyr::granit_parser::ScanError>),
    #[error("The task frontmatter must map plain field names to text or lists of text")]
    YamlShape,
    #[error("The task frontmatter has a duplicate field: `{}`", .0.escape_debug())]
    DuplicateField(String),
    #[error("The task frontmatter doesn't match the legacy fields")]
    TaskFields(#[source] serde_json::Error),
    #[error("The project frontmatter isn't valid YAML")]
    ProjectYaml(#[from] trail_yaml::Error),
    #[error("Unsupported frontmatter field: `{}`", .0.escape_debug())]
    UnknownField(String),
    #[error("Couldn't separate the legacy activity log from the task description")]
    AmbiguousActivity,
    #[error("Invalid value for `{0}`")]
    Field(&'static str),
    #[error("`{0}` must contain only printable ASCII")]
    ParticipantSpelling(&'static str),
    #[error("Invalid legacy task key: `{}`", .0.escape_debug())]
    Key(String),
    #[error("The task file doesn't match its project or parent folder")]
    Placement,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fields {
    title: String,
    status: String,
    kind: String,
    priority: String,
    assignee: String,
    reporter: String,
    #[serde(default)]
    resolution: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    blocked_by: Vec<String>,
    #[serde(default)]
    related: Vec<String>,
}

pub(crate) fn sections(text: &str) -> Result<(&str, &str), DataError> {
    let (first, after) = text.split_once('\n').ok_or(DataError::Frontmatter)?;
    if first.trim() != "---" {
        return Err(DataError::Frontmatter);
    }
    let mut end = 0;
    for line in after.split_inclusive('\n') {
        if line.trim() == "---" {
            return Ok((&after[..end], &after[end + line.len()..]));
        }
        end += line.len();
    }
    Err(DataError::Frontmatter)
}

pub(crate) fn parse(
    schema: &Schema,
    bytes: &[u8],
    path: ImportPath,
    key: LegacyKey,
    parent: Option<&LegacyKey>,
    archived: bool,
    order: usize,
) -> Result<Task, DataError> {
    let text = std::str::from_utf8(bytes)?.replace("\r\n", "\n");
    let (yaml, markdown) = sections(&text)?;
    let fields: Fields = crate::failsafe::read(yaml)?;
    let assignee = PrintablePerson::parse("assignee", &fields.assignee)?;
    let reporter = PrintablePerson::parse("reporter", &fields.reporter)?;
    let title = title(&fields.title)?;
    let status = field(schema.stored_task_status(&fields.status), "status")?;
    let kind = field(schema.interface_task_kind(&fields.kind), "kind")?;
    let priority = field(schema.stored_task_priority(&fields.priority), "priority")?;
    let resolution = match fields.resolution.as_deref() {
        None | Some("UNRESOLVED") => None,
        Some(value) => Some(field(schema.stored_task_resolution(value), "resolution")?),
    };
    if schema.is_closed(&status) != resolution.is_some() {
        return Err(DataError::Field("resolution"));
    }
    if schema.is_subtask(&kind) != parent.is_some() || parent == Some(&key) {
        return Err(DataError::Placement);
    }
    let assignee = if assignee.trimmed.eq_ignore_ascii_case("UNASSIGNED") {
        None
    } else {
        Some(assignee.name()?)
    };
    let reporter = reporter.name()?;
    if reporter.as_str().eq_ignore_ascii_case("UNASSIGNED") {
        return Err(DataError::Field("reporter"));
    }
    let created_at = utc_millis(&fields.created_at, "created_at")?;
    let updated_at = utc_millis(&fields.updated_at, "updated_at")?;
    if updated_at < created_at {
        return Err(DataError::Field("updated_at"));
    }
    let description = description(markdown)?;
    let heading = format!("\n# {}\n", title.as_str());
    let body = match description.strip_prefix(&heading) {
        Some("") => "",
        Some(after_heading) => after_heading.strip_prefix('\n').unwrap_or(description),
        None => description,
    }
    .parse()
    .map_err(|_| DataError::Field("body"))?;
    Ok(Task {
        path,
        key,
        order,
        archived,
        title,
        status,
        kind,
        priority,
        resolution,
        assignee,
        reporter,
        created_at,
        updated_at,
        body,
        depends_on: keys(&fields.depends_on)?,
        blocked_by: keys(&fields.blocked_by)?,
        related: keys(&fields.related)?,
    })
}

fn description(markdown: &str) -> Result<&str, DataError> {
    for (body, tail) in markdown.rmatch_indices("\n---\n\n# Activity Log\n") {
        let tail = &markdown[body + tail.len()..];
        let mut lines = tail.lines().filter(|line| !line.is_empty()).peekable();
        if !lines.next().is_some_and(activity_date) {
            continue;
        }
        if let Some(fence) = open_fence(&markdown[..body]) {
            if tail.lines().any(|line| fence.closes(line)) {
                continue;
            }
            return Err(DataError::AmbiguousActivity);
        }
        loop {
            if !lines.next().is_some_and(activity_field) {
                return Err(DataError::AmbiguousActivity);
            }
            while lines.next_if(|line| activity_field(line)).is_some() {}
            match lines.next() {
                None => break,
                Some(heading) if activity_date(heading) => {}
                Some(_) => return Err(DataError::AmbiguousActivity),
            }
        }
        return Ok(&markdown[..body]);
    }
    Ok(markdown)
}

struct Fence {
    marker: u8,
    count: usize,
}

impl Fence {
    fn closes(&self, line: &str) -> bool {
        fence_line(line).is_some_and(|(fence, tail)| {
            self.marker == fence.marker
                && self.count <= fence.count
                && tail.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
        })
    }
}

fn fence_line(line: &str) -> Option<(Fence, &str)> {
    let content = line.trim_start_matches(' ');
    let marker = *content.as_bytes().first()?;
    if line.len() - content.len() > 3 || !matches!(marker, b'`' | b'~') {
        return None;
    }
    let count = content.bytes().take_while(|&byte| byte == marker).count();
    (count >= 3).then(|| (Fence { marker, count }, &content[count..]))
}

fn open_fence(markdown: &str) -> Option<Fence> {
    let mut open: Option<Fence> = None;
    for line in markdown.lines() {
        if let Some(fence) = &open {
            if fence.closes(line) {
                open = None;
            }
        } else if let Some((fence, tail)) = fence_line(line)
            && (fence.marker != b'`' || !tail.contains('`'))
        {
            open = Some(fence);
        }
    }
    open
}

fn activity_date(line: &str) -> bool {
    line.strip_prefix("## ").is_some_and(|date| {
        date.parse::<Timestamp>().is_ok() || date.parse::<jiff::civil::Date>().is_ok()
    })
}

fn activity_field(line: &str) -> bool {
    line.strip_prefix("- **")
        .and_then(|entry| entry.split_once("**: "))
        .is_some_and(|(field, _)| !field.is_empty())
}

fn title(value: &str) -> Result<Title, DataError> {
    if value.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Err(DataError::Field("title"));
    }
    value.trim().parse().map_err(|_| DataError::Field("title"))
}

fn utc_millis(text: &str, name: &'static str) -> Result<Timestamp, DataError> {
    match <&[u8; 24]>::try_from(text.as_bytes()) {
        Ok(bytes)
            if matches!(
                (bytes[10], bytes[17], bytes[19], bytes[23]),
                (b'T', b'0'..=b'5', b'.', b'Z')
            ) =>
        {
            text.parse().map_err(|_| DataError::Field(name))
        }
        _ => Err(DataError::Field(name)),
    }
}

fn keys(values: &[String]) -> Result<Vec<LegacyKey>, DataError> {
    values.iter().map(|text| LegacyKey::parse(text)).collect()
}

fn field<T: Clone>(value: Option<&T>, name: &'static str) -> Result<T, DataError> {
    value.cloned().ok_or(DataError::Field(name))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn read_with(fields: &str) -> Result<Task, DataError> {
        let text = include_str!("../tests/it/task.md")
            .replacen("updated_at:", &format!("{fields}updated_at:"), 1)
            .replace("assignee: UNASSIGNED", "assignee: 123")
            .replace("reporter: USER", "reporter: null");
        read_fixture(&text)
    }

    fn read_fixture(text: &str) -> Result<Task, DataError> {
        parse(
            &Schema::format_1(),
            text.as_bytes(),
            "APP/APP-1.md".parse().unwrap(),
            LegacyKey::parse("APP-1").unwrap(),
            None,
            false,
            0,
        )
    }

    #[test]
    fn explicit_null_or_quoted_blank_is_not_an_empty_legacy_list_or_resolution() {
        for extra in [
            "related: null\n",
            "related: \"\"\n",
            "related: ~\n",
            "resolution: null\n",
            "resolution:\n",
        ] {
            assert!(read_with(extra).is_err(), "accepted {extra:?}");
        }
    }

    #[test]
    fn duplicate_and_unknown_fields_are_refused() {
        assert!(
            matches!(read_with("priority: HIGH\n"), Err(DataError::DuplicateField(key)) if key == "priority")
        );
        assert!(matches!(
            read_with("extra: something\n"),
            Err(DataError::TaskFields(_))
        ));
    }

    #[test]
    fn a_duplicate_wins_over_its_unsupported_yaml_value() {
        assert!(
            matches!(read_with("priority: {nested: HIGH}\n"), Err(DataError::DuplicateField(key)) if key == "priority")
        );
    }

    #[test]
    fn task_timestamps_require_the_fixed_width_utc_spelling() {
        for text in [
            "2026-03-24 12:00:00.000Z",
            "2026-03-24T12:00:60.000Z",
            "2026-03-24T12:00:00.00Z",
            "2026-03-24T12:00:00.000z",
        ] {
            assert!(
                matches!(
                    utc_millis(text, "created_at"),
                    Err(DataError::Field("created_at"))
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn participants_are_printable_and_nonempty_after_trimming() {
        let text = include_str!("../tests/it/task.md");
        let task = read_fixture(
            &text
                .replace("assignee: UNASSIGNED", r#"assignee: "  unassigned  ""#)
                .replace("reporter: USER", r#"reporter: "  Other User  ""#),
        )
        .unwrap();
        assert!(task.assignee.is_none());
        assert_eq!(task.reporter.as_str(), "Other User");

        let non_ascii = text.replace("reporter: USER", r#"reporter: "Café""#);
        assert!(matches!(
            read_fixture(&non_ascii),
            Err(DataError::ParticipantSpelling("reporter"))
        ));
        let tab = text.replace("assignee: UNASSIGNED", r#"assignee: "A\tB""#);
        assert!(matches!(
            read_fixture(&tab),
            Err(DataError::ParticipantSpelling("assignee"))
        ));
        let blank = text.replace("reporter: USER", r#"reporter: "  ""#);
        assert!(matches!(
            read_fixture(&blank),
            Err(DataError::Field("reporter"))
        ));

        let multiline_title = text.replace("title: First", r#"title: "First\u2028Second""#);
        assert!(matches!(
            read_fixture(&multiline_title),
            Err(DataError::Field("title"))
        ));
    }

    #[test]
    fn every_activity_date_requires_a_field() {
        let body = "Description.\n";
        let first = "\n---\n\n# Activity Log\n\n## 2026-03-24\n\n- **Status**: Done\n";
        let second = "\n## 2026-03-25\n\n- **Title**: Final\n";
        assert_eq!(
            description(&format!("{body}{first}{second}")).unwrap(),
            body
        );

        let without_field = "\n## 2026-03-25\n";
        assert!(matches!(
            description(&format!("{body}{first}{without_field}")),
            Err(DataError::AmbiguousActivity)
        ));
    }

    #[test]
    fn activity_like_text_in_a_fence_is_not_stripped() {
        let example =
            "````markdown\n\n---\n\n# Activity Log\n\n## 2026-03-24\n\n- **Status**: Done\n";
        assert!(matches!(
            description(example),
            Err(DataError::AmbiguousActivity)
        ));
        let closed = format!("{example}````\n");
        assert_eq!(description(&closed).unwrap(), closed);
        let fake_close = example.replacen("markdown\n", "markdown\n````\u{00a0}\n", 1);
        assert!(matches!(
            description(&fake_close),
            Err(DataError::AmbiguousActivity)
        ));
    }

    #[test]
    fn failsafe_text_and_empty_flow_and_block_lists_keep_their_meanings() {
        let task = read_with(
            "depends_on:\nblocked_by: [APP-2]\nrelated:\n  - APP-3\nresolution: UNRESOLVED\n",
        )
        .unwrap();
        assert_eq!(task.assignee.unwrap().as_str(), "123");
        assert_eq!(task.reporter.as_str(), "null");
        assert!(task.resolution.is_none());
        assert!(task.depends_on.is_empty());
        assert_eq!(task.blocked_by.first().unwrap().as_str(), "APP-2");
        assert_eq!(task.related.first().unwrap().as_str(), "APP-3");
    }
}
