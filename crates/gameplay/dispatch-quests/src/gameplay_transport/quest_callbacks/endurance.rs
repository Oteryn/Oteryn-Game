//! Endurance trials of the players who stand in their rooms, in Channel memory only.
//! The row that a passed trial opens owns the durable progress.

use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{native, tile};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Called by the source owner cycle; bounded by the players who stand in a trial.
    pub fn beat_endurance_trials(&self, map: &BundleMap, runtime: &ChannelRuntimeV1) {
        let beats = {
            let Ok(mut trials) = self.states.quest_callbacks.endurance.lock() else {
                return;
            };
            if trials.0.is_empty() {
                return;
            }
            trials.beat(self.owner_now().get(), |actor, session| {
                runtime.player_control_facts(actor, session).ok()?;
                let at = native(runtime.read_actor_position(actor).ok()?.position())?;
                Some(Position {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                })
            })
        };
        for beat in beats {
            if let Some(effect) = beat.effect {
                map.facts.emit_movement_effect(tile(beat.at), effect);
            }
            if let Some(text) = beat.text {
                self.states
                    .server_messages
                    .send_current(beat.session, ServerMessage::Advance(text));
            }
        }
    }
}
