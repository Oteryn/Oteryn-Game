//! NPC talk over the chat path; validated chat text enters the NPC runtime here.

use crate::chat::ChatText;
#[allow(unused_imports, reason = "preserve the former NPC module path")]
pub use oteryn_gameplay_npc::npc_talk::{NpcReply, NpcTalkBook, NpcTalkEntry, TalkNpc};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_talk::{
    hireling_bank_entry, render_dialogue, talk,
};

pub fn asks_to_trade(text: &ChatText) -> bool {
    oteryn_gameplay_npc::npc_talk::asks_to_trade(text.as_str())
}
