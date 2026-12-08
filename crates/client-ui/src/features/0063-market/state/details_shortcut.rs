use super::super::MarketPanel;
use super::{
    BookSource, CommandStatus, FeatureCommand, Query, Reply, apply_book, decode_reply, encode,
};

/// A Task Board shortcut owns the reply slot until its correlated reply drains.
/// Keep this in the mailbox so waiting, buffering and cancellation leave the panel intact.
#[derive(Debug, Default)]
pub struct OpenBook {
    pending: Option<Query>,
    discard: bool,
    ready: Option<Reply>,
}

impl OpenBook {
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.pending.is_some()
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.is_waiting() || self.ready.is_some()
    }

    pub fn request(&mut self, panel: &MarketPanel, definition: u32) -> Option<FeatureCommand> {
        if self.is_busy()
            || !panel.selected
            || panel.pending.is_some()
            || panel.details.pending.is_some()
        {
            return None;
        }
        let query = Query::Book {
            definition,
            page: 0,
        };
        let command = encode(&query)?;
        self.pending = Some(query);
        Some(command)
    }

    pub fn cancel(&mut self) {
        self.discard = self.is_waiting();
        self.ready = None;
    }

    /// Returns whether the shortcut consumed the reply, or its Task Board feedback.
    pub fn receive(
        &mut self,
        command: &FeatureCommand,
        status: CommandStatus,
        bytes: &[u8],
    ) -> Result<bool, &'static str> {
        let Some(expected) = &self.pending else {
            return Ok(false);
        };
        let wire = oteryn_client_runtime::market::market_details::decode_query(&command.payload);
        if wire.as_ref().ok() != Some(expected) {
            return Ok(false);
        }
        let expected = self.pending.take();
        if std::mem::take(&mut self.discard) {
            return Ok(true);
        }
        match (expected, decode_reply(status, bytes)?) {
            (
                Some(query),
                book @ Reply::Book {
                    definition, page, ..
                },
            ) if query == (Query::Book { definition, page }) => {
                self.ready = Some(book);
                Ok(true)
            }
            (_, Reply::Refused { code }) => Err(super::super::protocol::refusal(code)),
            _ => Err("Market query refused or mismatched"),
        }
    }

    pub fn finish(&mut self, panel: &mut MarketPanel, present: bool) -> bool {
        if !present {
            self.cancel();
            return false;
        }
        let Some(book) = self.ready.take() else {
            return false;
        };
        apply_book(panel, book, BookSource::Shortcut);
        panel.details.feedback = None;
        panel.open = true;
        true
    }
}
