//! Deliver the current creature's authored speech through the local chat outbox.

use super::*;
use crate::content::ProjectV2SpeechMode;
use crate::content::ProjectV2Voice;
use crate::foundation::MovementLocalPosition;
use oteryn_protocol_oteryn::chat::MAX_CHAT_NAME_BYTES;
use oteryn_protocol_oteryn::chat::MAX_CHAT_TEXT_BYTES;

impl ChatRuntime {
    pub fn publish_monster_speech(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        voice: &ProjectV2Voice,
    ) {
        if let Ok(creature) = runtime.companion_snapshot(actor) {
            let name = &creature.state.policy.display_name;
            self.publish_monster_line(runtime, (actor, name, creature.position), voice);
        }
    }

    /// As [`Self::publish_monster_speech`], for a speaker that may be gone already.
    pub fn publish_monster_line(
        &self,
        runtime: &ChannelRuntimeV1,
        (actor, name, at): (ExactActorRef, &str, MovementLocalPosition),
        voice: &ProjectV2Voice,
    ) {
        let (Some(at), Some(generation)) = (
            chat_position(at),
            NonZeroU64::new(actor.actor_local_generation()),
        ) else {
            return;
        };
        if name.is_empty()
            || name.len() > MAX_CHAT_NAME_BYTES
            || voice.text.is_empty()
            || voice.text.len() > MAX_CHAT_TEXT_BYTES
        {
            return;
        }
        let hearing = match voice.mode {
            ProjectV2SpeechMode::Say => SpeechMode::Say,
            ProjectV2SpeechMode::Yell => SpeechMode::Yell,
        };
        let Ok(listeners) = runtime.positioned_player_census() else {
            return;
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let speaker = ChatSpeaker {
            identity: actor.placement_identity(),
            generation,
        };
        for (_, listener, session) in listeners {
            let Some(state) = sessions.get_mut(&session) else {
                continue;
            };
            let Some(listener) = chat_position(listener.position()) else {
                continue;
            };
            if crate::chat::hears(hearing, at, listener).is_none() {
                continue;
            }
            state.egress.push(ChatLine::Local {
                speaker,
                speaker_name: name.to_owned(),
                // Both modes use the client’s existing monster speech presentation.
                mode: ChatSpeechMode::MonsterSay,
                text: voice.text.clone(),
                position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: at.x,
                    y: at.y,
                    floor: i16::from(at.floor),
                },
            });
        }
    }
}

pub(super) fn chat_position(position: MovementLocalPosition) -> Option<ChatPosition> {
    Some(ChatPosition {
        x: position.x,
        y: position.y,
        floor: u8::try_from(crate::movement::interest::tibia_floor(position.floor)?).ok()?,
    })
}
