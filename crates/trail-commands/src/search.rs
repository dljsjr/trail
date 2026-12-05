use std::collections::BTreeMap;

use regex::{Regex, RegexBuilder};
use trail_views::{TaskView, task_file};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::{Error, task::sort_oldest_first};

const K1: f64 = 1.2;
const B: f64 = 0.75;

#[derive(Debug, Clone)]
pub struct Query(Pattern);

#[derive(Debug, Clone)]
enum Pattern {
    Text(Vec<String>),
    Regex(Regex),
}

struct Term<'a> {
    word: &'a str,
    query_count: usize,
    document_count: usize,
}

impl Query {
    pub fn text(input: &str) -> Self {
        Self(Pattern::Text(
            words(&normalize(input)).map(str::to_owned).collect(),
        ))
    }

    pub fn regex(input: &str) -> Result<Self, regex::Error> {
        let regex = RegexBuilder::new(input).case_insensitive(true).build()?;
        Ok(Self(Pattern::Regex(regex)))
    }

    pub(crate) fn select(&self, tasks: Vec<TaskView>) -> Result<Vec<TaskView>, Error> {
        match &self.0 {
            Pattern::Text(query) => Self::rank(query, tasks),
            Pattern::Regex(regex) => match_regex(regex, tasks),
        }
    }

    fn rank(query: &[String], tasks: Vec<TaskView>) -> Result<Vec<TaskView>, Error> {
        if query.is_empty() || tasks.is_empty() {
            return Ok(Vec::new());
        }
        let count = tasks.len();
        let mut total_length = 0;
        let mut matches = Vec::new();
        let mut terms = BTreeMap::new();
        for word in query {
            terms
                .entry(word.as_str())
                .or_insert(Term {
                    word,
                    query_count: 0,
                    document_count: 0,
                })
                .query_count += 1;
        }
        for task in tasks {
            let text = normalize(&task_text(&task)?);
            let mut term_frequency = BTreeMap::new();
            let mut length = 0;
            for word in words(&text) {
                length += 1;
                if let Some(term) = terms.get_mut(word) {
                    let count = term_frequency.entry(term.word).or_insert(0);
                    if *count == 0 {
                        term.document_count += 1;
                    }
                    *count += 1;
                }
            }
            total_length += length;
            if !term_frequency.is_empty() {
                matches.push((task, length, term_frequency));
            }
        }
        let average_length = total_length as f64 / count as f64;
        let weights: Vec<_> = terms
            .into_values()
            .map(|term| {
                let frequency = term.document_count as f64;
                let idf = ((count as f64 - frequency + 0.5) / (frequency + 0.5)).ln_1p();
                (term.word, idf * term.query_count as f64)
            })
            .collect();
        let mut scored: Vec<_> = matches
            .into_iter()
            .map(|(task, length, frequency)| {
                let norm = K1 * (1.0 - B + B * length as f64 / average_length);
                let score: f64 = weights
                    .iter()
                    .filter_map(|(word, weight)| {
                        let term = *frequency.get(word)? as f64;
                        Some(weight * term * (K1 + 1.0) / (term + norm))
                    })
                    .sum();
                (task, score)
            })
            .collect();
        scored
            .sort_by(|(left, a), (right, b)| b.total_cmp(a).then_with(|| left.key.cmp(&right.key)));
        Ok(scored.into_iter().map(|(task, _)| task).collect())
    }
}

fn match_regex(regex: &Regex, tasks: Vec<TaskView>) -> Result<Vec<TaskView>, Error> {
    let mut matches = Vec::new();
    for task in tasks {
        if regex.is_match(&task_text(&task)?) {
            matches.push(task);
        }
    }
    sort_oldest_first(&mut matches);
    Ok(matches)
}

fn task_text(task: &TaskView) -> Result<String, Error> {
    task_file(task).write().map_err(|source| Error::SearchText {
        key: task.key.clone(),
        source,
    })
}

fn normalize(text: &str) -> String {
    text.to_lowercase().nfc().collect()
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && !is_combining_mark(c) && !"_@./~-".contains(c))
        .map(|word| word.trim_end_matches('.'))
        .filter(|word| word.chars().any(char::is_alphanumeric))
}
