//! Authored native callback bindings for the World-owned Nimmersatt raid.
use super::world_callbacks::{Callback, parse};

pub const QUEST: &str = "oteryn:quest.authored.nimmersatt_s_lair";
pub const CLAIM: &str = "oteryn:quest-callback/nimmersatt-claim";
pub const RETURN: &str = "oteryn:quest-callback/nimmersatt-return";
pub const SNOW: &str = "oteryn:quest-callback/nimmersatt-snow";
pub const WALL: &str = "oteryn:quest-callback/nimmersatt-wall";

pub(super) fn admitted_source(callback: &Callback, source: &str) -> bool {
    callback.quest == QUEST
        && matches!(callback.key.as_str(), CLAIM | RETURN | SNOW | WALL)
        && source
            == "tibia_fandom:104492:1058810; tibia_fandom:103960:1082105; Oteryn Carlin-shore placement"
}

pub fn callbacks() -> Result<Vec<Callback>, String> {
    parse(include_str!(
        "../../../../../content/quests/world-callbacks/nimmersatt-lair.json"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nimmersatt_callbacks_lower_through_production_catalogue() -> Result<(), String> {
        let rows = super::super::world_callbacks::load()?;
        let quest = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        for (key, phase) in [
            (CLAIM, "nimmersatts_lair@2"),
            (SNOW, "nimmersatts_lair@1"),
            (WALL, "nimmersatts_lair@1"),
        ] {
            let row = rows.iter().find(|row| row.key == key).ok_or(key)?;
            let transition = quest.catalogue().transition(key).ok_or(key)?;
            assert_eq!(row.quest, QUEST);
            assert_eq!(transition.world_change.as_deref(), Some(phase));
            assert!(row.requires_world_admission && row.premium_required);
        }
        let wall = rows.iter().find(|row| row.key == WALL).ok_or(WALL)?;
        assert!(
            wall.item_on_target
                .as_ref()
                .is_some_and(|tool| tool.selected_instance && tool.count == 1)
        );
        let claim = rows.iter().find(|row| row.key == CLAIM).ok_or(CLAIM)?;
        assert!(claim.completes);
        assert_eq!(
            claim.item_reward().as_ref().ok_or(CLAIM)?.item,
            "oteryn:item.tibia.i44179"
        );
        Ok(())
    }
}
