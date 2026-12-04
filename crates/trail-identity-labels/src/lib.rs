//! How a reference to an identity is spelled (storage spec 13.4): one rule
//! reads a spelling, and a writer only writes what that rule gives back.

use std::iter;

use trail_id::EntityId;
use trail_keys::MIN_KEY_LENGTH;

/// What an identity can be called.
pub struct IdentityNames<'a> {
    pub id: EntityId,
    pub name: Option<&'a str>,
    pub aliases: Vec<&'a str>,
}

/// The identities that a spelling can refer to.
pub struct Identities<'a> {
    known: Vec<IdentityNames<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Unresolved {
    Unknown,
    UnknownId(EntityId),
    Ambiguous(Vec<EntityId>),
}

impl<'a> Identities<'a> {
    pub fn new(known: Vec<IdentityNames<'a>>) -> Self {
        Self { known }
    }

    /// A full ID names only itself, even if another identity uses it as a name.
    pub fn resolve(&self, spelling: &str) -> Result<EntityId, Unresolved> {
        if let Ok(id) = spelling.parse() {
            return self
                .known
                .iter()
                .any(|identity| identity.id == id)
                .then_some(id)
                .ok_or(Unresolved::UnknownId(id));
        }
        let mut called: Vec<_> = self
            .known
            .iter()
            .filter(|identity| identity.is_called(spelling))
            .map(|identity| identity.id)
            .collect();
        match called.as_slice() {
            [] => Err(Unresolved::Unknown),
            [id] => Ok(*id),
            _ => {
                called.sort_unstable();
                Err(Unresolved::Ambiguous(called))
            }
        }
    }

    pub fn labels(&self) -> impl Iterator<Item = (EntityId, String)> + '_ {
        self.known
            .iter()
            .filter_map(|identity| Some((identity.id, self.label(identity.id)?)))
    }

    /// How a writer spells a reference to `id`: the first of its name and its
    /// name with an id prefix, shortest first, that [`Self::resolve`] gives
    /// back as `id`. `None` if neither does, so that only the full id will.
    pub fn label(&self, id: EntityId) -> Option<String> {
        let name = self.known.iter().find(|identity| identity.id == id)?.name?;
        let encoded = id.to_string();
        let prefixed = (MIN_KEY_LENGTH..=encoded.len())
            .map(|length| format!("{name} ({})", &encoded[..length]));
        iter::once(name.to_owned())
            .chain(prefixed)
            .find(|label| self.resolve(label) == Ok(id))
    }
}

impl IdentityNames<'_> {
    /// Whether `spelling` is this identity's name, one of its aliases, or its
    /// name followed by a prefix of its id, as in `Sam (k3x9)`.
    fn is_called(&self, spelling: &str) -> bool {
        self.name == Some(spelling)
            || self.aliases.contains(&spelling)
            || spelling
                .strip_suffix(')')
                .and_then(|text| text.rsplit_once(" ("))
                .is_some_and(|(name, prefix)| {
                    !prefix.is_empty()
                        && self.name == Some(name)
                        && self.id.to_string().starts_with(prefix)
                })
    }
}
