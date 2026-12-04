use std::collections::BTreeSet;

use trail_file_format::{BlockPart, Entry, ParsedFile};
use trail_id::EntityId;
use trail_identity_labels::{Identities, Unresolved};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, InvalidTaskRef, ResolveError};
use trail_op::EntityType;
use trail_payload::{Assignment, FieldName, InvalidFieldName, Relation, RelationType};
use trail_schema::{Schema, fields};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditRefusal {
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("Moving a task by editing its project, kind, or parent isn't supported yet")]
    Placement,
    #[error("Renaming a project in its file isn't supported yet")]
    ProjectKey,
    #[error("A conflict block was added or edited without removing its markers")]
    ConflictBlock,
    #[error(transparent)]
    FieldName(#[from] InvalidFieldName),
    #[error("`{reference}` isn't a task reference")]
    TaskReference {
        reference: String,
        #[source]
        source: InvalidTaskRef,
    },
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("Field `{0}` must name an identity")]
    IdentityValue(FieldName),
    #[error("No identity matches `{0}`")]
    UnknownIdentity(String),
    #[error("More than one identity matches `{0}`")]
    AmbiguousIdentity(String),
    #[error("Couldn't use the value of field `{field}`")]
    TaskField {
        field: FieldName,
        #[source]
        source: trail_task::FieldValueError,
    },
    #[error("Couldn't use the value of field `{field}`")]
    ProjectField {
        field: FieldName,
        #[source]
        source: trail_project::FieldValueError,
    },
    #[error(transparent)]
    Resolution(#[from] trail_task::Error),
    #[error("The body {0}")]
    Body(trail_task::Error),
}

#[derive(Clone, Copy)]
pub struct FileKeys<'a> {
    pub tasks: &'a DisplayKeys<'a>,
    pub identities: &'a Identities<'a>,
}

#[derive(Clone, Copy)]
pub enum FileKind {
    Task,
    Project,
}

pub struct FileContext<'a> {
    pub kind: FileKind,
    pub base: FileKeys<'a>,
    pub tip: FileKeys<'a>,
    pub schema: &'a Schema,
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportPlan {
    pub assignments: Vec<Assignment>,
    pub replacements: Vec<Assignment>,
}

pub fn compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
    context: &FileContext<'_>,
) -> Result<ImportPlan, EditRefusal> {
    let replaced = replaced_blocks(edited, base)?;
    match context.kind {
        FileKind::Task => {
            if changed(placement(edited), placement(base), placement(tip)) {
                return Err(EditRefusal::Placement);
            }
        }
        FileKind::Project => {
            let part = BlockPart::Field(fields::KEY);
            let [edited, base, tip] =
                [edited, base, tip].map(|file| value_at(file, fields::KEY.as_str()));
            if replaced.contains(&part) || changed(edited, base, tip) {
                return Err(EditRefusal::ProjectKey);
            }
        }
    }
    for key in ["created_at", "updated_at"] {
        let current = edited.frontmatter.get(key);
        if current.is_none()
            || changed(current, base.frontmatter.get(key), tip.frontmatter.get(key))
        {
            return Err(EditRefusal::Timestamp(key));
        }
    }
    let mut plan = ImportPlan::default();
    for field in fields_to_compare(edited, base, &replaced)? {
        let key = field.as_str();
        let value = value_at(edited, key);
        let part = BlockPart::Field(field.clone());
        let replacement = replaced.contains(&part);
        let known = [
            Some((base, context.base)),
            (!replacement).then_some((tip, context.tip)),
        ]
        .map(|prior| {
            prior
                .filter(|(file, _)| !has_part(file, &part))
                .map(|(file, keys)| (value_at(file, key), keys))
        });
        if known.iter().flatten().any(|(known, _)| value == *known) {
            continue;
        }
        let value =
            match context.kind {
                FileKind::Task => {
                    trail_task::read_field(&field, value, context.schema).map_err(|source| {
                        EditRefusal::TaskField {
                            field: field.clone(),
                            source,
                        }
                    })
                }
                FileKind::Project => trail_project::read_field(&field, value, context.schema)
                    .map_err(|source| EditRefusal::ProjectField {
                        field: field.clone(),
                        source,
                    }),
            }?;
        let value = if matches!(context.kind, FileKind::Task)
            && fields::is_identity_reference(EntityType::Task, &field)
        {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(EditRefusal::IdentityValue(field));
            }
            let edited = identity_id(&value, context.base.identities)?;
            if known
                .iter()
                .flatten()
                .any(|(known, keys)| identity_id(known, keys.identities).ok() == Some(edited))
            {
                continue;
            }
            edited.map_or(Value::Null, |id| Value::String(id.to_string()))
        } else {
            if known.iter().flatten().any(|(known, _)| &value == *known) {
                continue;
            }
            value
        };
        let assignment = Assignment::Field { field, value };
        if replacement {
            plan.replacements.push(assignment);
        } else {
            plan.assignments.push(assignment);
        }
    }
    let file_relations = relations(edited, |peer| {
        resolve_task([context.base.tasks, context.tip.tasks], peer)
    })?;
    let base_relations = relations(base, |peer| resolve_task([context.base.tasks], peer))?;
    let tip_relations = relations(tip, |peer| resolve_task([context.tip.tasks], peer))?;
    for relation in file_relations.symmetric_difference(&base_relations) {
        let held = file_relations.contains(relation);
        if held != tip_relations.contains(relation) {
            plan.assignments.push(Assignment::Relation {
                relation: relation.clone(),
                held,
            });
        }
    }
    let body_replaced = replaced.contains(&BlockPart::Body);
    let body_unchanged = [Some(base), (!body_replaced).then_some(tip)]
        .into_iter()
        .flatten()
        .any(|file| !has_part(file, &BlockPart::Body) && edited.body == file.body);
    if !has_part(edited, &BlockPart::Body) && !body_unchanged {
        let body = edited
            .body
            .parse::<trail_task::Body>()
            .map_err(EditRefusal::Body)?;
        let edits = if body_replaced {
            &mut plan.replacements
        } else {
            &mut plan.assignments
        };
        edits.push(Assignment::Body(body.as_str().to_owned()));
    }
    Ok(plan)
}

fn has_part(file: &ParsedFile, part: &BlockPart) -> bool {
    file.blocks.iter().any(|block| &block.part == part)
}

/// The fields that an edit can change: those with a line in the edited file,
/// and those that lost the line or the conflict block they had.
fn fields_to_compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    replaced: &BTreeSet<&BlockPart>,
) -> Result<BTreeSet<FieldName>, EditRefusal> {
    let lines = [edited, base]
        .into_iter()
        .flat_map(|file| file.frontmatter.iter())
        .filter(|(name, entry)| {
            matches!(entry, Entry::Value(_))
                && !["project", "kind", "parent", "created_at", "updated_at"]
                    .contains(&name.as_str())
        })
        .map(|(name, _)| name.as_str().parse());
    let blocks = replaced.iter().filter_map(|part| match part {
        BlockPart::Field(name) => Some(Ok(name.clone())),
        BlockPart::Body => None,
    });
    Ok(lines.chain(blocks).collect::<Result<_, _>>()?)
}

fn replaced_blocks<'a>(
    edited: &ParsedFile,
    base: &'a ParsedFile,
) -> Result<BTreeSet<&'a BlockPart>, EditRefusal> {
    let mut kept = BTreeSet::new();
    for block in &edited.blocks {
        if !kept.insert(&block.part) || !base.blocks.contains(block) {
            return Err(EditRefusal::ConflictBlock);
        }
    }
    let mut replaced = BTreeSet::new();
    for block in &base.blocks {
        if !kept.contains(&block.part) {
            replaced.insert(&block.part);
        }
    }
    Ok(replaced)
}

fn placement(file: &ParsedFile) -> [Option<&Entry>; 3] {
    ["project", "kind", "parent"].map(|key| file.frontmatter.get(key))
}

fn value_at<'a>(file: &'a ParsedFile, key: &str) -> &'a Value {
    match file.frontmatter.get(key) {
        Some(Entry::Value(value)) => value,
        _ => &Value::Null,
    }
}

fn relations(
    file: &ParsedFile,
    resolve: impl Fn(&str) -> Result<EntityId, EditRefusal>,
) -> Result<BTreeSet<Relation>, EditRefusal> {
    let mut relations = BTreeSet::new();
    for (name, entry) in file.frontmatter.iter() {
        let Entry::List(peers) = entry else { continue };
        let relation = RelationType::from(name.clone());
        for peer in peers {
            relations.insert(Relation {
                relation: relation.clone(),
                peer: resolve(peer)?,
            });
        }
    }
    Ok(relations)
}

fn resolve_task<'a>(
    keys: impl IntoIterator<Item = &'a DisplayKeys<'a>>,
    input: &str,
) -> Result<EntityId, EditRefusal> {
    if let Ok(id) = input.parse() {
        return Ok(id);
    }
    let reference = input.parse().map_err(|source| EditRefusal::TaskReference {
        reference: input.to_owned(),
        source,
    })?;
    for keys in keys {
        match keys.resolve_task(&reference) {
            Err(ResolveError::NotFound(_)) => continue,
            result => return Ok(result?),
        }
    }
    Err(ResolveError::NotFound(input.to_owned()).into())
}

fn identity_id(
    value: &Value,
    identities: &Identities<'_>,
) -> Result<Option<EntityId>, EditRefusal> {
    let Value::String(label) = value else {
        return Ok(None);
    };
    identities
        .resolve(label)
        .map(Some)
        .map_err(|unresolved| match unresolved {
            Unresolved::Unknown => EditRefusal::UnknownIdentity(label.clone()),
            Unresolved::Ambiguous => EditRefusal::AmbiguousIdentity(label.clone()),
        })
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T) -> bool {
    edited != base && edited != tip
}
