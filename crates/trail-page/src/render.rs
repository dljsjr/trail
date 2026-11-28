use trail_jcs::Value;

use crate::{Entry, Error, Frontmatter, Key, scalar, time};

/// What a task's page shows. The caller replaces tokens (storage spec 6.4),
/// writes references as display keys or ids, and writes identities as labels
/// that resolve to them (13.4).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskPage {
    pub title: String,
    pub project: String,
    pub kind: String,
    pub parent: Option<String>,
    pub fields: Vec<(Key, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub relations: Vec<(Key, Vec<String>)>,
    pub body: String,
}

impl TaskPage {
    pub fn render(&self) -> Result<String, Error> {
        let string = |text: &String| Entry::Value(Value::String(text.clone()));
        let mut entries = vec![
            (Key::fixed("title"), string(&self.title)),
            (Key::fixed("project"), string(&self.project)),
            (Key::fixed("kind"), string(&self.kind)),
        ];
        if let Some(parent) = &self.parent {
            entries.push((Key::fixed("parent"), string(parent)));
        }
        entries.extend(sorted_fields(&self.fields));
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        let mut relations: Vec<_> = self
            .relations
            .iter()
            .filter(|(_, peers)| !peers.is_empty())
            .map(|(key, peers)| {
                let mut peers = peers.clone();
                peers.sort();
                (key.clone(), Entry::List(peers))
            })
            .collect();
        relations.sort_by(|(a, _), (b, _)| a.cmp(b));
        entries.extend(relations);
        write_page(&Frontmatter::new(entries)?, &self.body)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectPage {
    pub fields: Vec<(Key, Value)>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub body: String,
}

impl ProjectPage {
    pub fn render(&self) -> Result<String, Error> {
        let mut entries = sorted_fields(&self.fields);
        entries.extend(times(self.created_at_ms, self.updated_at_ms));
        write_page(&Frontmatter::new(entries)?, &self.body)
    }
}

fn sorted_fields(fields: &[(Key, Value)]) -> Vec<(Key, Entry)> {
    let mut fields: Vec<_> = fields
        .iter()
        .map(|(key, value)| (key.clone(), Entry::Value(value.clone())))
        .collect();
    fields.sort_by(|(a, _), (b, _)| a.cmp(b));
    fields
}

fn times(created_at_ms: u64, updated_at_ms: u64) -> [(Key, Entry); 2] {
    let time = |ms| Entry::Value(Value::String(time::utc(ms)));
    [
        (Key::fixed("created_at"), time(created_at_ms)),
        (Key::fixed("updated_at"), time(updated_at_ms)),
    ]
}

fn write_page(frontmatter: &Frontmatter, body: &str) -> Result<String, Error> {
    let mut page = String::from("---\n");
    for (key, entry) in frontmatter.iter() {
        match entry {
            Entry::Value(value) => {
                let text = scalar::write_value(value).map_err(|source| Error::UnwritableValue {
                    key: key.to_string(),
                    source,
                })?;
                page.push_str(&format!("{key}: {text}\n"));
            }
            Entry::List(items) => {
                page.push_str(&format!("{key}:\n"));
                for item in items {
                    page.push_str(&format!("  - {}\n", scalar::write_string(item)));
                }
            }
        }
    }
    page.push_str("---\n");
    if !body.is_empty() {
        page.push_str(&format!("\n{body}\n"));
    }
    Ok(page)
}
