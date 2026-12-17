//! Source admission for The Monster.
use super::{Callback, Position};

pub const KEY: &str = "oteryn:quest-callback/cradle-of-monsters-battle-lever";
pub const BOSS: &str = "oteryn:boss.the_monster";
pub const EXIT: Position = Position {
    x: 33810,
    y: 32587,
    floor: -12,
};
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
    for offset in 1..5 {
        let mut player = leader.clone();
        player.from.x -= offset;
        room.players.push(player);
    }
    for (x, y, name) in [
        (33834, 32589, "antenna"),
        (33840, 32589, "antenna"),
        (33834, 32593, "antenna"),
        (33840, 32593, "antenna"),
        (33838, 32591, "doctor_marrow"),
    ] {
        room.monsters.push(super::effects::EncounterMonster {
            alternatives: Vec::new(),
            position: Position { x, y, floor: -12 },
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
