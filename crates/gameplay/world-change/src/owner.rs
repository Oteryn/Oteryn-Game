//! Shared rules for the existing reset/event owner. Channel effects remain in map/daily.
pub mod civic;
use serde::Deserialize;
use std::sync::OnceLock;
pub mod creature_cycle;
pub mod encounters;
pub mod seasonal;
pub mod timed_hatch;

use crate::daily::DailyWorldChanges;

/// Authored evidence/hold inventory. Held source recipes are never selection inputs.
pub const CATALOGUE_JSON: &str =
    include_str!("../../../../content/encounters/world-changes/owner-catalogue.json");

/// Resource bookkeeping only. A quest must fence and debit its resource in the same
/// transaction; a tally alone never grants transport, rewards or activation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionKind {
    Coal,
    Corpses,
    Medicine,
    Votes,
}

impl ContributionKind {
    pub fn key(self) -> &'static str {
        match self {
            Self::Coal => "coal",
            Self::Corpses => "corpses",
            Self::Medicine => "medicine",
            Self::Votes => "votes",
        }
    }
}

pub fn add_contribution(tally: u64, amount: u32) -> Option<u64> {
    (amount > 0)
        .then(|| tally.checked_add(u64::from(amount)))
        .flatten()
}

/// A funded service opens for the reset immediately after its collection epoch.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContributionBinding {
    pub resource: ContributionKind,
    pub item: String,
    pub npc: String,
    pub keyword: String,
    pub goal: std::num::NonZeroU32,
}

impl ContributionBinding {
    pub fn accepted(&self, tally: u64, carried: u32) -> u32 {
        self.goal
            .get()
            .saturating_sub(u32::try_from(tally).unwrap_or(u32::MAX))
            .min(carried)
    }

    pub fn funded(&self, tally: u64) -> bool {
        tally >= u64::from(self.goal.get())
    }

    pub fn funding_epoch(reset_epoch: u64) -> Option<u64> {
        reset_epoch.checked_sub(1)
    }
}

/// Qualified contribution policies share the World tally. Their effects are
/// either a funded transport service or a saved-day phase.
pub enum ContributionPolicy {
    Service(ContributionBinding),
    Phase(ContributionRule),
}

fn contributions() -> &'static [(String, ContributionPolicy)] {
    static POLICIES: OnceLock<Vec<(String, ContributionPolicy)>> = OnceLock::new();
    POLICIES.get_or_init(|| {
        let Ok(catalogue) = serde_json::from_str::<serde_json::Value>(CATALOGUE_JSON) else {
            return Vec::new();
        };
        catalogue["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["status"] == "QUALIFIED")
            .filter_map(|entry| {
                let key = entry["key"].as_str()?.to_owned();
                let policy = if entry["trigger"]["kind"] == "shared_item_contribution" {
                    ContributionPolicy::Service(
                        serde_json::from_value(entry["binding"].clone()).ok()?,
                    )
                } else {
                    ContributionPolicy::Phase(
                        serde_json::from_value(entry.get("contribution")?.clone()).ok()?,
                    )
                };
                Some((key, policy))
            })
            .collect()
    })
}

pub fn contribution_policy(key: &str) -> Option<&'static ContributionPolicy> {
    contributions()
        .iter()
        .find_map(|(change, policy)| (change == key).then_some(policy))
}

pub fn contribution_for_npc(npc: &str) -> Option<&'static ContributionBinding> {
    contributions().iter().find_map(|(_, policy)| match policy {
        ContributionPolicy::Service(binding) if binding.npc == npc => Some(binding),
        _ => None,
    })
}

#[cfg(test)]
mod contribution_service_tests {
    use super::*;

    #[test]
    fn steamship_world_funding_caps_debit_and_opens_on_following_epoch() -> Result<(), &'static str>
    {
        let binding = contribution_for_npc("oteryn:npc.junkar_thais").ok_or("Steamship binding")?;
        let goal = u64::from(binding.goal.get());
        assert_eq!(binding.accepted(goal - 1, 100), 1);
        assert_eq!(binding.accepted(goal, 100), 0);
        assert_eq!(binding.accepted(u64::MAX, 100), 0);
        assert_eq!(binding.accepted(0, 0), 0);
        assert!(!binding.funded(goal - 1));
        assert!(binding.funded(goal));
        assert_eq!(ContributionBinding::funding_epoch(0), None);
        assert_eq!(ContributionBinding::funding_epoch(1), Some(0));
        assert_eq!(ContributionBinding::funding_epoch(2), Some(1));
        Ok(())
    }
}

/// Selects a saved-day phase from the retiring day's custody-backed tally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContributionPhase {
    BelowThreshold,
    Funded,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContributionRule {
    pub resource: ContributionKind,
    pub item: String,
    pub drop_creature: String,
    pub threshold: std::num::NonZeroU64,
}

pub fn contribution_rule(key: &str) -> Option<&'static ContributionRule> {
    match contribution_policy(key)? {
        ContributionPolicy::Phase(rule) => Some(rule),
        ContributionPolicy::Service(_) => None,
    }
}

impl ContributionRule {
    pub fn suppresses_loot(&self, phase: Option<ContributionPhase>) -> bool {
        phase == Some(ContributionPhase::Funded)
    }

    pub fn phase(&self, tally: u64) -> ContributionPhase {
        if tally >= self.threshold.get() {
            ContributionPhase::Funded
        } else {
            ContributionPhase::BelowThreshold
        }
    }
}

#[cfg(test)]
mod contribution_tests {
    use super::*;

    #[test]
    fn swamp_fever_retires_at_threshold_and_returns_after_an_unfunded_day() -> Result<(), String> {
        let rule = contribution_rule("swamp_fever").ok_or("missing swamp fever policy")?;
        let mut day = DailyWorldChanges::roll(1, 6, 13, |_| 0);
        assert!(!is_active(&day, "swamp_fever"));
        let threshold = rule.threshold.get();
        day.swamp_fever = Some(rule.phase(threshold - 1));
        assert!(is_active(&day, "swamp_fever"));
        assert!(!rule.suppresses_loot(day.swamp_fever));
        let gates = crate::bindings::raid_requirements().map_err(|_| "invalid raid gates")?;
        assert_eq!(
            gates
                .get("raid:venore.feverishcitizens")
                .map(String::as_str),
            Some("swamp_fever")
        );
        day.swamp_fever = Some(rule.phase(threshold));
        assert!(!is_active(&day, "swamp_fever"));
        assert!(rule.suppresses_loot(day.swamp_fever));
        day.swamp_fever = Some(rule.phase(0));
        assert!(is_active(&day, "swamp_fever"));
        Ok(())
    }
}

/// Annual UTC calendar window, inclusive start and exclusive end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeasonalWindow {
    pub start: (u8, u8),
    pub end: (u8, u8),
}

impl SeasonalWindow {
    pub fn contains(self, month: u8, day: u8) -> bool {
        let valid = |(m, d): (u8, u8)| {
            (1..=12).contains(&m)
                && d > 0
                && d <= match m {
                    2 => 29,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                }
        };
        let date = (month, day);
        valid(date)
            && valid(self.start)
            && valid(self.end)
            && if self.start <= self.end {
                self.start <= date && date < self.end
            } else {
                self.start <= date || date < self.end
            }
    }
}

/// Only donor-backed, physically composed daily changes can qualify an active gate.
/// Unknown/held keys fail closed, including the requested incomplete quest titles.
pub fn is_active(day: &DailyWorldChanges, key: &str) -> bool {
    if day.reset_epoch == 0 {
        return false;
    }
    if let Some(camp) = key.strip_prefix("nomads/") {
        return day.nomads.is_some_and(|selected| selected.key() == camp);
    }
    if let Some((key, creature)) = key.split_once("_population_") {
        return day
            .spirit_grounds_binding()
            .is_some_and(|(passage, _, active)| {
                passage.key == key && active.strip_prefix("oteryn:creature.") == Some(creature)
            });
    }
    if let Some((key, stage)) = key.rsplit_once('@') {
        return crate::counter::CounterKind::from_key(key).is_some_and(|kind| {
            counter_admitted(kind)
                && (kind != crate::counter::CounterKind::TheirMastersVoice
                    || day.their_masters_voice)
                && day.counter_enabled(kind)
                && stage
                    .parse::<u8>()
                    .is_ok_and(|stage| stage > 0 && day.counter_stages[kind.index()] == stage)
        });
    }
    if key != "their_masters_voice"
        && let Some(kind) = crate::counter::CounterKind::from_key(key)
    {
        if !day.counter_enabled(kind) || !counter_admitted(kind) {
            return false;
        }
        return match kind {
            crate::counter::CounterKind::FireEarth => day.counter_stages[kind.index()] == 1,
            crate::counter::CounterKind::FireFeathered => day.counter_stages[kind.index()] == 3,
            crate::counter::CounterKind::Thornfire => day.thornfire_stage == crate::phase::BURNING,
            crate::counter::CounterKind::Overhunting => day.counter_stages[kind.index()] == 2,
            crate::counter::CounterKind::DemonWars => {
                (1..=5).contains(&day.counter_stages[kind.index()])
            }
            _ => (1..=3).contains(&day.counter_stages[kind.index()]),
        };
    }
    if let Some(encounter) = encounters::definitions()
        .iter()
        .find(|entry| entry.key == key)
    {
        return encounter.is_open(day.encounters);
    }
    match key {
        "nomads" => day.nomads.is_some(),
        "spirit_grounds" => day.spirit_grounds_binding().is_some(),
        "thawing" => day.thawing,
        "their_masters_voice" => day.their_masters_voice,
        "oriental_trader" => day.oriental_trader.is_some(),
        "grimvale" => day.grimvale_full_moon,
        "stampede" => day.stampede,
        "river_runs_deep" => day.river_flowing == Some(true),
        "twisted_waters" => day.lake_state != crate::contribution::LakeState::Clean,
        crate::escort::NOODLES_CHANGE => day.noodles_anchor.is_some(),
        "swamp_fever" => day.swamp_fever == Some(ContributionPhase::BelowThreshold),
        "down_the_drain" => day.down_the_drain == Some(true),
        // Preserve main's independently admitted, epoch-bound static layers.
        "fury_gates" => day.fury_gates.is_some(),
        key if crate::daily::FURY_LAYERS.contains(&key) => {
            crate::bindings::NativeBindings::compile(day)
                .is_ok_and(|bindings| bindings.admits_entry_layer(key))
        }
        key if timed_hatch::events().iter().any(|event| {
            event.key == key
                && day
                    .seasonal_hatch_date
                    .is_some_and(|date| event.active(date))
        }) =>
        {
            true
        }
        // Flower Month's waves are still held; the NPC alone is not completion.
        _ => false,
    }
}

/// Lines for the two native announcement surfaces, keyed by the daily change.
pub struct DailyAnnouncement {
    pub key: &'static str,
    pub board: &'static str,
    pub towncryer: &'static str,
}

const DAILY_ANNOUNCEMENTS: &[DailyAnnouncement] = &[
    // Thawing clues follow Crystal 201189f, world_board.lua:29–30 and npc/towncryer.lua:40.
    DailyAnnouncement {
        key: "thawing",
        board: "A thaw near Svargrond has exposed rare ice flowers. The mammoths have grown restless as the snow recedes.",
        towncryer: "News from Svargrond! The retreating snow has uncovered ice flowers. Look for them before the thaw ends, and save any seeds you find for planting.",
    },
];

pub fn daily_announcements(
    day: &DailyWorldChanges,
) -> impl Iterator<Item = &'static DailyAnnouncement> {
    DAILY_ANNOUNCEMENTS
        .iter()
        .filter(|entry| is_active(day, entry.key))
}

/// Content admission is independent of a persisted progress counter. Held mechanics
/// can accumulate test/upgrade state but cannot produce a physical activation.
pub fn counter_admitted(kind: crate::counter::CounterKind) -> bool {
    static KEYS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(CATALOGUE_JSON) else {
            return Vec::new();
        };
        value["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| entry["status"] == "QUALIFIED")
            .filter_map(|entry| entry["key"].as_str().map(str::to_owned))
            .collect()
    })
    .iter()
    .any(|key| key == kind.key())
}

#[cfg(test)]
mod imported_layer_tests {
    use super::*;

    #[test]
    fn daily_announcements_follow_the_committed_thawing_flag() {
        let mut day = DailyWorldChanges::roll(1, 6, 13, |_| 0);
        assert_eq!(
            daily_announcements(&day)
                .map(|entry| entry.key)
                .collect::<Vec<_>>(),
            ["thawing"],
        );
        day.thawing = false;
        assert_eq!(daily_announcements(&day).count(), 0);
        day.thawing = true;
        day.reset_epoch = 0;
        assert_eq!(daily_announcements(&day).count(), 0);
    }

    #[test]
    fn m01b_exact_fury_entry_requires_selected_city_and_committed_epoch() {
        let mut day = DailyWorldChanges::roll(1, 6, 13, |_| 0);
        day.fury_exit = "fury_gates/thais";
        day.fury_gates = Some(day.fury_exit);
        assert!(is_active(&day, "fury_gates/thais"));
        assert!(!is_active(&day, "fury_gates/venore"));
        assert!(!is_active(&day, "fury_gates/unknown"));
        day.fury_gates = None;
        assert!(
            !is_active(&day, "fury_gates/thais"),
            "retained exit is not an entrance"
        );
        day.fury_gates = Some(day.fury_exit);
        day.reset_epoch = 0;
        assert!(!is_active(&day, "fury_gates/thais"));
    }
}

#[cfg(test)]
#[test]
fn spider_nest_reset_opens_and_closes_with_its_own_draw() {
    let open = DailyWorldChanges::roll(1, 1, 1, |_| 0);
    let sealed = DailyWorldChanges::roll(2, 1, 1, |purpose| {
        if purpose == "spider_nest" {
            u64::MAX
        } else {
            0
        }
    });
    assert!(is_active(&open, "spider_nest"));
    assert!(!is_active(&sealed, "spider_nest"));
}

#[cfg(test)]
#[path = "owner/seasonal_tests.rs"]
mod seasonal_tests;

#[cfg(test)]
mod creature_cycle_tests {
    use super::creature_cycle::{Cycle, HORSE_STATION};

    #[test]
    fn horse_station_cycle_returns_expire_and_move_between_waves() {
        let rule = HORSE_STATION;
        let normal = Cycle::default();
        let start = 1_000;
        assert_eq!(normal.paid_start(rule, start, rule.start_roll), normal);
        let escaped = normal.paid_start(rule, start, rule.start_roll - 1);
        assert_eq!(escaped.paid_start(rule, start + 1, 0), escaped);
        assert_eq!(normal.wave(rule, start), None);
        assert_eq!(escaped.wave(rule, start), Some(0));
        assert_eq!(escaped.wave(rule, start + rule.wave_ms - 1), Some(0));
        assert_eq!(escaped.wave(rule, start + rule.wave_ms), Some(1));
        assert_eq!(escaped.wave(rule, start + rule.duration_ms), None);
        assert_eq!(escaped.expire(rule, start + rule.duration_ms - 1), escaped);
        assert_eq!(
            escaped.expire(rule, start + rule.duration_ms),
            escaped.close()
        );
        assert_eq!(escaped.stable_entry(rule, start, 1), escaped);
        let restored = escaped.stable_entry(rule, start, 0);
        assert_eq!(restored.wave(rule, start), None);
        assert!(restored.generation > escaped.generation);
        assert_eq!(restored.stable_entry(rule, start, 0), restored);
    }
}
