use trail_id::OpId;
use trail_jcs::{canonicalize, parse};

/// A 52-symbol id that is the same for the same `n`.
pub fn id(n: u8) -> String {
    OpId::of(&[n]).to_string()
}

pub fn nonce_text() -> String {
    trail_nonce::Nonce::generate().unwrap().to_string()
}

/// The members of an envelope as raw JSON, to change one at a time.
#[derive(Clone)]
pub struct Members(Vec<(&'static str, String)>);

impl Members {
    /// A valid `create` of a task, as in the storage spec's appendix A.1.
    pub fn task_create() -> Self {
        Members(vec![
            ("v", "1".to_owned()),
            ("type", r#""task""#.to_owned()),
            ("op", r#""create""#.to_owned()),
            (
                "payload",
                format!(
                    r#"{{"fields":{{"assignee":"{author}","priority":"MEDIUM","reporter":"{author}","status":"NOT STARTED","title":"Import progress indicator"}},"placement":{{"kind":"TASK","project":"{project}"}}}}"#,
                    author = id(1),
                    project = id(2)
                ),
            ),
            ("lamport", "1".to_owned()),
            ("nonce", format!(r#""{}""#, nonce_text())),
            ("ts", "1795824000000".to_owned()),
            ("author", format!(r#""{}""#, id(1))),
            ("source", r#""command""#.to_owned()),
        ])
    }

    pub fn set(mut self, name: &'static str, raw_json: impl Into<String>) -> Self {
        self.0.retain(|(n, _)| *n != name);
        self.0.push((name, raw_json.into()));
        self
    }

    pub fn without(mut self, name: &str) -> Self {
        self.0.retain(|(n, _)| *n != name);
        self
    }

    /// The members as one JSON text, in the order they were set.
    pub fn text(&self) -> String {
        let members: Vec<String> = self
            .0
            .iter()
            .map(|(name, raw)| format!(r#""{name}":{raw}"#))
            .collect();
        format!("{{{}}}", members.join(","))
    }

    /// The canonical bytes of the object that these members make.
    pub fn bytes(&self) -> Vec<u8> {
        canonicalize(&parse(self.text().as_bytes()).expect("a test record is valid JSON"))
            .expect("a test record is not too deep")
    }
}
