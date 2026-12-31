//! Server-owned NPC conversation, independent of the trade window.
pub use oteryn_client_runtime::npc_shop::{EntityRef, NpcIntentDisposition, npc_service};
mod input;
pub use input::open_key;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DialoguePanel {
    pub selected: bool,
    pub open: bool,
    pub target: Option<EntityRef>,
    pub pending: bool,
    pub lines: Vec<String>,
    pub feedback: Option<String>,
    /// The conversation before a greeting to another NPC, which a refused greeting leaves as
    /// it was: the target, whether it was open, and its lines.
    pub before_greeting: Option<(Option<EntityRef>, bool, Vec<String>)>,
}
/// Player-facing feedback shared by the conversation and live shop windows.
pub fn intent_feedback(result: NpcIntentDisposition) -> &'static str {
    match result {
        NpcIntentDisposition::Ok => tr!("Completed"),
        NpcIntentDisposition::NotInRange => tr!("Move closer to the NPC"),
        NpcIntentDisposition::NoConversation => tr!("Start a conversation with the NPC first"),
        NpcIntentDisposition::RateLimited => tr!("Too many requests. Wait a moment and try again"),
        NpcIntentDisposition::Stale => tr!("The NPC interaction changed. Try again"),
        NpcIntentDisposition::Rejected => tr!("The NPC could not complete the request"),
        NpcIntentDisposition::InsufficientFunds => tr!("Insufficient funds"),
        NpcIntentDisposition::InsufficientCapacity => tr!("Not enough room or carrying capacity"),
    }
}

impl DialoguePanel {
    pub fn request(&mut self, npc: EntityRef, text: &str) -> Option<npc_service::NpcTalkIntent> {
        if !self.selected || self.pending {
            return None;
        }
        let intent = npc_service::NpcTalkIntent {
            npc_actor: npc,
            text: text.trim().into(),
        };
        npc_service::encode_npc_talk_intent(&intent).ok()?;
        if self.target != Some(npc) {
            self.before_greeting = Some((self.target, self.open, std::mem::take(&mut self.lines)));
        }
        self.target = Some(npc);
        self.open = true;
        self.pending = true;
        self.feedback = None;
        Some(intent)
    }
    pub fn apply(&mut self, conversation: npc_service::NpcConversation) {
        self.before_greeting = None;
        self.pending = false;
        if conversation.open.is_some() {
            self.feedback = None;
        }
        self.open = conversation.open.is_some();
        self.target = conversation.open.map(|(npc, _)| npc);
        self.lines = conversation.lines;
    }
    /// A closed conversation can still display its final reply or refusal until dismissed.
    pub fn visible(&self) -> bool {
        self.open || !self.lines.is_empty() || self.feedback.is_some()
    }
    pub fn result(&mut self, result: NpcIntentDisposition) {
        self.pending = false;
        let before = self.before_greeting.take();
        if result != NpcIntentDisposition::Ok {
            self.feedback = Some(lfmt!("Talk refused: {}", intent_feedback(result)));
            if let Some((target, open, lines)) = before {
                (self.target, self.open, self.lines) = (target, open, lines);
            } else if matches!(
                result,
                NpcIntentDisposition::NotInRange
                    | NpcIntentDisposition::NoConversation
                    | NpcIntentDisposition::Stale
            ) {
                self.open = false;
                self.target = None;
            }
        }
    }
    pub fn keywords(&self) -> Vec<&str> {
        let mut words = Vec::new();
        for line in &self.lines {
            for (_, word) in keyword_spans(line) {
                if !words.contains(&word) {
                    words.push(word);
                }
            }
        }
        words
    }
    pub fn text(&self) -> String {
        let mut text = self.lines.join("\n");
        if let Some(feedback) = &self.feedback {
            text.push_str(&format!("\n{feedback}"));
        }
        text
    }
}
/// Crystal 201189f8, captain_bluebear.lua:103-109 encloses dialogue keywords in braces.
pub(crate) fn keyword_spans(line: &str) -> impl Iterator<Item = (std::ops::Range<usize>, &str)> {
    line.match_indices('{').filter_map(|(start, _)| {
        let rest = &line[start + '{'.len_utf8()..];
        let end = rest.find(['{', '}'])?;
        let word = rest[..end].trim();
        (rest[end..].starts_with('}')
            && !word.is_empty()
            && word.len() <= npc_service::MAX_TALK_TEXT_BYTES
            && !word.chars().any(char::is_control))
        .then_some((start..start + '{'.len_utf8() + end + '}'.len_utf8(), word))
    })
}
#[cfg(test)]
#[path = "tests/e2e_p16.rs"]
mod e2e_p16;
#[cfg(test)]
#[path = "tests/e2e_p20.rs"]
mod e2e_p20;
#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;

/// Registered input adapter for talk command 7.
pub fn request(
    panel: &mut DialoguePanel,
    npc: EntityRef,
    text: &str,
) -> Option<npc_service::NpcTalkIntent> {
    panel.request(npc, text)
}
/// Registered visible reply projection.
pub fn panel_text(panel: &DialoguePanel) -> String {
    panel.text()
}

/// NPC service command 8 shares the live shop selection reducer.
pub fn trade_request(
    panel: &mut crate::npc_shop::LiveShop,
    quote: crate::npc_shop::Quote,
    amount: u32,
) -> Option<npc_service::NpcTradeIntent> {
    panel.trade(quote, amount)
}
