use jiff::Timestamp;
use serde::Deserialize;
use trail_keys::ProjectKey;
use trail_one_line::{OneLine, Title};
use trail_schema::{Schema, TaskKind, TaskPriority, TaskResolution, TaskStatus};
use trail_task::Body;

use crate::SourcePath;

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
        if !project_spelling(project)
            || number.is_empty()
            || !number.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(DataError::Key(text.to_owned()));
        }
        Ok(Self(text.to_owned()))
    }
}

pub(crate) fn project_spelling(text: &str) -> bool {
    text.len() >= 2 && text.bytes().all(|byte| byte.is_ascii_uppercase())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Task {
    pub path: SourcePath,
    pub key: LegacyKey,
    pub project: ProjectKey,
    pub parent: Option<LegacyKey>,
    pub archived: bool,
    pub title: Title,
    pub status: TaskStatus,
    pub kind: TaskKind,
    pub priority: TaskPriority,
    pub resolution: Option<TaskResolution>,
    pub assignee: Option<OneLine>,
    pub reporter: OneLine,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub body: Body,
    pub depends_on: Vec<LegacyKey>,
    pub blocked_by: Vec<LegacyKey>,
    pub related: Vec<LegacyKey>,
}

#[derive(Debug, thiserror::Error)]
pub enum DataError {
    #[error("The file isn't UTF-8 text")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("The file needs a frontmatter block between `---` lines")]
    Frontmatter,
    #[error("The frontmatter isn't valid for legacy task data")]
    Yaml(#[source] Box<serde_saphyr::Error>),
    #[error("The project frontmatter isn't valid YAML")]
    ProjectYaml(#[from] trail_yaml::Error),
    #[error("Unsupported frontmatter field: `{}`", .0.escape_debug())]
    UnknownField(String),
    #[error("Couldn't separate the legacy activity log from the task description")]
    AmbiguousActivity,
    #[error("Invalid value for `{0}`")]
    Field(&'static str),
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
    bytes: &[u8],
    path: SourcePath,
    key: LegacyKey,
    project: ProjectKey,
    parent: Option<LegacyKey>,
    archived: bool,
) -> Result<Task, DataError> {
    let text = std::str::from_utf8(bytes)?.replace("\r\n", "\n");
    let (yaml, markdown) = sections(&text)?;
    let options = serde_saphyr::options! {
        null_as_string: true,
        duplicate_keys: serde_saphyr::DuplicateKeyPolicy::Error,
        merge_keys: serde_saphyr::MergeKeyPolicy::Error,
        with_snippet: false,
    };
    let fields: Fields = serde_saphyr::from_str_with_options(yaml, options)
        .map_err(|error| DataError::Yaml(Box::new(error)))?;
    let schema = Schema::format_1();
    let title: Title = title_or_person(&fields.title, "title")?;
    let status = field(schema.stored_task_status(&fields.status), "status")?;
    let kind = field(schema.stored_task_kind(&fields.kind), "kind")?;
    let priority = field(schema.stored_task_priority(&fields.priority), "priority")?;
    let resolution = match fields.resolution.as_deref() {
        None | Some("UNRESOLVED") => None,
        Some(value) => Some(field(schema.stored_task_resolution(value), "resolution")?),
    };
    if schema.is_closed(&status) != resolution.is_some() {
        return Err(DataError::Field("resolution"));
    }
    if !key
        .as_str()
        .strip_prefix(project.as_str())
        .is_some_and(|tail| tail.starts_with('-'))
        || (kind.as_str() == "SUBTASK") != parent.is_some()
        || parent.as_ref() == Some(&key)
    {
        return Err(DataError::Placement);
    }
    let assignee = if fields.assignee.trim().eq_ignore_ascii_case("UNASSIGNED") {
        None
    } else {
        Some(title_or_person(&fields.assignee, "assignee")?)
    };
    let reporter: OneLine = title_or_person(&fields.reporter, "reporter")?;
    if reporter.as_str().eq_ignore_ascii_case("UNASSIGNED") {
        return Err(DataError::Field("reporter"));
    }
    let created_at = utc_millis(&fields.created_at, "created_at")?;
    let updated_at = utc_millis(&fields.updated_at, "updated_at")?;
    if updated_at < created_at {
        return Err(DataError::Field("updated_at"));
    }
    let heading = format!("\n# {}\n\n", title.as_str());
    let body = description(markdown.strip_prefix(&heading).unwrap_or(markdown))?
        .parse()
        .map_err(|_| DataError::Field("body"))?;
    Ok(Task {
        path,
        key,
        project,
        parent,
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
        if !lines.peek().is_some_and(|line| activity_date(line)) {
            continue;
        }
        while let Some(heading) = lines.next() {
            if !activity_date(heading) || !lines.next().is_some_and(activity_field) {
                return Err(DataError::AmbiguousActivity);
            }
            while lines.peek().is_some_and(|line| activity_field(line)) {
                lines.next();
            }
        }
        return Ok(&markdown[..body]);
    }
    Ok(markdown)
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

fn title_or_person<T: std::str::FromStr>(value: &str, name: &'static str) -> Result<T, DataError> {
    if value.trim().is_empty() || value.contains(['\r', '\n', '\u{2028}', '\u{2029}']) {
        return Err(DataError::Field(name));
    }
    value.trim().parse().map_err(|_| DataError::Field(name))
}

fn utc_millis(text: &str, name: &'static str) -> Result<Timestamp, DataError> {
    if text.len() != 24 || !text.ends_with('Z') || text.as_bytes().get(19) != Some(&b'.') {
        return Err(DataError::Field(name));
    }
    text.parse().map_err(|_| DataError::Field(name))
}

fn keys(values: &[String]) -> Result<Vec<LegacyKey>, DataError> {
    values.iter().map(|text| LegacyKey::parse(text)).collect()
}

fn field<T: Clone>(value: Option<&T>, name: &'static str) -> Result<T, DataError> {
    value.cloned().ok_or(DataError::Field(name))
}
