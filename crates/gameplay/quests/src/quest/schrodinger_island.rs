//! SRV6: literal level-999 island ingress, on the existing fenced STEP callback owner.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8
//! data-global/scripts/movements/teleport/schrodingers_island_teleport_lvl_999.lua:3-27.
//! The visit is retained by the existing QuestState receipt owner for Robinson Crusoe;
//! the source teleport and level requirement remain unchanged.
use super::world_callbacks::Callback;
#[cfg(test)]
use super::world_callbacks::Position;
use crate::quest::rule_bindings::WORLD;

pub const QUEST: &str = WORLD.island_quest;
pub const VISITED: &str = WORLD.island_visited;
pub const ENTER: &str = WORLD.island_enter;

pub(crate) fn callback() -> Callback {
    // The existing callback interface is infallible. Refuse malformed embedded data in full.
    #[allow(clippy::expect_used)]
    let row: Callback = serde_json::from_str(include_str!(
        "../../../../../content/quests/island-step.json"
    ))
    .expect("invalid island step");
    assert!(
        row.key == ENTER
            && row.quest == QUEST
            && matches!(&row.storage[..], [visit] if visit.track == VISITED)
    );
    row
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn srv6_schrodinger_callback_preserves_source_level_action_and_destination() {
        let source = callback();
        assert_eq!(source.selector.action, Some(15998));
        assert_eq!(source.minimum_level, Some(999));
        assert_eq!(
            source.teleport,
            Some(Position {
                x: 32832,
                y: 32435,
                floor: -7
            })
        );
        assert!(source.return_on_failure);
        assert_eq!(source.storage[0].track, VISITED);
    }
}
