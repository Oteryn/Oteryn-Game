//! Core part of `gameplay_transport::vocation_choice`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::SecureIdentifiers;
use crate::durability::character_build::{BuildChangeRequest, BuildOccurrence};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::chat_intent::ChatRuntime;
use oteryn_gameplay_npc::npc_command::NpcTalkOutcome;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

impl oteryn_gameplay_npc::vocation_choice::NpcDialogueOwner for ChatRuntime {
    fn converse<R>(
        &self,
        session: GameSessionId,
        f: impl FnOnce(&mut Option<ExactActorRef>) -> R,
    ) -> Option<R> {
        ChatRuntime::converse(self, session, f)
    }

    fn engaged(&self, session: GameSessionId) -> Option<ExactActorRef> {
        ChatRuntime::engaged(self, session)
    }

    fn end_engagement(&self, session: GameSessionId, npc: ExactActorRef) {
        ChatRuntime::end_engagement(self, session, npc);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetainedNpcVocation {
    pub fence: CurrentCharacterGameplayFence,
    pub request: BuildChangeRequest,
    pub formula_digest: [u8; 32],
}

pub type ConfirmedNpcVocation = oteryn_gameplay_npc::vocation_choice::ConfirmedNpcVocation<
    BuildOccurrence,
    RetainedNpcVocation,
>;

pub type NpcVocationConversation = oteryn_gameplay_npc::vocation_choice::NpcVocationConversation<
    BuildOccurrence,
    RetainedNpcVocation,
>;

pub fn dawnport_choice_dialogue(
    topic: &mut Option<NpcVocationConversation>,
    chat: &ChatRuntime,
    actor: ExactActorRef,
    session: GameSessionId,
    npc: EntityRef,
    npc_actor: ExactActorRef,
    text: &str,
) -> NpcTalkOutcome {
    oteryn_gameplay_npc::vocation_choice::dawnport_choice_dialogue(
        topic,
        chat,
        actor,
        session,
        npc,
        npc_actor,
        text,
        || {
            SecureIdentifiers::random::<16>().and_then(|mut bytes| {
                bytes[6] = (bytes[6] & 15) | 0x70;
                bytes[8] = (bytes[8] & 63) | 0x80;
                BuildOccurrence::from_bytes(bytes).ok()
            })
        },
    )
}
