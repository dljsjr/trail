use std::borrow::Cow;

use trail_citation::show;
use trail_payload::Part;

use super::PinnedBoard;
use crate::Error;

impl PinnedBoard<'_> {
    pub fn show_citations<'text>(
        &self,
        part: &Part,
        text: &'text str,
    ) -> Result<Cow<'text, str>, Error> {
        show(part, text, |id| self.task_key(id))
    }
}
