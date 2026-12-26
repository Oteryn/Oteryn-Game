//! Core part of `gameplay_transport::chat_intent::mount_voices`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod lines;

use super::ChatRuntime;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::chat::ChatLine;
use oteryn_protocol_oteryn::chat::ChatSpeaker;
use oteryn_protocol_oteryn::chat::ChatSpeechMode;
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use sha2::Digest;

impl ChatRuntime {
    #[cfg(any(test, feature = "test-support"))]
    pub fn select_mount_sounds(&self, session: GameSessionId, selected: bool) {
        if let Ok(mut sessions) = self.sessions.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.mount_sounds = selected;
        }
    }

    pub fn mount_voice_due(&self, session: GameSessionId, now: u64) -> bool {
        self.sessions.lock().is_ok_and(|sessions| {
            sessions.get(&session).is_some_and(|s| {
                s.mount_sounds
                    && s.last_mount_voice.is_none_or(|last| {
                        now.checked_sub(last)
                            .is_some_and(|delta| delta >= 8_000_000)
                    })
            })
        })
    }

    pub fn mount_voice(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        look: u32,
        now: u64,
        draw: u64,
    ) {
        if runtime.owner_fence().is_err() || runtime.player_control_facts(actor, session).is_err() {
            return;
        }
        let Ok(position) = runtime.read_actor_position(actor) else {
            return;
        };
        let position = position.position();
        let Some(floor) = crate::movement::interest::tibia_floor(position.floor) else {
            return;
        };
        let Some(generation) = std::num::NonZeroU64::new(actor.actor_local_generation()) else {
            return;
        };
        let Ok(mut sessions) = self.sessions.lock() else {
            return;
        };
        let Some(speaker) = sessions.get_mut(&session) else {
            return;
        };
        if !speaker.mount_sounds {
            return;
        }
        if speaker
            .last_mount_voice
            .is_some_and(|last| now.checked_sub(last).is_none_or(|delta| delta < 8_000_000))
        {
            return;
        }
        speaker.last_mount_voice = Some(now);
        if draw % 100 + 1 < 50 {
            return;
        }
        let voices = lines::voices(look);
        if voices.is_empty() {
            return;
        }
        let text = voices[((draw / 100) % voices.len() as u64) as usize];
        let name = speaker.name.clone();
        let places = runtime.positioned_players_by_session().unwrap_or_default();
        for (listener, state) in sessions.iter_mut() {
            if !state.mount_sounds {
                continue;
            }
            let Some(at) = places.get(listener) else {
                continue;
            };
            let at = at.position();
            if at.floor != position.floor
                || at.x.abs_diff(position.x) > 8
                || at.y.abs_diff(position.y) > 6
            {
                continue;
            }
            state.egress.push(ChatLine::Local {
                speaker: ChatSpeaker {
                    identity: actor.placement_identity(),
                    generation,
                },
                speaker_name: name.clone(),
                mode: ChatSpeechMode::MonsterSay,
                text: text.to_owned(),
                position: ActorPosition {
                    x: position.x,
                    y: position.y,
                    floor,
                },
            });
        }
    }
}
