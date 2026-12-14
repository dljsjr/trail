//! Translates task citations in text without rewriting the surrounding Markdown.

use std::{borrow::Cow, iter, ops::Range};

use pulldown_cmark::{Event, Options, Parser, Tag};
use trail_id::EntityId;
use trail_keys::TaskRef;
use trail_payload::Part;
use trail_schema::fields;

#[derive(Clone, Copy)]
enum TextForm {
    Inline,
    Block,
}

/// The Markdown form of a stored task text part.
fn task_form(part: &Part) -> Option<TextForm> {
    match part {
        Part::Field(name) if *name == fields::TITLE => Some(TextForm::Inline),
        Part::Body => Some(TextForm::Block),
        _ => None,
    }
}

const TOKEN_PREFIX: &str = "<trail:task:";

pub fn store<'text, E>(
    part: &Part,
    text: &'text str,
    mut lookup: impl FnMut(&TaskRef) -> Result<Option<EntityId>, E>,
) -> Result<Cow<'text, str>, E> {
    rewrite(part, text, mentions(text), |reference| {
        Ok(lookup(&reference)?.map(|id| format!("{TOKEN_PREFIX}{id}>")))
    })
}

pub fn show<'text, E>(
    part: &Part,
    text: &'text str,
    key: impl FnMut(EntityId) -> Result<Option<String>, E>,
) -> Result<Cow<'text, str>, E> {
    rewrite(part, text, tokens(text), key)
}

fn rewrite<'text, T, E>(
    part: &Part,
    text: &'text str,
    candidates: impl Iterator<Item = (Range<usize>, T)>,
    mut replace: impl FnMut(T) -> Result<Option<String>, E>,
) -> Result<Cow<'text, str>, E> {
    let Some(form) = task_form(part) else {
        return Ok(Cow::Borrowed(text));
    };
    let mut candidates = candidates.peekable();
    if candidates.peek().is_none() {
        return Ok(Cow::Borrowed(text));
    }
    // A prefix keeps the block parser in a paragraph even if the title starts with a fence or indent.
    const TITLE_PREFIX: &str = "x ";
    let prefixed;
    let (source, offset) = match form {
        TextForm::Inline => {
            prefixed = format!("{TITLE_PREFIX}{text}");
            (prefixed.as_str(), TITLE_PREFIX.len())
        }
        TextForm::Block => (text, 0),
    };
    let mut code = code_ranges(source)
        .map(|range| range.start.saturating_sub(offset)..range.end.saturating_sub(offset))
        .peekable();
    let mut output = None;
    let mut cursor = 0;
    for (range, item) in candidates {
        while code.peek().is_some_and(|code| code.end <= range.start) {
            code.next();
        }
        if code.peek().is_some_and(|code| code.start < range.end) {
            continue;
        }
        let Some(replacement) = replace(item)? else {
            continue;
        };
        let buffer = output.get_or_insert_with(|| String::with_capacity(text.len()));
        buffer.push_str(&text[cursor..range.start]);
        buffer.push_str(&replacement);
        cursor = range.end;
    }
    Ok(match output {
        Some(mut buffer) => {
            buffer.push_str(&text[cursor..]);
            Cow::Owned(buffer)
        }
        None => Cow::Borrowed(text),
    })
}

fn tokens(text: &str) -> impl Iterator<Item = (Range<usize>, EntityId)> + '_ {
    text.match_indices(TOKEN_PREFIX)
        .filter_map(|(start, prefix)| {
            let id_start = start + prefix.len();
            let suffix = &text[id_start..];
            let (length, close) = suffix
                .match_indices(|ch: char| !ch.is_ascii_alphanumeric())
                .next()?;
            if close != ">" {
                return None;
            }
            let id = suffix[..length].parse().ok()?;
            Some((start..id_start + length + close.len(), id))
        })
}

fn code_ranges(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    Parser::new_ext(text, Options::empty())
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => Some(range),
            _ => None,
        })
}

fn mentions(text: &str) -> impl Iterator<Item = (Range<usize>, TaskRef)> + '_ {
    text.match_indices(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        .chain(iter::once((text.len(), "")))
        .scan(0, |start, (end, separator)| {
            let range = *start..end;
            *start = end + separator.len();
            Some(range)
        })
        .filter_map(|range| {
            let word = &text[range.clone()];
            if !word.contains('-') {
                return None;
            }
            Some((range, word.parse().ok()?))
        })
}
