//! Source admission for The Monster.
use super::{Callback, Position};

crate::quest::const_facts::facts!(include_str!("../../../../../../content/quests/cradle-party.json"),
    key: Key, boss: Key, exit: Position, players: u16, actors: [(u16,u16,Key);5],
);
pub const KEY: &str = DATA.key;
pub const BOSS: &str = DATA.boss;
pub const EXIT: Position = DATA.exit;

#[test]
fn loads_cradle_party() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/cradle-party.json"
    ))?;
    assert_eq!(parsed["actors"], serde_json::json!(DATA.actors));
    const { assert!(DATA.players > 0) };
    Ok(())
}
pub(super) const SOURCE: &str =
    include_str!("../../../../../../content/quests/world-callbacks/cradle-of-monsters.json");

#[derive(serde::Deserialize)]
struct Source {
    callbacks: Vec<Callback>,
}

// Extend the embedded solo lever with the party and actors from the_monster_fight.lua.
// SourceBossLever records the cooldown for each admitted character.
pub(super) fn expand(callback: &mut Callback) -> Result<(), String> {
    let room = callback.effects.encounter.as_mut().ok_or("Cradle room")?;
    let [leader] = room.players.as_slice() else {
        return Err("Cradle staging pad".into());
    };
    let leader = leader.clone();
    for offset in 1..DATA.players {
        let mut player = leader.clone();
        player.from.x -= offset;
        room.players.push(player);
    }
    for (x, y, name) in DATA.actors {
        room.monsters.push(super::effects::EncounterMonster {
            alternatives: Vec::new(),
            position: Position {
                x,
                y,
                floor: EXIT.floor,
            },
            creature: format!("oteryn:creature.{name}"),
        });
    }
    room.phase = Some(super::effects::EncounterPhase::Cradle);
    callback.state_operations.clear();
    callback.requires_world_admission = false;
    Ok(())
}

pub(super) fn exact(callback: &Callback) -> bool {
    callback.key == KEY
        && serde_json::from_str::<Source>(SOURCE).is_ok_and(|mut source| {
            source
                .callbacks
                .first_mut()
                .is_some_and(|row| expand(row).is_ok() && row == callback)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cradle_admits_exact_source_roster_and_portals() -> Result<(), String> {
        let rows = crate::quest::world_callbacks::load()?;
        let mut source = serde_json::from_str::<Source>(SOURCE).map_err(|e| e.to_string())?;
        expand(&mut source.callbacks[0])?;
        for callback in &source.callbacks {
            assert!(rows.contains(callback), "{}", callback.key);
        }
        let mut forged = source.callbacks.first().ok_or("source lever")?.clone();
        let encounter = forged.effects.encounter.as_mut().ok_or("source room")?;
        encounter.minimum_level -= 1;
        assert!(!exact(&forged));
        Ok(())
    }
}
