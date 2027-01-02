//! Core part of `gameplay_transport::npc_command::hireling_services`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

pub mod trade;

use super::*;
use crate::domain::hireling::Skill;
use crate::domain::hireling::catalogue;
use crate::domain::hireling::dialogue::Dialogue;
use crate::domain::hireling::dialogue::Topic;
use crate::durability::house_hireling::HirelingSnapshot;
use oteryn_protocol_oteryn::npc_service::MAX_OFFERS;
use oteryn_protocol_oteryn::npc_service::NpcOffer;
use oteryn_protocol_oteryn::npc_service::NpcTradeSide;
use sha2::Digest;
use sha2::Sha256;
pub use trade::resolve_trade;

pub type Context = (u64, u64, String);

#[derive(Clone)]
pub struct State {
    pub context: Context,
    pub npc: EntityRef,
    pub viewer: ExactActorRef,
    pub dialogue: Dialogue,
    pub snapshot: HirelingSnapshot,
    pub trade: Option<trade::Window>,
    pub stash: bool,
}

pub fn rejected() -> NpcTalkOutcome {
    NpcTalkOutcome::only(NpcIntentDisposition::Rejected)
}

pub(super) fn bank_selected(
    owner: &NpcConversations,
    session: GameSessionId,
    context: &Context,
) -> bool {
    owner
        .sessions
        .lock()
        .ok()
        .and_then(|states| {
            states
                .get(&session)
                .and_then(|state| state.hireling.as_ref())
                .map(|state| {
                    state.context == *context
                        && state.dialogue.topic == Topic::Bank
                        && state.snapshot.has_skill(Skill::Banker as u16)
                })
        })
        .unwrap_or(false)
}
