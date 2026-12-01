use super::*;
use oteryn_gameplay_foundation::scheduled_events::{
    NEUTRAL_RATE, RAPID_RESPAWN_RATE, current_rates, scale_respawn_delay_micros,
};

const IMPROVED_AREA_RATE: u32 = 200;
// Crystal 201189f8, spawn_monster.cpp:444–448.
const BOOSTED_CREATURE_RATE: u32 = 200;

impl ChannelRuntimeV1 {
    pub(in crate::carrier) fn spawn_definition_timing(
        &self,
        definition: &SpawnDefinition,
        ordinal: usize,
        apply_standalone_daily_boost: bool,
    ) -> Result<spawn::PointTiming, CarrierError> {
        let point = definition.point(ordinal)?;
        let boosted = self
            .daily_boost
            .as_ref()
            .is_some_and(|choice| choice.creature == point.creature_target_identity);
        let rates = current_rates();
        let mut timing = definition.timing(ordinal)?;
        // A World change can project a reward boss onto an ordinary home point.
        if (rates.spawn > NEUTRAL_RATE || rates.rapid_respawn)
            && point.world_change.is_some()
            && self
                .companion_policy(&point.creature_target_identity)
                .is_ok_and(|policy| policy.reward_boss == Some(true))
        {
            timing.respawn_delay_micros = point.respawn_delay_micros;
            return Ok(timing);
        }
        let rate = if rates.rapid_respawn
            && self
                .companion_policies
                .as_ref()
                .is_some_and(|table| table.rapid_respawn_eligible(&point.creature_target_identity))
        {
            let rapid_rate = RAPID_RESPAWN_RATE
                + u32::from(point.cyclopedia_improved) * IMPROVED_AREA_RATE
                + u32::from(boosted) * BOOSTED_CREATURE_RATE;
            timing.respawn_delay_micros =
                scale_respawn_delay_micros(point.respawn_delay_micros, rapid_rate);
            rates.spawn
        } else {
            let daily_bonus = u32::from(boosted && apply_standalone_daily_boost)
                * (BOOSTED_CREATURE_RATE - NEUTRAL_RATE);
            rates.spawn.saturating_add(daily_bonus)
        };
        timing.respawn_delay_micros = scale_respawn_delay_micros(timing.respawn_delay_micros, rate);
        Ok(timing)
    }
}
