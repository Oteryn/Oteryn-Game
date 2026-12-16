//! Generated source admission for The Monster.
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

pub(super) fn exact(callback: &Callback) -> bool {
    callback.key == KEY
        && serde_json::from_str::<Source>(SOURCE)
            .is_ok_and(|source| source.callbacks.first() == Some(callback))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cradle_admits_exact_source_roster_and_portals() -> Result<(), String> {
        let rows = crate::quest::world_callbacks::load()?;
        let source = serde_json::from_str::<Source>(SOURCE).map_err(|e| e.to_string())?;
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
