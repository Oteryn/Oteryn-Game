//! A temporary cap affects live healing and the vitals projection. Removing
//! it restores capacity only. The Character and Wheel owners retain their maxima.
use super::PlayerSpellState;

pub(super) fn scale(maximum: u32, percent: u8) -> u32 {
    ((u64::from(maximum) * u64::from(percent) / 100) as u32)
        .max(1)
        .min(maximum)
}

impl PlayerSpellState {
    pub fn encounter_health_percent(&self) -> Option<u8> {
        self.health_limit.map(|(_, percent)| percent)
    }

    pub(super) fn unlimited_health(&self) -> u32 {
        self.health_limit
            .map_or(self.facts.max_health, |(max, _)| max)
    }

    pub(super) fn project_health(&mut self, maximum: u32) -> u32 {
        if let Some((full, percent)) = &mut self.health_limit {
            *full = maximum;
            scale(maximum, *percent)
        } else {
            maximum
        }
    }

    pub fn set_encounter_health_percent(&mut self, percent: Option<u8>) -> bool {
        if percent == self.encounter_health_percent()
            || matches!(percent, Some(0 | 100..))
            || self.advance_batch_revision().is_err()
        {
            return false;
        }
        let full = self.unlimited_health();
        self.health_limit = percent.map(|p| (full, p));
        self.facts.max_health = self.project_health(full);
        self.health = self.health.min(self.facts.max_health);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CharacterCastFacts, PlayerSpellState, Vocation};

    #[test]
    fn temporary_cap_replays_without_stacking_or_granting_health() -> Result<(), String> {
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Knight,
                level: 100,
                magic_level: 5,
                max_health: 1000,
                max_mana: 100,
                max_soul: 100,
            },
            0,
            0,
        )
        .ok_or("player")?;
        assert!(!state.set_encounter_health_percent(Some(0)));
        assert!(state.set_encounter_health_percent(Some(40)));
        assert!(!state.set_encounter_health_percent(Some(40)));
        assert_eq!(state.saved_vitals(), Some((400, 100)));
        state
            .apply_wheel_maximum_bonus(100, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(state.vitals().max_health, 440);
        assert!(state.set_encounter_health_percent(None));
        assert_eq!((state.vitals().max_health, state.health), (1100, 400));
        assert!(!state.set_encounter_health_percent(None));
        Ok(())
    }
}
