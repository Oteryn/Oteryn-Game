//! Crystal201189 boss_lever.lua:337-338 / teleport.lua:5-27: Ahau's
//! Player-only STEP exit is a shared Instance return, never a Channel teleport.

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
