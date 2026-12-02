use std::collections::BTreeSet;

use trail_id::EntityId;
use trail_jcs::Value;
use trail_keys::{BoardKeys, InvalidTaskRef, ResolveError};
use trail_page::{Entry, Page};
use trail_payload::{Assignment, FieldName, InvalidFieldName, Relation, RelationType};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HeldReason {
    #[error("Field `{0}` was removed from the file")]
    MissingField(String),
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error("Moving a task by editing its project, kind, or parent isn't supported yet")]
    Placement,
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
}

pub struct PageContext<'a> {
    pub base_keys: &'a BoardKeys<'a>,
    pub tip_keys: &'a BoardKeys<'a>,
}

pub fn compare(
    edited: &Page,
    base: &Page,
    tip: &Page,
    context: &PageContext<'_>,
) -> Result<Vec<Assignment>, HeldReason> {
    if changed(placement(edited), placement(base), placement(tip)) {
        return Err(HeldReason::Placement);
    }
    for key in ["created_at", "updated_at"] {
        let current = edited.frontmatter.get(key);
        if current.is_none()
            || changed(current, base.frontmatter.get(key), tip.frontmatter.get(key))
        {
            return Err(HeldReason::Timestamp(key));
        }
    }
    for (name, entry) in base.frontmatter.iter() {
        let key = name.as_str();
        if edited.frontmatter.get(key).is_none()
            && matches!(entry, Entry::Value(_))
            && key.parse::<FieldName>().is_ok()
        {
            return Err(HeldReason::MissingField(key.to_owned()));
        }
    }

    let mut edits = Vec::new();
    for (name, entry) in edited.frontmatter.iter() {
        let Entry::Value(value) = entry else { continue };
        let key = name.as_str();
        if changed(value, value_at(base, key), value_at(tip, key)) {
            edits.push(Assignment::Field {
                field: key.parse()?,
                value: value.clone(),
            });
        }
    }
    let file_relations = relations(edited, context.base_keys)?;
    let base_relations = relations(base, context.base_keys)?;
    let tip_relations = relations(tip, context.tip_keys)?;
    for relation in file_relations.symmetric_difference(&base_relations) {
        let held = file_relations.contains(relation);
        if held != tip_relations.contains(relation) {
            edits.push(Assignment::Relation {
                relation: relation.clone(),
                held,
            });
        }
    }
    if changed(&edited.body, &base.body, &tip.body) {
        edits.push(Assignment::Body(edited.body.clone()));
    }
    Ok(edits)
}

fn placement(page: &Page) -> [Option<&Entry>; 3] {
    ["project", "kind", "parent"].map(|key| page.frontmatter.get(key))
}

fn value_at<'a>(page: &'a Page, key: &str) -> &'a Value {
    match page.frontmatter.get(key) {
        Some(Entry::Value(value)) => value,
        _ => &Value::Null,
    }
}

fn relations(page: &Page, keys: &BoardKeys<'_>) -> Result<BTreeSet<Relation>, HeldReason> {
    let mut relations = BTreeSet::new();
    for (name, entry) in page.frontmatter.iter() {
        let Entry::List(peers) = entry else { continue };
        let relation: RelationType = name.as_str().parse().expect("parsed relation name");
        for peer in peers {
            relations.insert(Relation {
                relation: relation.clone(),
                peer: resolve_task(keys, peer)?,
            });
        }
    }
    Ok(relations)
}

fn resolve_task(keys: &BoardKeys<'_>, input: &str) -> Result<EntityId, HeldReason> {
    if let Ok(id) = input.parse() {
        return Ok(id);
    }
    let reference = input.parse().map_err(|source| HeldReason::TaskReference {
        reference: input.to_owned(),
        source,
    })?;
    Ok(keys.resolve_task(&reference)?)
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T) -> bool {
    edited != base && edited != tip
}
