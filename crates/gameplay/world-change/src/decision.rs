//! Owned durable representation of the existing native daily decision.
use crate::daily::{DailyWorldChanges, FURY_LAYERS, NIGHTMARE_LAYERS, OrientalTraderTown};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct NativeDecision {
    epoch: u64,
    #[serde(default, skip_serializing_if = "crate::owner::encounters::empty")]
    encounters: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recipes: Option<crate::recipes::Selected>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nomads: Option<crate::variants::NomadCamp>,
    fury_gates: Option<String>,
    fury_exit: String,
    nightmare_isles: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spirit_grounds: Option<crate::rotating_passage::Selection>,
    thawing: bool,
    their_masters_voice: bool,
    oriental_trader: Option<u8>,
    grimvale_full_moon: bool,
    flower_month: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    river_flowing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    down_the_drain: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    seasonal_hatch_date: Option<(u8, u8)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thornfire_stage: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    swamp_fever: Option<crate::owner::ContributionPhase>,
}

impl NativeDecision {
    pub fn capture(day: &DailyWorldChanges) -> Self {
        Self {
            epoch: day.reset_epoch,
            recipes: day.recipes.installed().then_some(day.recipes),
            encounters: day.encounters,
            nomads: day.nomads,
            fury_gates: day.fury_gates.map(str::to_owned),
            fury_exit: day.fury_exit.into(),
            nightmare_isles: day.nightmare_isles.into(),
            spirit_grounds: day.spirit_grounds,
            thawing: day.thawing,
            their_masters_voice: day.their_masters_voice,
            oriental_trader: day.oriental_trader.map(|town| match town {
                OrientalTraderTown::Ankrahmun => 0,
                OrientalTraderTown::Carlin => 1,
                OrientalTraderTown::LibertyBay => 2,
            }),
            grimvale_full_moon: day.grimvale_full_moon,
            flower_month: day.flower_month,
            river_flowing: day.river_flowing,
            down_the_drain: day.down_the_drain,
            seasonal_hatch_date: day.seasonal_hatch_date,
            thornfire_stage: (day.thornfire_stage != 0).then_some(day.thornfire_stage),
            swamp_fever: day.swamp_fever,
        }
    }
    pub fn restore(&self) -> Result<DailyWorldChanges, crate::rules::RuleError> {
        let invalid = crate::rules::RuleError::NativeBinding;
        if self.epoch == 0
            || !self.recipes.unwrap_or_default().validate()
            || !crate::owner::encounters::valid(self.encounters)
            || self
                .fury_gates
                .as_ref()
                .is_some_and(|key| key != &self.fury_exit)
        {
            return Err(invalid);
        }
        let fury_exit = FURY_LAYERS
            .iter()
            .copied()
            .find(|key| *key == self.fury_exit)
            .ok_or(invalid)?;
        let nightmare_isles = NIGHTMARE_LAYERS
            .iter()
            .copied()
            .find(|key| *key == self.nightmare_isles)
            .ok_or(invalid)?;
        let oriental_trader = match self.oriental_trader {
            None => None,
            Some(0) => Some(OrientalTraderTown::Ankrahmun),
            Some(1) => Some(OrientalTraderTown::Carlin),
            Some(2) => Some(OrientalTraderTown::LibertyBay),
            _ => return Err(invalid),
        };
        if self.spirit_grounds.is_some_and(|selection| {
            crate::rotating_passage::passage(crate::rotating_passage::SPIRIT_GROUNDS)
                .and_then(|recipe| recipe.resolve(selection))
                .is_none()
        }) {
            return Err(invalid);
        }
        Ok(DailyWorldChanges {
            recipes: self.recipes.unwrap_or_default(),
            spirit_grounds: self.spirit_grounds,
            reset_epoch: self.epoch,
            encounters: self.encounters,
            nomads: self.nomads,
            fury_gates: self.fury_gates.as_ref().map(|_| fury_exit),
            fury_exit,
            nightmare_isles,
            thawing: self.thawing,
            their_masters_voice: self.their_masters_voice,
            oriental_trader,
            grimvale_full_moon: self.grimvale_full_moon,
            flower_month: self.flower_month,
            river_flowing: self.river_flowing,
            down_the_drain: self.down_the_drain,
            seasonal_hatch_date: self.seasonal_hatch_date,
            swamp_fever: self.swamp_fever,
            stampede: false,
            noodles_anchor: None,
            dog_lady: false,
            noodles_state: None,
            lake_state: Default::default(),
            fire_from_the_earth: false,
            world_counters: false,
            after_ordered_boss: false,
            lumberjack: false,
            thornfire_stage: self.thornfire_stage.unwrap_or_default(),
            poacher_caves: false,
            counter_stages: [0; crate::counter::COUNTER_COUNT],
            counter_generations: [0; crate::counter::COUNTER_COUNT],
            counter_quest_occurrences: [0; crate::counter::COUNTER_COUNT],
            counter_age: [0; crate::counter::COUNTER_COUNT],
            counter_progress: [[0; 3]; crate::counter::COUNTER_COUNT],
            shared_used_sources_mask: 0,
            lightbearer_active: false,
            lightbearer_reward_until_ms: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_native_decisions_round_trip_without_redrawing() -> Result<(), String> {
        for epoch in 1..=64 {
            for (month, day) in [(1, 1), (6, 13), (6, 14), (12, 31)] {
                let original = crate::daily::roll_calendar(&[42; 16], epoch, month, day);
                let captured = NativeDecision::capture(&original);
                let bytes = serde_json::to_vec(&captured).map_err(|error| format!("{error:?}"))?;
                let decoded: NativeDecision =
                    serde_json::from_slice(&bytes).map_err(|error| format!("{error:?}"))?;
                let restored = decoded.restore().map_err(|error| format!("{error:?}"))?;
                assert_eq!(NativeDecision::capture(&restored), captured);
            }
        }
        Ok(())
    }

    #[test]
    fn persisted_native_decisions_reject_invalid_bindings() -> Result<(), String> {
        let original = crate::daily::roll_calendar(&[42; 16], 1, 6, 13);
        let valid = serde_json::to_value(NativeDecision::capture(&original))
            .map_err(|error| format!("{error:?}"))?;
        for (field, value) in [
            ("epoch", serde_json::json!(0)),
            ("fury_exit", serde_json::json!("unregistered-layer")),
            ("fury_gates", serde_json::json!("unregistered-layer")),
            ("nightmare_isles", serde_json::json!("unregistered-layer")),
            ("oriental_trader", serde_json::json!(3)),
        ] {
            let mut corrupted = valid.clone();
            corrupted[field] = value;
            let decoded: NativeDecision =
                serde_json::from_value(corrupted).map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                decoded.restore().err(),
                Some(crate::rules::RuleError::NativeBinding),
                "accepted corrupt {field}"
            );
        }
        let mut unknown = valid;
        unknown["future_field"] = serde_json::json!(true);
        assert!(serde_json::from_value::<NativeDecision>(unknown).is_err());
        Ok(())
    }
}
