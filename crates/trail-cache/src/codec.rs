use std::collections::{BTreeMap, BTreeSet};

use trail_entity::{CheckedField, Identity, TaskConflict};
use trail_id::{EntityId, OpId};
use trail_jcs::Value;
use trail_log::{CanonicalSides, ConflictValues, OpenConflict, Values};
use trail_op::{EntityType, Timestamp};
use trail_payload::RelationType;
use trail_schema::{Schema, fields};

use crate::{ProjectRow, Row, RowData, TaskRow};

#[derive(Default)]
pub(crate) struct Pack(pub(crate) Vec<u8>);

impl Pack {
    pub(crate) fn byte(&mut self, value: u8) {
        self.0.push(value);
    }

    pub(crate) fn fixed(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    pub(crate) fn number(&mut self, value: u64) {
        self.fixed(&value.to_le_bytes());
    }

    pub(crate) fn text(&mut self, text: &str) {
        self.number(text.len() as u64);
        self.fixed(text.as_bytes());
    }

    pub(crate) fn optional<T>(&mut self, value: Option<T>, write: impl FnOnce(&mut Self, T)) {
        if let Some(value) = value {
            self.byte(1);
            write(self, value);
        } else {
            self.byte(0);
        }
    }

    fn strings(&mut self, values: &[String]) {
        self.number(values.len() as u64);
        for value in values {
            self.text(value);
        }
    }

    pub(crate) fn entity(&mut self, id: EntityId) {
        self.fixed(id.as_bytes());
    }
}

pub(crate) struct Unpack<'a>(pub(crate) &'a [u8]);

impl<'a> Unpack<'a> {
    pub(crate) fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (value, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*value)
    }

    pub(crate) fn byte(&mut self) -> Option<u8> {
        Some(u8::from_le_bytes(self.fixed()?))
    }

    pub(crate) fn number(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.fixed()?))
    }

    pub(crate) fn text(&mut self) -> Option<&'a str> {
        let len = usize::try_from(self.number()?).ok()?;
        let (value, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        std::str::from_utf8(value).ok()
    }

    pub(crate) fn optional<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<Option<T>> {
        match self.byte()? {
            0 => Some(None),
            1 => read(self).map(Some),
            _ => None,
        }
    }

    pub(crate) fn list<T>(
        &mut self,
        mut read: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let count = usize::try_from(self.number()?).ok()?;
        if count > self.0.len() {
            return None;
        }
        (0..count).map(|_| read(self)).collect()
    }

    fn strings(&mut self) -> Option<Vec<String>> {
        self.list(|p| p.text().map(str::to_owned))
    }

    pub(crate) fn entity(&mut self) -> Option<EntityId> {
        self.fixed().map(EntityId::from_bytes)
    }
}

pub(crate) fn kind_byte(kind: EntityType) -> u8 {
    match kind {
        EntityType::Task => 1,
        EntityType::Project => 2,
        EntityType::Identity => 3,
    }
}

pub(crate) fn entity_kind(byte: u8) -> Option<EntityType> {
    match byte {
        1 => Some(EntityType::Task),
        2 => Some(EntityType::Project),
        3 => Some(EntityType::Identity),
        _ => None,
    }
}

pub(crate) fn encode(row: &Row) -> Option<Vec<u8>> {
    let mut p = Pack::default();
    p.entity(row.id);
    p.fixed(&row.log_tree.into_bytes());
    p.byte(kind_byte(row.kind()));
    match &row.data {
        RowData::Task(t) => {
            p.entity(t.parent);
            p.text(t.kind.as_str());
            p.text(t.title.as_str());
            p.text(t.status.as_str());
            p.text(t.priority.as_str());
            p.optional(t.resolution.as_ref(), |p, value| p.text(value.as_str()));
            p.entity(t.assignee);
            p.entity(t.reporter);
            p.optional(t.legacy_keys.as_deref(), Pack::strings);
            p.number(t.created_at.millis());
            p.number(t.updated_at.millis());
            p.number(t.relations.len() as u64);
            for (relation, ids) in &t.relations {
                p.text(relation.as_str());
                p.number(ids.len() as u64);
                for &id in ids {
                    p.entity(id);
                }
            }
            p.number(t.conflicts.len() as u64);
            for conflict in &t.conflicts {
                pack_conflict(&mut p, conflict)?;
            }
        }
        RowData::Project(project) => {
            p.text(project.key.as_str());
            p.text(project.name.as_str());
            p.optional(project.description.as_ref(), |p, value| {
                p.text(value.as_str())
            });
            p.optional(project.when_to_read.as_ref(), |p, value| {
                p.text(value.as_str())
            });
            p.optional(project.status.as_ref(), |p, value| p.text(value.as_str()));
            p.number(project.created_at.millis());
            p.number(project.updated_at.millis());
        }
        RowData::Identity(identity) => {
            p.text(identity.name.as_str());
            p.optional(identity.email.as_ref(), |p, value| p.text(value.as_str()));
            p.strings(&identity.aliases);
        }
    }
    Some(p.0)
}

pub(crate) fn decode(schema: &Schema, bytes: &[u8]) -> Option<Row> {
    let mut p = Unpack(bytes);
    let id = p.entity()?;
    let log_tree = p.fixed()?.into();
    let data = match entity_kind(p.byte()?)? {
        EntityType::Task => RowData::Task(Box::new(TaskRow {
            parent: p.entity()?,
            kind: schema.stored_task_kind(p.text()?)?.clone(),
            title: p.text()?.parse().ok()?,
            status: schema.stored_task_status(p.text()?)?.clone(),
            priority: schema.stored_task_priority(p.text()?)?.clone(),
            resolution: p.optional(|p| schema.stored_task_resolution(p.text()?).cloned())?,
            assignee: p.entity()?,
            reporter: p.entity().filter(|id| fields::can_report_task(*id))?,
            legacy_keys: p.optional(|p| fields::stored_string_order(p.strings()?))?,
            created_at: Timestamp::try_from(p.number()?).ok()?,
            updated_at: Timestamp::try_from(p.number()?).ok()?,
            relations: read_relations(&mut p, schema)?,
            conflicts: p.list(unpack_conflict)?,
        })),
        EntityType::Project => RowData::Project(ProjectRow {
            key: p.text()?.parse().ok()?,
            name: p.text()?.parse().ok()?,
            description: p.optional(|p| p.text()?.parse().ok())?,
            when_to_read: p.optional(|p| p.text()?.parse().ok())?,
            status: p.optional(|p| schema.stored_project_status(p.text()?).cloned())?,
            created_at: Timestamp::try_from(p.number()?).ok()?,
            updated_at: Timestamp::try_from(p.number()?).ok()?,
        }),
        EntityType::Identity => RowData::Identity(Identity {
            name: p.text()?.parse().ok()?,
            email: p.optional(|p| p.text()?.parse().ok())?,
            aliases: p.strings()?,
        }),
    };
    p.0.is_empty().then_some(Row { id, log_tree, data })
}

fn pack_conflict(p: &mut Pack, conflict: &TaskConflict) -> Option<()> {
    p.fixed(conflict.id.as_bytes());
    p.number(conflict.base_rank.0);
    p.fixed(conflict.base_rank.1.as_bytes());
    match &conflict.values {
        ConflictValues::Field { name, values } => {
            p.byte(1);
            p.text(name.as_str());
            pack_values(p, values, |p, field| {
                match field {
                    None => p.byte(0),
                    Some(CheckedField::Value(value)) => {
                        p.byte(1);
                        p.text(&trail_jcs::canonical_text(value).ok()?);
                    }
                    Some(CheckedField::Identity(id)) => {
                        p.byte(2);
                        p.entity(*id);
                    }
                }
                Some(())
            })
        }
        ConflictValues::Body(values) => {
            p.byte(2);
            pack_values(p, values, |p, body| {
                p.text(body);
                Some(())
            })
        }
        ConflictValues::Parent(values) => {
            p.byte(3);
            pack_values(p, values, |p, &id| {
                p.entity(id);
                Some(())
            })
        }
    }
}

fn pack_values<T>(
    p: &mut Pack,
    values: &Values<T>,
    mut write: impl FnMut(&mut Pack, &T) -> Option<()>,
) -> Option<()> {
    write(p, &values.base)?;
    p.number(values.sides.side_count() as u64);
    for (key, value) in values.sides.entries() {
        p.optional(key.as_deref(), Pack::text);
        write(p, value)?;
    }
    Some(())
}

fn unpack_conflict(p: &mut Unpack<'_>) -> Option<TaskConflict> {
    let id = OpId::from_bytes(p.fixed()?);
    let base_rank = (p.number()?, OpId::from_bytes(p.fixed()?));
    let values = match p.byte()? {
        1 => {
            let name = p.text()?.parse().ok()?;
            let values = unpack_values(p, |p| match p.byte()? {
                0 => Some(None),
                1 => match trail_jcs::parse(p.text()?.as_bytes()).ok()? {
                    Value::Null => None,
                    value => Some(Some(CheckedField::Value(value))),
                },
                2 => Some(Some(CheckedField::Identity(p.entity()?))),
                _ => None,
            })?;
            ConflictValues::Field { name, values }
        }
        2 => ConflictValues::Body(unpack_values(p, |p| p.text().map(str::to_owned))?),
        3 => ConflictValues::Parent(unpack_values(p, Unpack::entity)?),
        _ => return None,
    };
    Some(OpenConflict {
        id,
        base_rank,
        values,
    })
}

fn unpack_values<'a, T>(
    p: &mut Unpack<'a>,
    mut read: impl FnMut(&mut Unpack<'a>) -> Option<T>,
) -> Option<Values<T>> {
    let base = read(p)?;
    let entries = p.list(|p| Some((p.optional(|p| p.text().map(str::to_owned))?, read(p)?)))?;
    if !entries.windows(2).all(|pair| pair[0].0 < pair[1].0) {
        return None;
    }
    let sides = CanonicalSides::from_map(entries.into_iter().collect())?;
    Some(Values { base, sides })
}

fn read_relations(
    p: &mut Unpack<'_>,
    schema: &Schema,
) -> Option<BTreeMap<RelationType, BTreeSet<EntityId>>> {
    let entries = p.list(|p| {
        let name = p.text()?;
        let relation = schema
            .relation_types()
            .iter()
            .find(|kind| kind.as_str() == name)?;
        let ids = p.list(Unpack::entity)?;
        if ids.is_empty() || !ids.windows(2).all(|pair| pair[0] < pair[1]) {
            return None;
        }
        Some((relation.clone(), ids.into_iter().collect::<BTreeSet<_>>()))
    })?;
    let count = entries.len();
    let relations: BTreeMap<RelationType, _> = entries.into_iter().collect();
    (relations.len() == count).then_some(relations)
}
