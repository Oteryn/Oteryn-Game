use super::{DromeReply, Intent};
use oteryn_client_runtime::arena::{ArenaChallenge, ArenaResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArenaPanel {
    pub selected: bool,
    pub open: bool,
    pub pending: Option<Intent>,
    /// The pending request is the automatic Drome status poll, not a click.
    pub polling: bool,
    /// The clicks made during an automatic poll, sent one by one once the poll is answered.
    pub queued: std::collections::VecDeque<Intent>,
    pub challenges: Vec<ArenaChallenge>,
    pub result: Option<ArenaResult>,
    pub drome: Option<DromeReply>,
    pub hazards: oteryn_client_runtime::arena::DromeHazards,
    pub hazards_received_at: Option<std::time::Instant>,
    pub refreshed_at: Option<std::time::Instant>,
    pub feedback: Option<&'static str>,
}

impl ArenaPanel {
    /// The request was dropped unanswered; every click that waited for it goes with it.
    pub fn request_dropped(&mut self) -> bool {
        let open = self.pending.take().is_some();
        let polled = std::mem::take(&mut self.polling);
        let clicked = !std::mem::take(&mut self.queued).is_empty();
        clicked || (open && !polled)
    }

    pub fn end(&mut self) {
        self.selected = false;
        self.hazards = Default::default();
        self.hazards_received_at = None;
        self.polling = false;
        self.queued.clear();
        if self.pending.take().is_some() {
            self.feedback = Some(tr!("The session has ended"));
        }
    }
}
