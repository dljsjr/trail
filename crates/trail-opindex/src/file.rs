//! The index file: records in blocks, each closed by a hash of its lines, so
//! that a torn append is damage and never half of what it held.

use std::{
    fmt::{Display, Write as _},
    fs, io,
    io::Write as _,
    path::PathBuf,
    str::FromStr,
};

use trail_id::OpId;
use trail_op::EntityType;

const HEADER: &str = "trail-opindex 1\n";

/// One record of the index (SDD 7.3).
pub(crate) enum Entry<I> {
    Commit { id: I, parents: Vec<I> },
    Introduced { operation: OpId, commit: I },
    Tip { ty: EntityType, commit: I },
}

#[derive(Debug, thiserror::Error)]
#[error("Couldn't save Trail's local history index: {path}.")]
pub struct SaveError {
    path: PathBuf,
    #[source]
    source: Box<dyn std::error::Error + Send + Sync>,
}

pub(crate) struct File {
    path: PathBuf,
    report: Box<dyn Fn(&SaveError)>,
    /// Set once the file couldn't be saved: the index goes on without it, and
    /// says so once (SDD 7).
    failed: bool,
}

impl File {
    pub fn new(path: PathBuf, report: impl Fn(&SaveError) + 'static) -> Self {
        Self {
            path,
            report: Box::new(report),
            failed: false,
        }
    }

    /// The blocks that the file holds, none if there is no file, or `None` if
    /// the file can't be read as an index of this format.
    pub fn read<I: FromStr>(&self) -> Option<Vec<Vec<Entry<I>>>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => parse(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Vec::new()),
            Err(_) => None,
        }
    }

    /// Adds a block of `entries`, without reading what the file holds.
    pub fn append<I: Display>(&mut self, entries: &[Entry<I>]) {
        self.save(|path| {
            if let Some(directory) = path.parent() {
                fs::create_dir_all(directory)?;
            }
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?;
            let mut bytes = String::new();
            if file.metadata()?.len() == 0 {
                bytes.push_str(HEADER);
            }
            bytes.push_str(&block(entries));
            Ok(file.write_all(bytes.as_bytes())?)
        });
    }

    /// Replaces the file with one block of `entries`.
    pub fn replace<I: Display>(&mut self, entries: &[Entry<I>]) {
        self.save(|path| {
            let bytes = format!("{HEADER}{}", block(entries));
            Ok(trail_atomic_write::write(path, bytes.as_bytes())?)
        });
    }

    fn save(
        &mut self,
        write: impl FnOnce(&PathBuf) -> Result<(), Box<dyn std::error::Error + Send + Sync>>,
    ) {
        if self.failed {
            return;
        }
        if let Err(source) = write(&self.path) {
            self.failed = true;
            (self.report)(&SaveError {
                path: self.path.clone(),
                source,
            });
        }
    }
}

fn block<I: Display>(entries: &[Entry<I>]) -> String {
    let mut lines = String::new();
    for entry in entries {
        match entry {
            Entry::Commit { id, parents } => {
                write!(lines, "C {id}").expect("writing to a string");
                for parent in parents {
                    write!(lines, " {parent}").expect("writing to a string");
                }
                lines.push('\n');
            }
            Entry::Introduced { operation, commit } => {
                writeln!(lines, "I {operation} {commit}").expect("writing to a string");
            }
            Entry::Tip { ty, commit } => {
                writeln!(lines, "T {} {commit}", ty.as_str()).expect("writing to a string");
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

fn parse<I: FromStr>(text: &str) -> Option<Vec<Vec<Entry<I>>>> {
    let mut blocks = Vec::new();
    let mut entries = Vec::new();
    let mut lines = String::new();
    for line in text.strip_prefix(HEADER)?.split_inclusive('\n') {
        if line.starts_with("E ") {
            if line != end_of(&lines) {
                return None;
            }
            lines.clear();
            blocks.push(std::mem::take(&mut entries));
        } else {
            entries.push(entry(line.strip_suffix('\n')?)?);
            lines.push_str(line);
        }
    }
    lines.is_empty().then_some(blocks)
}

fn entry<I: FromStr>(line: &str) -> Option<Entry<I>> {
    let mut words = line.split(' ');
    let kind = words.next()?;
    let first = words.next()?;
    let entry = match kind {
        "C" => Entry::Commit {
            id: first.parse().ok()?,
            parents: words
                .by_ref()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?,
        },
        "I" => Entry::Introduced {
            operation: first.parse().ok()?,
            commit: words.next()?.parse().ok()?,
        },
        "T" => Entry::Tip {
            ty: EntityType::from_name(first)?,
            commit: words.next()?.parse().ok()?,
        },
        _ => return None,
    };
    words.next().is_none().then_some(entry)
}
