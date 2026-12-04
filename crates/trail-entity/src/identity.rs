use trail_one_line::OneLine;
use trail_schema::fields;

use crate::{
    Error,
    values::{Values, parsed},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: OneLine,
    pub email: Option<OneLine>,
    pub aliases: Vec<String>,
}

pub(crate) fn build(values: Values) -> Result<Identity, Error> {
    let aliases = values.optional(&fields::ALIASES, |value| {
        let names = fields::aliases(value)?;
        Some(names.into_iter().map(str::to_owned).collect())
    })?;
    Ok(Identity {
        name: values.required(&fields::NAME, parsed::<OneLine>)?,
        email: values.optional(&fields::EMAIL, parsed::<OneLine>)?,
        aliases: aliases.unwrap_or_default(),
    })
}
