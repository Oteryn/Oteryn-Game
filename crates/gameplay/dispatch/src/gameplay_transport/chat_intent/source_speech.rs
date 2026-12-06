//! Private monster speech at a source position, spoken as the receiving player.
use super::*;

impl ChatRuntime {
    pub(in crate::gameplay_transport) fn publish_rotten_massive_warning(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    ) {
        self.publish_private_monster_speech(runtime, actor, session, position, "the discharge of energy weakened the resistance of the boss shortly! PREPARE FOR 2 MASSIVE ATTACKS ON THE MAIN TARGET!");
    }

    pub(in crate::gameplay_transport) fn publish_private_monster_speech(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
        text: &str,
    ) {
        if runtime.player_control_facts(actor, session).is_err() {
            return;
        }
        let Some(generation) = NonZeroU64::new(actor.actor_local_generation()) else {
            return;
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let Some(entry) = sessions.get_mut(&session) else {
            return;
        };
        entry.egress.push(ChatLine::Local {
            speaker: ChatSpeaker {
                identity: actor.placement_identity(),
                generation,
            },
            speaker_name: entry.name.clone(),
            text: text.into(),
            mode: ChatSpeechMode::MonsterSay,
            position,
        });
    }
}
