//! Private monster speech at a source position, spoken as the receiving player.

use super::monster_speech::chat_position;
use super::*;
use crate::foundation::MovementLocalPosition;

impl ChatRuntime {
    /// A place shouts: every player in yell range of it reads the line there. The speaker is
    /// the player who caused it, or without one each listener itself (Crystal
    /// data-global/scripts/quests/demon_oak/globalevents_demon_oak_voices.lua:23-31).
    pub fn publish_place_cry(
        &self,
        runtime: &ChannelRuntimeV1,
        cause: Option<(ExactActorRef, GameSessionId)>,
        at: MovementLocalPosition,
        text: &str,
    ) {
        if cause
            .is_some_and(|(actor, session)| runtime.player_control_facts(actor, session).is_err())
        {
            return;
        }
        let Some(at) = chat_position(at) else {
            return;
        };
        let Ok(listeners) = runtime.positioned_player_census() else {
            return;
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let named = cause.and_then(|(actor, session)| {
            sessions
                .get(&session)
                .map(|entry| (actor, entry.name.clone()))
        });
        if cause.is_some() && named.is_none() {
            return;
        }
        for (listener, stands, session) in listeners {
            let Some(entry) = sessions.get_mut(&session) else {
                continue;
            };
            if chat_position(stands.position())
                .and_then(|stands| crate::chat::hears(SpeechMode::Yell, at, stands))
                .is_none()
            {
                continue;
            }
            let (speaker, speaker_name) = named
                .clone()
                .unwrap_or_else(|| (listener, entry.name.clone()));
            let Some(generation) = NonZeroU64::new(speaker.actor_local_generation()) else {
                continue;
            };
            entry.egress.push(ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: speaker.placement_identity(),
                    generation,
                },
                speaker_name,
                text: text.into(),
                mode: ChatSpeechMode::MonsterYell,
                position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: at.x,
                    y: at.y,
                    floor: i16::from(at.floor),
                },
            });
        }
    }

    pub fn publish_rotten_massive_warning(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    ) {
        self.publish_private_monster_speech(runtime, actor, session, position, "the discharge of energy weakened the resistance of the boss shortly! PREPARE FOR 2 MASSIVE ATTACKS ON THE MAIN TARGET!");
    }

    pub fn publish_private_monster_speech(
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
