//! Shooting lanes with a player in them, in Channel memory only.

use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::target_range::take_down;

/// CONST_ME_POFF: Crystal movements_task_shooting.lua:20.
pub const RAISED: u16 = 3;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Called by the source owner cycle; bounded by the occupied lanes.
    pub fn turn_target_lanes(&self, map: &BundleMap, runtime: &ChannelRuntimeV1) {
        let turns = {
            let Ok(mut lanes) = self.states.quest_callbacks.target_lanes.lock() else {
                return;
            };
            if lanes.0.is_empty() {
                return;
            }
            lanes.turn(
                self.owner_now().get(),
                |actor, session| {
                    runtime.player_control_facts(actor, session).ok()?;
                    native(runtime.read_actor_position(actor).ok()?.position())
                },
                |session, turn| {
                    let turn = turn.to_be_bytes();
                    oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::draw(runtime, session, &[&turn, b"target"], (0, 1))
                        .and_then(|value| usize::try_from(value).ok())
                        .unwrap_or_default()
                },
            )
        };
        for turn in turns {
            take_down(map, turn.target);
            // The target carries its own end, so a stopped lane never leaves one behind.
            if let Some((appearance, until)) = turn.raise
                && map
                    .facts
                    .create_timed_movement_item(turn.target, appearance, until)
            {
                map.facts.emit_movement_effect(turn.target, RAISED);
            }
        }
    }
}
