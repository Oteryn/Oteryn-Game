//! Creatures that a committed Use calls to fixed places near its target.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Most places one Use may fill, and most species one place may draw from.
const MAX_PLACES: usize = 8;
/// Farthest place from the used object, in columns and in rows.
const MAX_REACH: u16 = 16;

/// One place of an ambush. A blocked place uses the nearest free cell.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ambush {
    pub position: Position,
    /// Equally likely species; one is drawn for this place.
    pub creatures: Vec<String>,
    /// The effect shown on the place itself, also when its creature finds no room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u16>,
}

impl Ambush {
    /// The species of place `index`. The seed belongs to one command, so each place of a
    /// command draws on its own and a repeated look at the command draws the same.
    pub fn creature(&self, seed: &[u8; 32], index: usize) -> Option<&str> {
        let mut hash = Sha256::new();
        hash.update(b"oteryn.quest-ambush.v1");
        hash.update(seed);
        hash.update(index.to_le_bytes());
        let draw = hash.finalize();
        let draw = u32::from_le_bytes([draw[0], draw[1], draw[2], draw[3]]);
        let species = u32::try_from(self.creatures.len()).ok()?;
        let drawn = usize::try_from(draw.checked_rem(species)?).ok()?;
        self.creatures.get(drawn).map(String::as_str)
    }
}

/// An ambush belongs to a personal, durable Use of one placed object: the commit that
/// advances the quest calls it once.
pub(super) fn valid(callback: &Callback) -> bool {
    let ambush = &callback.effects.ambush;
    if ambush.is_empty() {
        return true;
    }
    let Some(source) = callback.selector.position else {
        return false;
    };
    let places: BTreeSet<_> = ambush.iter().map(|place| place.position).collect();
    ambush.len() <= MAX_PLACES
        && places.len() == ambush.len()
        && callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback.has_personal_state()
        && callback.has_state_writes()
        && !callback.opening_only
        && !callback.reversible
        && callback
            .item_on_target
            .as_ref()
            .is_none_or(|tool| tool.selected_instance)
        && callback.effects.encounter.is_none()
        && ambush.iter().all(|place| {
            place.position.floor == source.floor
                && place.position.x.abs_diff(source.x) <= MAX_REACH
                && place.position.y.abs_diff(source.y) <= MAX_REACH
                && (1..=MAX_PLACES).contains(&place.creatures.len())
                && place.creatures.iter().all(|key| {
                    key.starts_with("oteryn:creature.") && super::super::valid_quest_key(key)
                })
                && place.effect != Some(0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ambushed() -> Result<Callback, String> {
        let mut callback = super::super::load()?
            .into_iter()
            .find(|row| row.effects.actor_relative_spawn.is_some())
            .ok_or("a durable tool use")?;
        let source = callback.selector.position.ok_or("placed target")?;
        callback.effects.actor_relative_spawn = None;
        callback.effects.ambush = (1..=2)
            .map(|dx| Ambush {
                position: Position {
                    x: source.x + dx,
                    ..source
                },
                creatures: vec![
                    "oteryn:creature.chakoya_toolshaper".into(),
                    "oteryn:creature.chakoya_tribewarden".into(),
                    "oteryn:creature.chakoya_windcaller".into(),
                ],
                effect: Some(11),
            })
            .collect();
        Ok(callback)
    }

    #[test]
    fn an_ambush_needs_a_durable_use_and_near_places() -> Result<(), String> {
        let callback = ambushed()?;
        super::super::validate_callbacks(std::slice::from_ref(&callback))?;

        let refused = |edit: &dyn Fn(&mut Callback)| {
            let mut broken = callback.clone();
            edit(&mut broken);
            assert!(!valid(&broken));
        };
        refused(&|row| row.requires_world_admission = false);
        refused(&|row| row.trigger = Trigger::StepIn);
        refused(&|row| row.selector.position = None);
        refused(&|row| row.effects.ambush[0].position.floor -= 1);
        refused(&|row| row.effects.ambush[0].position.x += MAX_REACH);
        refused(&|row| row.effects.ambush[1].position = row.effects.ambush[0].position);
        refused(&|row| row.effects.ambush[0].creatures.clear());
        refused(&|row| row.effects.ambush[0].creatures[0] = "oteryn:npc.oldrak".into());
        refused(&|row| row.effects.ambush[0].effect = Some(0));
        refused(&|row| {
            let place = row.effects.ambush[0].clone();
            row.effects.ambush = vec![place; MAX_PLACES + 1];
        });
        Ok(())
    }

    #[test]
    fn every_place_draws_its_own_species_from_one_command() -> Result<(), String> {
        let place = ambushed()?.effects.ambush[0].clone();
        let mut drawn = BTreeSet::new();
        for command in 0..64_u8 {
            let seed = [command; 32];
            for index in 0..2 {
                let species = place.creature(&seed, index).ok_or("species")?;
                assert_eq!(place.creature(&seed, index), Some(species));
                drawn.insert((index, species.to_owned()));
            }
        }
        assert_eq!(drawn.len(), 2 * place.creatures.len());
        assert!((0..64_u8).any(|command| {
            let seed = [command; 32];
            place.creature(&seed, 0) != place.creature(&seed, 1)
        }));
        Ok(())
    }
}
