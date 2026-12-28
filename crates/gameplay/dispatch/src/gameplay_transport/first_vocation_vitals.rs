//! First-vocation dispatch wiring and the existing ordered vitals projection.
use super::{ComposedFreshAdmission, connection, npc_command};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn vocation_talk(
        &self,
        actor: ExactActorRef,
        command: connection::UseCommand,
        intent: NpcTalkIntent,
    ) -> npc_command::NpcTalkOutcome {
        let ordinary = self.newhaven_talk(actor, command, intent.clone()).await;
        if ordinary.disposition != NpcIntentDisposition::Ok {
            return ordinary;
        }
        self.finish_npc_vocation_choice(actor, command.game_session_id, &intent, ordinary)
            .await
    }
}
