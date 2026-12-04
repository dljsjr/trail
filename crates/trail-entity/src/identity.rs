use trail_one_line::OneLine;
use trail_schema::fields;

use crate::{
    Error,
    values::{Values, parsed, strings},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: OneLine,
    pub email: Option<OneLine>,
    pub aliases: Vec<String>,
}

pub(crate) fn build(values: Values) -> Result<Identity, Error> {
    Ok(Identity {
        name: values.required(&fields::NAME, parsed::<OneLine>)?,
        email: values.optional(&fields::EMAIL, parsed::<OneLine>)?,
        aliases: values
            .optional(&fields::ALIASES, strings)?
            .unwrap_or_default(),
    })
}
