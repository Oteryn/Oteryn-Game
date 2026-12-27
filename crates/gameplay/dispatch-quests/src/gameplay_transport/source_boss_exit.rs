//! Crystal201189 boss_lever.lua:337-338 / teleport.lua:5-27: Ahau's
//! Player-only STEP exit is a shared Instance return, never a Channel teleport.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
pub fn portal_tile(trigger: crate::content::LogicalCell) -> Option<crate::map::overlay::TilePos> {
    Some(crate::map::overlay::TilePos {
        x: u16::try_from(trigger.x).ok()?,
        y: u16::try_from(trigger.y).ok()?,
        floor: i8::try_from(trigger.z.checked_neg()?).ok()?,
    })
}

pub fn has_portal(
    map: &crate::map::boot::BundleMap,
    tile: crate::map::overlay::TilePos,
    appearance: u16,
) -> bool {
    use crate::map::view::MapFacts;
    map.facts
        .movement_items(tile)
        .iter()
        .any(|entry| entry.facts.appearance_id == appearance)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn emit_source_boss_exit_effect(&self, admitted: AdmittedSession) -> Result<u64, ()> {
        let actor = admitted.runtime_actor.ok_or(())?;
        let mut runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        if !runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok()
        {
            return Err(());
        }
        let at = oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor).ok_or(())?;
        let cursor = at
            .map
            .facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |row| row.0);
        let pos = crate::map::overlay::TilePos {
            x: at.at.x.try_into().map_err(|_| ())?,
            y: at.at.y.try_into().map_err(|_| ())?,
            floor: at.at.floor.try_into().map_err(|_| ())?,
        };
        if !at.map.facts.emit_movement_effect(pos, 11) {
            return Err(());
        }
        Ok(cursor)
    }
}
