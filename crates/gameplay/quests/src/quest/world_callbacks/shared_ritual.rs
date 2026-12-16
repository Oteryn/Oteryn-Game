//! An item-on-object USE with a Channel cooldown and independent spawn attempts.
use super::{ActorKind, Callback, CallbackEffects, EncounterMonster, Position, Trigger};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::hash::{BuildHasher, RandomState};
use std::sync::LazyLock;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SharedRitual {
    pub cooldown_ms: u32,
    pub consume_one_in: u8,
    pub first: EncounterMonster,
    pub area_min: Position,
    pub area_max: Position,
    pub waves: Vec<RitualWave>,
    pub spawn_effect: u16,
    pub retained_message: String,
    pub consumed_message: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RitualWave {
    pub delay_ms: u32,
    pub creature: String,
    pub attempts: u8,
    pub spawn_one_in: u8,
}

impl SharedRitual {
    fn roll(seed: &[u8; 32], wave: u8, attempt: u8, field: u8, bound: u32) -> u32 {
        let mut hash = Sha256::new();
        hash.update(seed);
        hash.update([wave, attempt, field]);
        let result = hash.finalize();
        u32::from_le_bytes([result[0], result[1], result[2], result[3]]) % bound
    }

    /// The exact World occurrence yields the same roll during receipt recovery.
    pub fn seed(placement: [u8; 16], session: &[u8; 16], command: u64) -> [u8; 32] {
        // A private salt prevents the client from choosing a favorable command ID.
        // Receipt replay after a process restart already has its committed debit.
        static SALT: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        let mut hash = Sha256::new();
        hash.update(SALT.hash_one((placement, session, command)).to_le_bytes());
        hash.update(placement);
        hash.update(session);
        hash.update(command.to_le_bytes());
        hash.finalize().into()
    }

    pub fn consumes(&self, seed: &[u8; 32]) -> bool {
        Self::roll(seed, u8::MAX, 0, 0, u32::from(self.consume_one_in)) == 0
    }

    pub fn positions(&self, seed: &[u8; 32], index: u8) -> impl Iterator<Item = Position> + '_ {
        let wave = &self.waves[usize::from(index)];
        let seed = *seed;
        let width = u32::from(self.area_max.x - self.area_min.x) + 1;
        let height = u32::from(self.area_max.y - self.area_min.y) + 1;
        (0..wave.attempts)
            .filter(move |&attempt| {
                Self::roll(&seed, index, attempt, 0, u32::from(wave.spawn_one_in)) == 0
            })
            .map(move |attempt| Position {
                x: self.area_min.x + Self::roll(&seed, index, attempt, 1, width) as u16,
                y: self.area_min.y + Self::roll(&seed, index, attempt, 2, height) as u16,
                floor: self.area_min.floor,
            })
    }
}

pub(super) fn valid(callback: &Callback, ritual: &SharedRitual) -> bool {
    let mut effects = callback.effects.clone();
    effects.shared_ritual = None;
    callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && callback
            .selector
            .native
            .as_ref()
            .is_some_and(|s| s.position == ritual.first.position)
        && callback.lever.is_none()
        && !callback.has_state()
        && !callback.reversible
        && !callback.opening_only
        && !callback.completes
        && callback.experience.is_none()
        && callback.monk_reward.is_none()
        && callback.native_rule.is_none()
        && callback.teleport.is_none()
        && callback.item_reward().is_none()
        && callback.offerings.is_empty()
        && callback.passages.is_empty()
        && callback.world_requirements.is_empty()
        && effects == CallbackEffects::default().into()
        && callback.item_on_target.as_ref().is_some_and(|tool| {
            tool.selected_instance
                && tool.reusable
                && tool.count == 1
                && tool.replacement.is_none()
                && tool.target_replacement.is_none()
                && !tool.target_remove
                && !tool.on_step
                && tool.ingredients.is_empty()
                && tool.alternatives.is_empty()
        })
        && (1..=86_400_000).contains(&ritual.cooldown_ms)
        && ritual.consume_one_in > 0
        && ritual.spawn_effect > 0
        && [&ritual.retained_message, &ritual.consumed_message]
            .into_iter()
            .all(|message| !message.is_empty() && message.len() <= 255)
        && super::super::valid_quest_key(&ritual.first.creature)
        && ritual.area_min.floor == ritual.first.position.floor
        && ritual.area_max.floor == ritual.first.position.floor
        && ritual.area_min.x <= ritual.first.position.x
        && ritual.area_max.x >= ritual.first.position.x
        && ritual.area_min.y <= ritual.first.position.y
        && ritual.area_max.y >= ritual.first.position.y
        && u32::from(ritual.area_max.x - ritual.area_min.x) < 64
        && u32::from(ritual.area_max.y - ritual.area_min.y) < 64
        && (1..=8).contains(&ritual.waves.len())
        && ritual
            .waves
            .windows(2)
            .all(|w| w[0].delay_ms < w[1].delay_ms)
        && ritual.waves.iter().all(|wave| {
            wave.delay_ms < ritual.cooldown_ms
                && wave.delay_ms <= 60_000
                && (1..=70).contains(&wave.attempts)
                && wave.spawn_one_in > 0
                && super::super::valid_quest_key(&wave.creature)
        })
}

pub(in crate::quest) fn registered_transition(transition: &crate::quest::QuestTransition) -> bool {
    super::embedded_callbacks().is_ok_and(|rows| {
        rows.iter().any(|row| {
            row.key == transition.key
                && row.effects.shared_ritual.is_some()
                && super::primary_transition(row).is_ok_and(|expected| expected == *transition)
        })
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shared_ritual_admits_yakchal_and_bounds_its_repeatable_draws() -> Result<(), String> {
        let source = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::load_for(source.catalogue())?;
        let callback = callbacks
            .iter()
            .find(|row| row.key.ends_with("/awaken-yakchal"))
            .ok_or("missing Yakchal callback")?;
        let ritual = callback
            .effects
            .shared_ritual
            .as_ref()
            .ok_or("missing ritual")?;
        let transition = source
            .catalogue()
            .transition(&callback.key)
            .ok_or("ritual transition")?;
        crate::quest::admission_binding::validate_resolved_world(
            source.catalogue(),
            transition,
            true,
            &callbacks,
        )?;
        assert!(
            crate::quest::admission_binding::validate_resolved_world(
                source.catalogue(),
                transition,
                false,
                &callbacks,
            )
            .is_err()
        );
        let catalogue = source.catalogue();
        let mut previous = catalogue.transitions.clone();
        previous.remove(&callback.key);
        assert_eq!(
            catalogue.definition_hash(&callback.quest),
            Some(crate::quest::definition_hash(
                &callback.quest,
                &catalogue.tracks,
                &previous
            )),
        );
        let seeds = (1..=64).map(|byte| [byte; 32]);
        let mut outcomes = std::collections::BTreeSet::new();
        for seed in seeds {
            outcomes.insert(ritual.consumes(&seed));
            for (index, wave) in ritual.waves.iter().enumerate() {
                let positions: Vec<_> = ritual.positions(&seed, index as u8).collect();
                assert!(positions.len() <= usize::from(wave.attempts));
                assert_eq!(
                    positions,
                    ritual.positions(&seed, index as u8).collect::<Vec<_>>()
                );
                for pos in positions {
                    assert!((ritual.area_min.x..=ritual.area_max.x).contains(&pos.x));
                    assert!((ritual.area_min.y..=ritual.area_max.y).contains(&pos.y));
                    assert_eq!(pos.floor, ritual.area_min.floor);
                }
            }
        }
        assert_eq!(outcomes.len(), 2);
        let mut invalid = callback.clone();
        invalid
            .effects
            .shared_ritual
            .as_mut()
            .ok_or("missing ritual")?
            .cooldown_ms = 0;
        assert!(super::super::validate_callbacks(&[invalid]).is_err());
        Ok(())
    }
}
