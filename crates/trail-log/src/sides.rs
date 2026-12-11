use std::{cmp::Ordering, collections::BTreeMap};

/// An ordered list of conflict sides. There must be at least two.
#[derive(Debug, Clone, PartialEq)]
pub struct Sides<T> {
    pub first: T,
    pub second: T,
    pub rest: Vec<T>,
}

impl<T> Sides<T> {
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        [&self.first, &self.second].into_iter().chain(&self.rest)
    }

    pub fn map_ref<U>(&self, mut map: impl FnMut(&T) -> U) -> Sides<U> {
        Sides {
            first: map(&self.first),
            second: map(&self.second),
            rest: self.rest.iter().map(map).collect(),
        }
    }

    pub fn map<U>(self, mut map: impl FnMut(T) -> U) -> Sides<U> {
        Sides {
            first: map(self.first),
            second: map(self.second),
            rest: self.rest.into_iter().map(map).collect(),
        }
    }

    pub fn try_map<U, E>(self, mut map: impl FnMut(T) -> Result<U, E>) -> Result<Sides<U>, E> {
        Ok(Sides {
            first: map(self.first)?,
            second: map(self.second)?,
            rest: self.rest.into_iter().map(map).collect::<Result<_, _>>()?,
        })
    }
}

type Key = Option<String>;
type Entry<T> = (Key, T);

/// Distinct sides, held in canonical order even when two observations are united.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonicalSides<T> {
    least: [Entry<T>; 2],
    more: BTreeMap<Key, T>,
}

impl<T> CanonicalSides<T> {
    pub fn from_map(mut sides: BTreeMap<Key, T>) -> Option<Self> {
        Some(Self {
            least: [sides.pop_first()?, sides.pop_first()?],
            more: sides,
        })
    }

    pub fn extend(&mut self, other: &Self)
    where
        T: Clone,
    {
        for (key, value) in other.entries() {
            self.insert((key.clone(), value.clone()));
        }
    }

    fn insert(&mut self, mut entry: Entry<T>) {
        for least in &mut self.least {
            match entry.0.cmp(&least.0) {
                Ordering::Less => std::mem::swap(least, &mut entry),
                Ordering::Equal => {
                    least.1 = entry.1;
                    return;
                }
                Ordering::Greater => {}
            }
        }
        self.more.insert(entry.0, entry.1);
    }

    /// Maps values without changing the known distinct, ordered keys.
    pub fn map_ref<U>(&self, mut map: impl FnMut(&Key, &T) -> U) -> CanonicalSides<U> {
        CanonicalSides {
            least: self
                .least
                .each_ref()
                .map(|(key, value)| (key.clone(), map(key, value))),
            more: self
                .more
                .iter()
                .map(|(key, value)| (key.clone(), map(key, value)))
                .collect(),
        }
    }

    pub fn into_values(self) -> Sides<T> {
        let [(_, first), (_, second)] = self.least;
        Sides {
            first,
            second,
            rest: self.more.into_values().collect(),
        }
    }

    pub fn side_count(&self) -> usize {
        self.least.len() + self.more.len()
    }

    pub fn entries(&self) -> impl Iterator<Item = (&Key, &T)> {
        self.least
            .iter()
            .map(|(key, value)| (key, value))
            .chain(&self.more)
    }
}
