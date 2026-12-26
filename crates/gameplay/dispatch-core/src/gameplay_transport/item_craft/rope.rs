//! Carried rope climbs a rope spot or pulls through a resolved open hole.

use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::world_map::MapViewSource;
use crate::map::view::{self, MapFacts};

/// Crystal 201189f8 Secret Agent tools try rope before shovel, pick and machete.
pub fn secret_agent_rope(key: &str) -> bool {
    oteryn_gameplay_items::secret_agent::jammed_successor(key).is_some()
}

pub fn agent_tool_jams(command: UseCommand, key: &str, tool: [u8; 16]) -> bool {
    secret_agent_rope(key)
        && oteryn_gameplay_items::secret_agent::jams(
            *command.game_session_id.as_bytes(),
            command.command_id,
            tool,
        )
}

// Crystal 201189f8 data-global/scripts/lib/register_actions.lua:1,337.
// The selected entry must be the hole, including a currently opened terrain transform.
pub fn is_hole(map: &MapViewSource<'_, impl MapFacts>, placement: u64) -> bool {
    let Some((pos, ordinal)) = view::placement_of(placement) else {
        return false;
    };
    map.overlay
        .base()
        .tile(pos.x, pos.y, pos.floor)
        .and_then(|tile| {
            tile.ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
        })
        .and_then(|(&id, _)| map.facts.base_entry(pos, ordinal, id))
        .is_some_and(|entry| {
            matches!(entry.appearance_id,
            294 | 369 | 370 | 385 | 394 | 411..=413 | 432 | 433 | 435 | 482 | 483
            | 594 | 595 | 609 | 610 | 615 | 868 | 874 | 1156 | 4824 | 7515..=7522
            | 7737 | 7755 | 7762 | 7767 | 7768 | 8144 | 8690 | 8709 | 12203 | 12961
            | 17239 | 19220 | 23364)
        })
}
