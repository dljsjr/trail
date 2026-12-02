use trail_jcs::Value;
use trail_page::{Entry, Page};
use trail_payload::{Assignment, FieldName, InvalidFieldName};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum HeldReason {
    #[error("Field `{0}` was removed; set it to `null` to clear it")]
    MissingField(String),
    #[error("`{0}` is set by Trail and can't be changed in the file")]
    Timestamp(&'static str),
    #[error(transparent)]
    FieldName(#[from] InvalidFieldName),
}

pub fn compare(edited: &Page, base: &Page, tip: &Page) -> Result<Vec<Assignment>, HeldReason> {
    for key in ["created_at", "updated_at"] {
        let current = edited.frontmatter.get(key);
        if current.is_none()
            || changed(current, base.frontmatter.get(key), tip.frontmatter.get(key))
        {
            return Err(HeldReason::Timestamp(key));
        }
    }
    for (name, entry) in base.frontmatter.iter() {
        let key = name.as_str();
        if edited.frontmatter.get(key).is_none()
            && matches!(entry, Entry::Value(_))
            && key.parse::<FieldName>().is_ok()
        {
            return Err(HeldReason::MissingField(key.to_owned()));
        }
    }

    let mut edits = Vec::new();
    for (name, entry) in edited.frontmatter.iter() {
        let Entry::Value(value) = entry else { continue };
        let key = name.as_str();
        if changed(value, value_at(base, key), value_at(tip, key)) {
            edits.push(Assignment::Field {
                field: key.parse()?,
                value: value.clone(),
            });
        }
    }
    if changed(&edited.body, &base.body, &tip.body) {
        edits.push(Assignment::Body(edited.body.clone()));
    }
    Ok(edits)
}

fn value_at<'a>(page: &'a Page, key: &str) -> &'a Value {
    match page.frontmatter.get(key) {
        Some(Entry::Value(value)) => value,
        _ => &Value::Null,
    }
}

fn changed<T: PartialEq>(edited: T, base: T, tip: T) -> bool {
    edited != base && edited != tip
}
