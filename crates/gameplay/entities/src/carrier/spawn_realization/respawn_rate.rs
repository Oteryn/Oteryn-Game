use super::{CarrierError, ChannelRuntimeV1, SpawnPointDefinition};
use oteryn_gameplay_foundation::scheduled_events::{
    NEUTRAL_RATE, current_rates, scale_respawn_delay_micros,
};
use std::time::Instant;

// TibiaWiki: Cyclopedia § Improved Respawn Rate and Boosted Creature.
const AREA_FACTOR: u32 = 2;
const BOOSTED_CREATURE_RATE: u32 = 2 * NEUTRAL_RATE;

impl ChannelRuntimeV1 {
    pub fn install_competitive_respawn(
        &mut self,
        modifier: Option<(u32, Instant)>,
    ) -> Result<(), CarrierError> {
        self.owner_fence()?;
        self.competitive_respawn = modifier;
        Ok(())
    }

    pub(in crate::carrier) fn seasonal_spawn_rate(&self, rate: u32) -> u32 {
        rate.saturating_mul(u32::from(self.seasonal_respawn_multiplier))
    }

    pub(super) fn home_spawn_delay(&self, point: &SpawnPointDefinition) -> u64 {
        let event_rate = current_rates().spawn;
        let trial_rate = self
            .competitive_respawn
            .filter(|(_, until)| Instant::now() < *until)
            .map_or(NEUTRAL_RATE, |(rate, _)| rate);
        // Bundle bosses and raids have separate owners. A World change can
        // also project a reward boss onto an existing home point.
        if (self.seasonal_spawn_rate(event_rate) > NEUTRAL_RATE || trial_rate > NEUTRAL_RATE)
            && point.world_change.is_some()
            && self
                .companion_policy(&point.creature_target_identity)
                .is_ok_and(|policy| policy.reward_boss == Some(true))
        {
            return point.respawn_delay_micros;
        }
        let boosted = self
            .daily_boost
            .as_ref()
            .is_some_and(|choice| choice.creature == point.creature_target_identity);

        let area_factor = if point.cyclopedia_improved {
            AREA_FACTOR
        } else {
            1
        };
        if event_rate > NEUTRAL_RATE {
            // TibiaWiki: Rapid Respawn Events adds the full active factors
            // (5× + 2× = 7× in an improved area).
            let area_rate = if point.cyclopedia_improved {
                area_factor * NEUTRAL_RATE
            } else {
                0
            };
            let boost_rate = if boosted { BOOSTED_CREATURE_RATE } else { 0 };
            let rate = event_rate.saturating_add(area_rate + boost_rate);
            let delay = scale_respawn_delay_micros(
                point.respawn_delay_micros,
                self.seasonal_spawn_rate(rate),
            );
            return scale_respawn_delay_micros(delay, trial_rate);
        }

        let delay = point.respawn_delay_micros / u64::from(area_factor);
        let delay = if boosted {
            scale_respawn_delay_micros(delay, BOOSTED_CREATURE_RATE)
        } else {
            delay
        };
        scale_respawn_delay_micros(
            scale_respawn_delay_micros(delay, self.seasonal_spawn_rate(event_rate)),
            trial_rate,
        )
    }
}
