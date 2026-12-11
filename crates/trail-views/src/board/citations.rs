use std::borrow::Cow;

use trail_citation::{TextForm, show};

use super::PinnedBoard;
use crate::Error;

impl PinnedBoard<'_> {
    pub fn show_citations<'text>(
        &self,
        form: TextForm,
        text: &'text str,
    ) -> Result<Cow<'text, str>, Error> {
        show(form, text, |id| self.task_key(id))
    }
}
