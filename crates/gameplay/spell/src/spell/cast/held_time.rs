//! The time that a Channel stood still for its save does not count for a player.

use super::PlayerSpellState;

impl PlayerSpellState {
    /// The last `by_us` before `now_us` passed in a hold: conditions, regeneration, worn items and
    /// the windows of spells go on where they stood. A cooldown that ran out meanwhile hurts
    /// nobody, and Premium ends by the calendar.
    pub fn shift_held_time(&mut self, by_us: u64, now_us: u64) {
        let (by_ms, now_ms) = (by_us / 1_000, now_us / 1_000);
        self.conditions.shift_held_time(by_us, now_us);
        if let Some(next) = &mut self.regeneration_next_tick_us {
            *next = next.saturating_add(by_us);
        }
        for wear in &mut self.equipped_wear {
            let by_ms = by_ms.min(now_ms.saturating_sub(wear.started_at_ms));
            wear.started_at_ms = wear.started_at_ms.saturating_add(by_ms);
            wear.deadline_ms = wear.deadline_ms.saturating_add(by_ms);
        }
        for clock in &mut self.equipped_regeneration {
            if let Some(at) = &mut clock.wear_at_ms {
                *at = at.saturating_add(by_ms.min(now_ms.saturating_sub(*at)));
            }
        }
        if let Some(field) = &mut self.divine_empowerment {
            field.expires_micros = field.expires_micros.saturating_add(by_us);
            field.next_poll_micros = field.next_poll_micros.saturating_add(by_us);
        }
        if let Some(window) = &mut self.soul_window {
            window.shift(by_us);
        }
        if let Some(monk) = &mut self.monk {
            monk.shift_forced(by_us);
        }
        if let Some((until, _)) = &mut self.wheel_sanctuary {
            *until = until.saturating_add(by_us);
        }
        if let Some(until) = &mut self.wheel_focus_until {
            *until = until.saturating_add(by_us);
        }
        self.virtue_party.1 = self.virtue_party.1.saturating_add(by_us);
    }
}

#[cfg(test)]
mod tests {
    use super::super::EquippedWear;
    use super::PlayerSpellState;
    use crate::spell::Vocation;
    use crate::spell::cast::CharacterCastFacts;

    #[test]
    fn a_worn_item_wears_nothing_in_a_hold() -> Result<(), &'static str> {
        let facts = CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 8,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        };
        let mut state = PlayerSpellState::new(facts, 0, 0).ok_or("state")?;
        let wear = EquippedWear::new([1; 16], 0, 5_000, std::sync::Arc::default());
        state.install_equipped_wear(vec![wear]);
        assert_eq!(
            state.equipped_remaining_ms(&[1; 16], 3_000_000),
            Some(2_000)
        );
        state.shift_held_time(10_000_000, 13_000_000);
        assert_eq!(
            state.equipped_remaining_ms(&[1; 16], 13_000_000),
            Some(2_000)
        );
        Ok(())
    }
}
