//! How a reference to an identity is spelled: one rule reads a spelling, and a
//! writer only writes what that rule gives back.

use std::{borrow::Cow, collections::BTreeMap};

use trail_id::EntityId;
use trail_keys::{MIN_KEY_LENGTH, label_or_id};

/// What an identity can be called.
pub struct IdentityNames<'a> {
    pub name: &'a str,
    pub aliases: Vec<&'a str>,
}

/// The identities that a spelling can refer to. When collected, a later row
/// for the same ID replaces the earlier row.
pub struct Identities<'a> {
    known: BTreeMap<EntityId, NamedIdentity<'a>>,
}

struct NamedIdentity<'a> {
    encoded: String,
    name: Cow<'a, str>,
    aliases: Vec<Cow<'a, str>>,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LookupRefusal {
    #[error("No identity matches `{}`", .0.escape_debug())]
    UnknownName(String),
    #[error("No identity has the ID {0}")]
    UnknownId(EntityId),
    #[error("More than one identity matches `{}`", .name.escape_debug())]
    Ambiguous {
        name: String,
        candidates: Vec<Candidate>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Candidate {
    pub id: EntityId,
    pub label: String,
}

impl<'a> FromIterator<(EntityId, IdentityNames<'a>)> for Identities<'a> {
    fn from_iter<T: IntoIterator<Item = (EntityId, IdentityNames<'a>)>>(rows: T) -> Self {
        let known = rows
            .into_iter()
            .map(|(id, names)| {
                let encoded = id.to_string();
                (
                    id,
                    NamedIdentity {
                        encoded,
                        name: Cow::Borrowed(names.name),
                        aliases: names.aliases.into_iter().map(Cow::Borrowed).collect(),
                    },
                )
            })
            .collect();
        Self { known }
    }
}

impl Identities<'_> {
    pub fn into_owned(self) -> Identities<'static> {
        let known = self
            .known
            .into_iter()
            .map(|(id, row)| {
                (
                    id,
                    NamedIdentity {
                        encoded: row.encoded,
                        name: Cow::Owned(row.name.into_owned()),
                        aliases: row
                            .aliases
                            .into_iter()
                            .map(|alias| Cow::Owned(alias.into_owned()))
                            .collect(),
                    },
                )
            })
            .collect();
        Identities { known }
    }

    /// A full ID names only itself, even if another identity uses it as a name.
    pub fn resolve(&self, spelling: &str) -> Result<EntityId, LookupRefusal> {
        let query = match Lookup::parse(spelling) {
            Lookup::Id(id) => {
                return self
                    .known
                    .contains_key(&id)
                    .then_some(id)
                    .ok_or(LookupRefusal::UnknownId(id));
            }
            Lookup::Name(query) => query,
        };
        let mut matches = self.called(query);
        match (matches.next(), matches.next()) {
            (None, _) => Err(LookupRefusal::UnknownName(spelling.to_owned())),
            (Some(id), None) => Ok(id),
            (Some(first), Some(second)) => Err(LookupRefusal::Ambiguous {
                name: spelling.to_owned(),
                candidates: [first, second]
                    .into_iter()
                    .chain(matches)
                    .map(|id| Candidate {
                        id,
                        label: label_or_id(id, self.label(id)),
                    })
                    .collect(),
            }),
        }
    }

    pub fn labels(&self) -> impl Iterator<Item = (EntityId, String)> + '_ {
        self.known
            .iter()
            .filter_map(|(&id, row)| self.label_for(id, row).map(|label| (id, label)))
    }

    /// How a writer spells a reference to `id`: the first of its name and its
    /// name with an id prefix, shortest first, that [`Self::resolve`] gives
    /// back as `id`. `None` if neither does, so that only the full id will.
    pub fn label(&self, id: EntityId) -> Option<String> {
        self.label_for(id, self.known.get(&id)?)
    }

    fn label_for(&self, id: EntityId, row: &NamedIdentity<'_>) -> Option<String> {
        let name = row.name.as_ref();
        if self.calls_only(name, id) {
            return Some(name.to_owned());
        }
        (MIN_KEY_LENGTH..=row.encoded.len())
            .map(|length| format!("{name} ({})", &row.encoded[..length]))
            .find(|label| self.calls_only(label, id))
    }

    fn calls_only(&self, spelling: &str, id: EntityId) -> bool {
        match Lookup::parse(spelling) {
            Lookup::Id(exact) => exact == id,
            Lookup::Name(query) => {
                let mut matches = self.called(query);
                matches.next() == Some(id) && matches.next().is_none()
            }
        }
    }

    fn called(&self, query: NameLookup<'_>) -> impl Iterator<Item = EntityId> {
        self.known
            .iter()
            .filter_map(move |(&id, row)| query.matches(row).then_some(id))
    }
}

enum Lookup<'a> {
    Id(EntityId),
    Name(NameLookup<'a>),
}

impl<'a> Lookup<'a> {
    fn parse(literal: &'a str) -> Self {
        if let Ok(id) = literal.parse() {
            return Self::Id(id);
        }
        let qualified = literal
            .strip_suffix(')')
            .and_then(|text| text.rsplit_once(" ("))
            .filter(|(_, prefix)| !prefix.is_empty());
        Self::Name(NameLookup { literal, qualified })
    }
}

struct NameLookup<'a> {
    literal: &'a str,
    qualified: Option<(&'a str, &'a str)>,
}

impl NameLookup<'_> {
    fn matches(&self, row: &NamedIdentity<'_>) -> bool {
        row.name == self.literal
            || row
                .aliases
                .iter()
                .any(|alias| alias.as_ref() == self.literal)
            || self
                .qualified
                .is_some_and(|(name, prefix)| row.name == name && row.encoded.starts_with(prefix))
    }
}
