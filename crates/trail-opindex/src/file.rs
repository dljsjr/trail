//! The index file: records in blocks, each closed by a hash of its lines, so
//! that a torn append is damage and never half of what it held.

use std::{
    fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

use trail_id::OpId;
use trail_object_id::ObjectId;

// A version 1 index may describe the local replacement view of these IDs.
const HEADER: &str = "trail-opindex 2\n";
const NAME: &str = "opindex";

pub(crate) enum Entry {
    Commit {
        id: ObjectId,
        parents: Vec<ObjectId>,
    },
    Introduced {
        operation: OpId,
        commit: ObjectId,
    },
    Tip(ObjectId),
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't save Trail's local history index: {path}")]
pub struct SaveError {
    path: PathBuf,
    #[source]
    source: Box<dyn std::error::Error + Send + Sync>,
}

pub(crate) struct File {
    directory: PathBuf,
    report: Box<dyn Fn(&SaveError)>,
    /// Set once the file couldn't be saved: the index goes on without it, and
    /// says so once.
    failed: bool,
}

impl File {
    pub fn new(directory: PathBuf, report: impl Fn(&SaveError) + 'static) -> Self {
        Self {
            directory,
            report: Box::new(report),
            failed: false,
        }
    }

    /// The records that the file holds, none if there is no file, or `None` if
    /// the file can't be read as an index of this format.
    pub fn read(&self) -> Option<Vec<Entry>> {
        match fs::read_to_string(self.directory.join(NAME)) {
            Ok(text) => parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Vec::new()),
            Err(_) => None,
        }
    }

    /// Adds a block of `entries`, without reading what the file holds.
    pub fn append(&mut self, entries: &[Entry]) {
        self.save(|directory| {
            fs::create_dir_all(directory)?;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join(NAME))?;
            let mut bytes = String::new();
            if file.metadata()?.len() == 0 {
                bytes.push_str(HEADER);
            }
            bytes.push_str(&block(entries));
            Ok(file.write_all(bytes.as_bytes())?)
        });
    }

    /// Replaces the file with one block of `entries`.
    pub fn replace(&mut self, entries: &[Entry]) {
        self.save(|directory| {
            let bytes = format!("{HEADER}{}", block(entries));
            Ok(trail_atomic_write::write(
                directory,
                NAME,
                bytes.as_bytes(),
            )?)
        });
    }

    fn save(
        &mut self,
        write: impl FnOnce(&Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    ) {
        if self.failed {
            return;
        }
        if let Err(source) = write(&self.directory) {
            self.failed = true;
            (self.report)(&SaveError {
                path: self.directory.join(NAME),
                source,
            });
        }
    }
}

fn block(entries: &[Entry]) -> String {
    let mut lines = String::new();
    for entry in entries {
        match entry {
            Entry::Commit { id, parents } => {
                lines.push_str(&format!("C {id}"));
                for parent in parents {
                    lines.push_str(&format!(" {parent}"));
                }
                lines.push('\n');
            }
            Entry::Introduced { operation, commit } => {
                lines.push_str(&format!("I {operation} {commit}\n"));
            }
            Entry::Tip(commit) => {
                lines.push_str(&format!("T {commit}\n"));
            }
        }
    }
    let end = end_of(&lines);
    lines.push_str(&end);
    lines
}

/// The line that closes a block of `lines`.
fn end_of(lines: &str) -> String {
    format!("E {}\n", blake3::hash(lines.as_bytes()).to_hex())
}

/// The records of every block, if each block is whole.
fn parse(text: &str) -> Option<Vec<Entry>> {
    let text = text.strip_prefix(HEADER)?;
    let mut entries = Vec::new();
    let mut start = 0;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        if line.starts_with("E ") {
            if line != end_of(&text[start..at]) {
                return None;
            }
            start = next;
        } else {
            entries.push(entry(line.strip_suffix('\n')?)?);
        }
        at = next;
    }
    (start == text.len()).then_some(entries)
}

fn entry(line: &str) -> Option<Entry> {
    let (kind, fields) = line.split_once(' ')?;
    match kind {
        "C" => {
            let (id, parents) = match fields.split_once(' ') {
                Some((id, parents)) => (
                    id,
                    parents
                        .split(' ')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?,
                ),
                None => (fields, Vec::new()),
            };
            Some(Entry::Commit {
                id: id.parse().ok()?,
                parents,
            })
        }
        "I" => {
            let (operation, commit) = fields.split_once(' ')?;
            Some(Entry::Introduced {
                operation: operation.parse().ok()?,
                commit: commit.parse().ok()?,
            })
        }
        "T" => Some(Entry::Tip(fields.parse().ok()?)),
        _ => None,
    }
}
