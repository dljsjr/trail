use std::collections::BTreeMap;

use trail_views::{TaskView, task_file};

use crate::Error;

const K1: f64 = 1.2;
const B: f64 = 0.75;

#[derive(Debug, Clone)]
pub struct Query(Vec<String>);

impl Query {
    pub fn text(input: &str) -> Self {
        Self(words(&input.to_lowercase()).map(str::to_owned).collect())
    }

    pub(crate) fn rank(&self, tasks: Vec<TaskView>) -> Result<Vec<TaskView>, Error> {
        if self.0.is_empty() || tasks.is_empty() {
            return Ok(Vec::new());
        }
        let count = tasks.len();
        let mut total_length = 0;
        let mut matches = Vec::new();
        let mut document_frequency: BTreeMap<&str, usize> =
            self.0.iter().map(|word| (word.as_str(), 0)).collect();
        for task in tasks {
            let text = task_file(&task)
                .write()
                .map_err(|source| Error::SearchText {
                    key: task.key.clone(),
                    source,
                })?;
            let text = text.to_lowercase();
            let mut term_frequency = BTreeMap::new();
            let mut length = 0;
            for word in words(&text) {
                length += 1;
                if let Some((&query_word, _)) = document_frequency.get_key_value(word) {
                    *term_frequency.entry(query_word).or_insert(0) += 1;
                }
            }
            total_length += length;
            for word in term_frequency.keys() {
                *document_frequency.entry(word).or_insert(0) += 1;
            }
            if !term_frequency.is_empty() {
                matches.push((task, length, term_frequency));
            }
        }
        let average_length = total_length as f64 / count as f64;
        let weights: Vec<_> = self
            .0
            .iter()
            .filter_map(|word| {
                let frequency = *document_frequency.get(word.as_str())? as f64;
                let weight = ((count as f64 - frequency + 0.5) / (frequency + 0.5)).ln_1p();
                Some((word.as_str(), weight))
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

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
}
