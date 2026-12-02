pub(crate) struct Lines<'a> {
    pub remaining: &'a str,
    number: usize,
}

pub(crate) struct Line<'a> {
    pub text: &'a str,
    pub from_here: &'a str,
    pub number: usize,
}

impl<'a> Lines<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            remaining: text,
            number: 0,
        }
    }
}

impl<'a> Iterator for Lines<'a> {
    type Item = Line<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let from_here = self.remaining;
        if from_here.is_empty() {
            return None;
        }
        let (text, remaining) = match from_here.split_once('\n') {
            Some((line, rest)) => (line.strip_suffix('\r').unwrap_or(line), rest),
            None => (from_here, ""),
        };
        self.remaining = remaining;
        self.number += 1;
        Some(Line {
            text,
            from_here,
            number: self.number,
        })
    }
}
