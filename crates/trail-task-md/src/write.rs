use std::collections::BTreeMap;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_log::Sides;
use trail_op::Timestamp;
use trail_payload::{FieldName, RelationType};
use trail_schema::{TaskKind, TaskResolution, TaskStatus, fields};

use crate::{
    BlockValues, Error, FieldLine,
    block::{BlockPart, MARKERS, MIN_MARKER, run},
    body, scalar,
};

/// A reference and the exact spelling the file shows for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpelledId {
    pub id: EntityId,
    pub spelling: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WrittenValue {
    Json(Value),
    Identity(SpelledId),
    Status(TaskStatus),
    Resolution(TaskResolution),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrittenParent {
    Project(SpelledId),
    Task(SpelledId),
}

#[derive(Debug, Clone, PartialEq)]
pub enum WrittenLocation {
    Lines {
        project: Option<SpelledId>,
        parent: Option<SpelledId>,
    },
    Block(BlockValues<WrittenParent>),
}

/// The parts that Trail shows for a task. A conflict stands in its part's slot.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFile {
    pub location: WrittenLocation,
    pub kind: TaskKind,
    pub fields: BTreeMap<FieldName, FieldLine<WrittenValue>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// The writer keeps the order of peers supplied by the view.
    pub relations: BTreeMap<RelationType, Vec<SpelledId>>,
    pub body: String,
    pub body_block: Option<BlockValues<String>>,
    /// A generated explanation of why this task has no project.
    pub divergence: Option<String>,
}

pub struct Markdown {
    pub text: String,
    pub body_width: Option<usize>,
}

impl TaskFile {
    pub fn render(&self, rule_notes: &[String]) -> Result<Markdown, Error> {
        let mut text = String::from("---\n");
        if let Some(title) = self.fields.get(&fields::TITLE) {
            text.push_str(&write_field(&fields::TITLE, title)?);
        }
        let kind = text_line("kind", self.kind.as_str())?;
        match &self.location {
            WrittenLocation::Lines { project, parent } => {
                if let Some(project) = project {
                    text.push_str(&text_line("project", &project.spelling)?);
                }
                text.push_str(&kind);
                if let Some(parent) = parent {
                    text.push_str(&text_line("parent", &parent.spelling)?);
                }
            }
            WrittenLocation::Block(block) => {
                text.push_str(&kind);
                text.push_str(&write_block(
                    &BlockPart::Parent,
                    block,
                    |parent| match parent {
                        WrittenParent::Project(project) => text_line("project", &project.spelling),
                        WrittenParent::Task(task) => text_line("parent", &task.spelling),
                    },
                )?);
            }
        }
        for (name, line) in self
            .fields
            .iter()
            .filter(|(name, _)| *name != &fields::TITLE)
        {
            text.push_str(&write_field(name, line)?);
        }
        text.push_str(&text_line("created_at", &self.created_at.to_string())?);
        text.push_str(&text_line("updated_at", &self.updated_at.to_string())?);
        for (relation, peers) in self.relations.iter().filter(|(_, peers)| !peers.is_empty()) {
            let key = relation.as_str();
            text.push_str(&format!("{key}:\n"));
            for peer in peers {
                let item = scalar::write_string(&peer.spelling).map_err(unwritable(key))?;
                text.push_str(&format!("  - {item}\n"));
            }
        }
        if let Some(divergence) = &self.divergence {
            write_notes(
                &mut text,
                "Divergent",
                [
                    divergence.as_str(),
                    "To end it, change `parent` to a top-level task, or remove `parent` and add a `project` line.",
                ],
            );
        }
        if !rule_notes.is_empty() {
            write_notes(
                &mut text,
                "Rule conflicts",
                rule_notes.iter().map(String::as_str),
            );
        }
        text.push_str("---\n");
        let (body, body_width) = if let Some(block) = &self.body_block {
            let sides = block.sides.map_ref(|side| body::write(side));
            let (text, width) = write_sides(&BlockPart::Body, &body::write(&block.base), &sides);
            (text, Some(width))
        } else {
            (body::write(&self.body), None)
        };
        if !body.is_empty() {
            text.push('\n');
            text.push_str(&body);
        }
        Ok(Markdown { text, body_width })
    }
}

fn write_notes<'a>(text: &mut String, title: &str, notes: impl IntoIterator<Item = &'a str>) {
    text.push_str(&format!("# {title} (generated):\n"));
    for line in notes
        .into_iter()
        .flat_map(|note| note.split_terminator(['\r', '\n']))
        .filter(|line| !line.is_empty())
    {
        text.push_str("# ");
        text.push_str(line);
        text.push('\n');
    }
}

fn write_field(name: &FieldName, line: &FieldLine<WrittenValue>) -> Result<String, Error> {
    let key = name.as_str();
    match line {
        FieldLine::Plain(value) => field_line(key, value),
        FieldLine::Block(block) => write_block(&BlockPart::Field(name.clone()), block, |value| {
            value
                .as_ref()
                .map_or_else(|| Ok(String::new()), |value| field_line(key, value))
        }),
    }
}

fn write_block<T>(
    part: &BlockPart,
    block: &BlockValues<T>,
    render: impl Fn(&T) -> Result<String, Error>,
) -> Result<String, Error> {
    let base = render(&block.base)?;
    let sides = block
        .sides
        .map_ref(render)
        .try_map(std::convert::identity)?;
    Ok(write_sides(part, &base, &sides).0)
}

fn text_line(key: &str, value: &str) -> Result<String, Error> {
    let value = scalar::write_string(value).map_err(unwritable(key))?;
    Ok(format!("{key}: {value}\n"))
}

fn field_line(key: &str, value: &WrittenValue) -> Result<String, Error> {
    match value {
        WrittenValue::Json(value) => {
            let value = scalar::write_value(value).map_err(unwritable(key))?;
            Ok(format!("{key}: {value}\n"))
        }
        WrittenValue::Identity(reference) => text_line(key, &reference.spelling),
        WrittenValue::Status(word) => text_line(key, word.as_str()),
        WrittenValue::Resolution(word) => text_line(key, word.as_str()),
    }
}

fn unwritable(key: &str) -> impl FnOnce(trail_jcs::Error) -> Error + '_ {
    move |source| Error::UnwritableValue {
        key: key.to_owned(),
        source,
    }
}

fn write_sides(label: &BlockPart, base: &str, sides: &Sides<String>) -> (String, usize) {
    let width = marker_width(sides.iter().map(String::as_str).chain([base]));
    let marker = |ch: &str| ch.repeat(width);
    if sides.rest.is_empty() {
        let Sides {
            first: one,
            second: two,
            ..
        } = sides;
        return (
            format!(
                "{} conflict {label}: side 1 of 2\n{one}{} base\n{base}{}\n{two}{} conflict {label}: side 2 of 2\n",
                marker("<"),
                marker("|"),
                marker("="),
                marker(">")
            ),
            width,
        );
    }
    let mut text = format!("{} conflict {label}\n", marker("<"));
    let plus = marker("+");
    let count = sides.rest.len() + 2;
    for (index, side) in sides.iter().enumerate() {
        text.push_str(&format!("{plus} side {} of {count}\n{side}", index + 1));
        if index == 0 {
            text.push_str(&format!("{} base\n{base}", marker("-")));
        }
    }
    text.push_str(&format!("{} conflict {label} ends\n", marker(">")));
    (text, width)
}

fn marker_width<'a>(values: impl IntoIterator<Item = &'a str>) -> usize {
    values
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| {
            let marker = line.chars().next().filter(|c| MARKERS.contains(*c))?;
            Some(run(line, marker) + 1)
        })
        .fold(MIN_MARKER, usize::max)
}
