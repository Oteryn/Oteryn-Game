//! Core part of `gameplay_transport::npc_talk`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::chat::ChatPosition;
use crate::chat::ChatText;
pub use oteryn_gameplay_npc::npc_talk::NpcReply;
pub use oteryn_gameplay_npc::npc_talk::NpcTalkBook;
pub use oteryn_gameplay_npc::npc_talk::NpcTalkEntry;
pub use oteryn_gameplay_npc::npc_talk::TalkNpc;

pub fn hireling_bank_entry() -> NpcTalkEntry {
    NpcTalkEntry::new("Hireling", None).with_bank()
}

pub fn talk<K: Copy + PartialEq>(
    speaker: ChatPosition,
    text: &ChatText,
    npcs: &[TalkNpc<'_, K>],
    engaged: &mut Option<K>,
    female: bool,
) -> Option<NpcReply<K>> {
    oteryn_gameplay_npc::npc_talk::talk_with_speaker(speaker, text.as_str(), npcs, engaged, female)
}
