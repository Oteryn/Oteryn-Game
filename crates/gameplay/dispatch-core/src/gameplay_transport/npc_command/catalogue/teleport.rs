//! Core part of `gameplay_transport::npc_command::catalogue::teleport`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use oteryn_gameplay_quests::quest::QuestStateCatalogue;

#[derive(Clone)]
pub struct DepartureProof {
    pub request: NpcProgramRequest,
    pub catalogue: Arc<QuestStateCatalogue>,
    pub intent: NpcTalkIntent,
    pub context: Context,
    pub magic: usize,
}
