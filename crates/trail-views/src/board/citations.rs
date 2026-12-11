use std::borrow::Cow;

use trail_payload::Part;

use super::PinnedBoard;
use crate::{Error, render::show_task_part};

impl PinnedBoard<'_> {
    pub fn show_citations<'text>(
        &self,
        part: &Part,
        text: &'text str,
    ) -> Result<Cow<'text, str>, Error> {
        show_task_part(part, text, |id| self.task_key(id))
    }
}
