use std::collections::BTreeSet;

use trail_file_format::{BlockLabel, BlockPart, Entry, NoteLabel, ParsedFile};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_keys::{DisplayKeys, InvalidTaskRef, ResolveError};
use trail_payload::{Assignment, FieldName, InvalidFieldName, Relation, RelationType};
use trail_schema::Schema;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HeldReason {
    #[error("Field `{0}` was removed from the file")]
    MissingField(String),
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
    pub identities: &'a [IdentityKey<'a>],
}

pub struct IdentityKey<'a> {
    pub id: EntityId,
    pub name: Option<&'a str>,
    pub aliases: &'a [&'a str],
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
    pub interrupted_base: Option<(&'a ParsedFile, FileKeys<'a>)>,
    pub schema: &'a Schema,
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportPlan {
    pub assignments: Vec<Assignment>,
    pub replacements: Vec<Assignment>,
    pub removed_notes: Vec<OpId>,
}

pub fn compare(
    edited: &ParsedFile,
    base: &ParsedFile,
    tip: &ParsedFile,
    context: &FileContext<'_>,
) -> Result<ImportPlan, HeldReason> {
    let interrupted_base = context.interrupted_base.map(|(file, _)| file);
    let BlockChanges {
        replaced,
        removed_notes,
    } = block_changes(edited, base, interrupted_base)?;
    match context.kind {
        FileKind::Task => {
            let edited_placement = placement(edited);
            let replacing = replaced.contains(&BlockPart::Placement)
                && !plain_files(base, interrupted_base, &BlockPart::Placement)
                    .any(|file| placement(file) == edited_placement);
            if replacing
                || changed(
                    edited_placement,
                    placement(base),
                    placement(tip),
                    interrupted_base.map(placement),
                )
            {
                return Err(HeldReason::Placement);
            }
        }
        FileKind::Project => {
            let key = |file| value_at(file, "key");
            let part = BlockPart::Field("key".parse().expect("known field name"));
            let replacing = replaced.contains(&part)
                && !plain_files(base, interrupted_base, &part).any(|file| key(file) == key(edited));
            if replacing || changed(key(edited), key(base), key(tip), interrupted_base.map(key)) {
                return Err(HeldReason::ProjectKey);
            }
        }
    }
    for key in ["created_at", "updated_at"] {
        let current = edited.frontmatter.get(key);
        if current.is_none()
            || changed(
                current,
                base.frontmatter.get(key),
                tip.frontmatter.get(key),
                interrupted_base.map(|file| file.frontmatter.get(key)),
            )
        {
            return Err(HeldReason::Timestamp(key));
        }
    }
    for (name, entry) in base.frontmatter.iter() {
        let key = name.as_str();
        if edited.frontmatter.get(key).is_none()
            && matches!(entry, Entry::Value(_))
            && interrupted_base.is_none_or(|file| file.frontmatter.get(key).is_some())
            && key.parse::<FieldName>().is_ok()
        {
            return Err(HeldReason::MissingField(key.to_owned()));
        }
    }

    let mut plan = ImportPlan {
        removed_notes: removed_notes.into_iter().collect(),
        ..Default::default()
    };
    for (name, entry) in edited.frontmatter.iter() {
        let Entry::Value(value) = entry else { continue };
        let key = name.as_str();
        if ["project", "kind", "parent", "created_at", "updated_at"].contains(&key) {
            continue;
        }
        let field: FieldName = key.parse()?;
        let part = BlockPart::Field(field.clone());
        let replacement = replaced.contains(&part);
        let known = [
            Some((base, context.base)),
            (!replacement).then_some((tip, context.tip)),
            context.interrupted_base,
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
                        HeldReason::TaskField {
                            field: field.clone(),
                            source,
                        }
                    })
                }
                FileKind::Project => trail_project::read_field(&field, value, context.schema)
                    .map_err(|source| HeldReason::ProjectField {
                        field: field.clone(),
                        source,
                    }),
            }?;
        let value = if matches!(context.kind, FileKind::Task)
            && context.schema.task_identity_fields().contains(&key)
        {
            if !matches!(value, Value::String(_) | Value::Null) {
                return Err(HeldReason::IdentityValue(field));
            }
            let edited = match (
                identity_id(&value, context.base.identities),
                context.interrupted_base,
            ) {
                (Err(HeldReason::UnknownIdentity(_)), Some((_, keys))) => {
                    identity_id(&value, keys.identities)?
                }
                (id, _) => id?,
            };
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
        resolve_task(
            [
                Some(context.base.tasks),
                context.interrupted_base.map(|(_, keys)| keys.tasks),
                Some(context.tip.tasks),
            ]
            .into_iter()
            .flatten(),
            peer,
        )
    })?;
    let base_relations = relations(base, |peer| resolve_task([context.base.tasks], peer))?;
    let tip_relations = relations(tip, |peer| resolve_task([context.tip.tasks], peer))?;
    let interrupted_relations = context
        .interrupted_base
        .map(|(file, keys)| relations(file, |peer| resolve_task([keys.tasks], peer)))
        .transpose()?;
    for relation in file_relations.symmetric_difference(&base_relations) {
        let held = file_relations.contains(relation);
        if held != tip_relations.contains(relation)
            && interrupted_relations
                .as_ref()
                .is_none_or(|relations| held != relations.contains(relation))
        {
            plan.assignments.push(Assignment::Relation {
                relation: relation.clone(),
                held,
            });
        }
    }
    let body_replaced = replaced.contains(&BlockPart::Body);
    let body_unchanged = [
        Some(base),
        (!body_replaced).then_some(tip),
        interrupted_base,
    ]
    .into_iter()
    .flatten()
    .any(|file| !has_part(file, &BlockPart::Body) && edited.body == file.body);
    if !has_part(edited, &BlockPart::Body) && !body_unchanged {
        let body = edited
            .body
            .parse::<trail_task::Body>()
            .map_err(HeldReason::Body)?;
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
    file.blocks
        .iter()
        .any(|block| matches!(&block.label, BlockLabel::Part(found) if found == part))
}

fn plain_files<'a>(
    base: &'a ParsedFile,
    interrupted_base: Option<&'a ParsedFile>,
    part: &'a BlockPart,
) -> impl Iterator<Item = &'a ParsedFile> {
    std::iter::once(base)
        .chain(interrupted_base)
        .filter(move |file| !has_part(file, part))
}

#[derive(Default)]
struct BlockChanges<'a> {
    replaced: BTreeSet<&'a BlockPart>,
    removed_notes: BTreeSet<OpId>,
}

fn block_changes<'a>(
    edited: &ParsedFile,
    base: &'a ParsedFile,
    interrupted_base: Option<&'a ParsedFile>,
) -> Result<BlockChanges<'a>, HeldReason> {
    let recorded = [Some(base), interrupted_base];
    let mut kept = BTreeSet::new();
    for block in &edited.blocks {
        if !kept.insert(&block.label)
            || !recorded
                .iter()
                .flatten()
                .any(|file| file.blocks.contains(block))
        {
            return Err(HeldReason::ConflictBlock);
        }
    }
    let mut changes = BlockChanges::default();
    for block in recorded.into_iter().flatten().flat_map(|file| &file.blocks) {
        if kept.contains(&block.label) {
            continue;
        }
        match &block.label {
            BlockLabel::Part(part @ BlockPart::Field(name)) => {
                if !matches!(edited.frontmatter.get(name.as_str()), Some(Entry::Value(_))) {
                    let was_absent = plain_files(base, interrupted_base, part)
                        .any(|file| file.frontmatter.get(name.as_str()).is_none());
                    if was_absent {
                        continue;
                    }
                    return Err(HeldReason::MissingField(name.to_string()));
                }
                changes.replaced.insert(part);
            }
            BlockLabel::Part(part @ (BlockPart::Body | BlockPart::Placement)) => {
                changes.replaced.insert(part);
            }
            BlockLabel::Note(NoteLabel::Rule { id, .. } | NoteLabel::Kind { id, .. }) => {
                let has_label =
                    |file: &ParsedFile| file.blocks.iter().any(|prior| prior.label == block.label);
                if has_label(base) && interrupted_base.is_none_or(has_label) {
                    changes.removed_notes.insert(*id);
                }
            }
        }
    }
    Ok(changes)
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
    resolve: impl Fn(&str) -> Result<EntityId, HeldReason>,
) -> Result<BTreeSet<Relation>, HeldReason> {
    let mut relations = BTreeSet::new();
    for (name, entry) in file.frontmatter.iter() {
        let Entry::List(peers) = entry else { continue };
        let relation: RelationType = name.as_str().parse().expect("parsed relation name");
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
) -> Result<EntityId, HeldReason> {
    if let Ok(id) = input.parse() {
        return Ok(id);
    }
    let reference = input.parse().map_err(|source| HeldReason::TaskReference {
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

fn identity_id(value: &Value, keys: &[IdentityKey<'_>]) -> Result<Option<EntityId>, HeldReason> {
    let Value::String(label) = value else {
        return Ok(None);
    };
    if let Ok(id) = label.parse() {
        return Ok(Some(id));
    }
    let mut matches = keys.iter().filter(|key| {
        key.name == Some(label.as_str())
            || key.aliases.contains(&label.as_str())
            || label
                .strip_suffix(')')
                .and_then(|text| text.rsplit_once(" ("))
                .is_some_and(|(name, prefix)| {
                    !prefix.is_empty()
                        && key.name == Some(name)
                        && key.id.to_string().starts_with(prefix)
                })
    });
    match (matches.next(), matches.next()) {
        (Some(key), None) => Ok(Some(key.id)),
        (None, _) => Err(HeldReason::UnknownIdentity(label.clone())),
        _ => Err(HeldReason::AmbiguousIdentity(label.clone())),
    }
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T, interrupted_base: Option<T>) -> bool {
    edited != base && edited != tip && interrupted_base.is_none_or(|value| edited != value)
}
