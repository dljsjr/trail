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
    scalar,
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

/// The parts that Trail shows for a task. A conflict stands in its part's slot.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskFile {
    pub project: String,
    pub kind: TaskKind,
    pub parent: Option<String>,
    pub fields: BTreeMap<FieldName, FieldLine<WrittenValue>>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// The writer keeps the order of peers supplied by the view.
    pub relations: BTreeMap<RelationType, Vec<SpelledId>>,
    pub body: String,
    pub body_block: Option<BlockValues<String>>,
    pub rule_notes: Vec<String>,
}

pub struct Markdown {
    pub text: String,
    pub body_width: Option<usize>,
}

impl TaskFile {
    pub fn write(&self) -> Result<String, Error> {
        Ok(self.render()?.text)
    }

    pub fn render(&self) -> Result<Markdown, Error> {
        let mut text = String::from("---\n");
        if let Some(title) = self.fields.get(&fields::TITLE) {
            text.push_str(&write_field(&fields::TITLE, title)?);
        }
        text.push_str(&text_line("project", &self.project)?);
        text.push_str(&text_line("kind", self.kind.as_str())?);
        if let Some(parent) = &self.parent {
            text.push_str(&text_line("parent", parent)?);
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
        write_rule_notes(&mut text, &self.rule_notes);
        text.push_str("---\n");
        let (body, body_width) = if let Some(block) = &self.body_block {
            let sides = block.sides.map_ref(|side| body_lines(side));
            let (text, width) = write_sides(&BlockPart::Body, &body_lines(&block.base), &sides);
            (text, Some(width))
        } else {
            (body_lines(&self.body), None)
        };
        if !body.is_empty() {
            text.push('\n');
            text.push_str(&body);
        }
        Ok(Markdown { text, body_width })
    }
}

fn write_rule_notes(text: &mut String, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    text.push_str("# Rule conflicts (generated):\n");
    for line in notes
        .iter()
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
        FieldLine::Block(block) => {
            let present = |value: &Option<WrittenValue>| match value {
                None => Ok(String::new()),
                Some(value) => field_line(key, value),
            };
            let base = present(&block.base)?;
            let sides = Sides {
                first: present(&block.sides.first)?,
                second: present(&block.sides.second)?,
                rest: block
                    .sides
                    .rest
                    .iter()
                    .map(present)
                    .collect::<Result<_, _>>()?,
            };
            Ok(write_sides(&BlockPart::Field(name.clone()), &base, &sides).0)
        }
    }
}

fn body_lines(body: &str) -> String {
    if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    }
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
