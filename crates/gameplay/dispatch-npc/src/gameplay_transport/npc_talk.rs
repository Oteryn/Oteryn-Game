//! NPC talk over the chat path; validated chat text enters the NPC runtime here.

use crate::chat::ChatText;
use crate::world_clock::{DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, WorldClockSource, now_utc_ms};
#[allow(unused_imports, reason = "preserve the former NPC module path")]
pub use oteryn_gameplay_npc::npc_talk::{NpcReply, NpcTalkBook, NpcTalkEntry, TalkNpc};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_talk::{hireling_bank_entry, talk};

pub fn asks_to_trade(text: &ChatText) -> bool {
    oteryn_gameplay_npc::npc_talk::asks_to_trade(text.as_str())
}

/// Crystal 201189f8 npc.lua:89-95 substitutes the current World time in NPC replies.
pub fn render_dialogue(text: &str, player_name: &str) -> String {
    let clock = WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS);
    let time_rendered = if text.contains("|TIME|")
        && let Some(minute) = now_utc_ms().and_then(|now| clock.tibian_minute(now))
    {
        let time = format!("{:02}:{:02}", minute / 60, minute % 60);
        Some(text.replace("|TIME|", &time))
    } else {
        None
    };
    oteryn_gameplay_npc::quest_greetings::render_player_name(
        time_rendered.as_deref().unwrap_or(text),
        player_name,
    )
}
