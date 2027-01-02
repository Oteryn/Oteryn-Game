//! A carried detector and a placed probe share one character's survey target.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SurveyArea {
    pub min: Position,
    pub max: Position,
}

impl SurveyArea {
    pub fn contains(self, position: Position) -> bool {
        position.floor == self.min.floor
            && (self.min.x..=self.max.x).contains(&position.x)
            && (self.min.y..=self.max.y).contains(&position.y)
    }

    pub fn size(self) -> u32 {
        (u32::from(self.max.x - self.min.x) + 1) * (u32::from(self.max.y - self.min.y) + 1)
    }

    pub fn position(self, index: u32) -> Position {
        let width = u32::from(self.max.x - self.min.x) + 1;
        Position {
            x: self.min.x + (index % width) as u16,
            y: self.min.y + (index / width) as u16,
            floor: self.min.floor,
        }
    }

    fn valid(self) -> bool {
        self.min.floor == self.max.floor
            && (-15..=0).contains(&self.min.floor)
            && self
                .max
                .x
                .checked_sub(self.min.x)
                .is_some_and(|width| width < 256)
            && self
                .max
                .y
                .checked_sub(self.min.y)
                .is_some_and(|height| height < 256)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SurveyRole {
    Detector,
    Probe,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SurveyTool {
    pub role: SurveyRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_item: Option<String>,
    pub item: String,
    pub target_track: String,
    pub areas: Vec<SurveyArea>,
    pub radius: u8,
}

/// Ground activation keeps the issued instance and its mint provenance.
pub fn deployable(item: &str) -> Option<&'static SurveyTool> {
    static CANDIDATES: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    let candidates = CANDIDATES.get_or_init(|| {
        serde_json::from_slice(include_bytes!(concat!(
            env!("OUT_DIR"),
            "/survey-items.json"
        )))
        .ok()
    });
    if candidates
        .as_ref()
        .is_some_and(|keys| keys.binary_search_by(|key| key.as_str().cmp(item)).is_err())
    {
        return None;
    }
    static TOOLS: std::sync::OnceLock<std::collections::BTreeMap<&str, &SurveyTool>> =
        std::sync::OnceLock::new();
    TOOLS
        .get_or_init(|| {
            super::embedded_callbacks()
                .into_iter()
                .flatten()
                .filter_map(|callback| callback.effects.survey.as_ref())
                .filter(|tool| tool.role == SurveyRole::Probe && tool.active_item.is_some())
                .map(|tool| (tool.item.as_str(), tool))
                .collect()
        })
        .get(item)
        .copied()
}

pub const MAX_TARGET: i64 = 1_i64 << 36;

pub fn encode(position: Position) -> i64 {
    1 + (i64::from(position.x) << 20) + (i64::from(position.y) << 4) - i64::from(position.floor)
}

impl SurveyTool {
    /// The last area is the fallback when the initial detector use is outside
    /// all authored areas. Once calibrated, neither tool selects another area.
    pub fn area(&self, position: Position) -> Option<SurveyArea> {
        self.areas
            .iter()
            .copied()
            .find(|area| area.contains(position))
            .or_else(|| self.areas.last().copied())
    }

    pub fn detects(&self, encoded: i64, at: Position) -> bool {
        let Some(value) = encoded
            .checked_sub(1)
            .filter(|value| (0..MAX_TARGET).contains(value))
        else {
            return false;
        };
        let target = Position {
            x: (value >> 20) as u16,
            y: (value >> 4) as u16,
            floor: -((value & 15) as i8),
        };
        self.areas.iter().any(|area| area.contains(target))
            && at.floor == target.floor
            && at.x.abs_diff(target.x) <= u16::from(self.radius)
            && at.y.abs_diff(target.y) <= u16::from(self.radius)
    }
}

pub(super) fn valid(callback: &Callback, tool: &SurveyTool) -> bool {
    let mut remaining = (*callback.effects).clone();
    remaining.survey = None;
    if tool.role == SurveyRole::Probe && remaining.item_reward_per_use {
        remaining.item_reward = None;
        remaining.item_reward_per_use = false;
    }
    callback.actor_kind == ActorKind::Player
        && callback.trigger == Trigger::Use
        && callback.requires_world_admission
        && !callback.reversible
        && !callback.completes
        && callback.selector.appearance.is_some_and(|id| id > 0)
        && callback.selector.position.is_none()
        && callback.selector.native.is_none()
        && callback.selector.action.is_none()
        && callback.selector.unique.is_none()
        && callback.item_on_target.is_none()
        && callback.offerings.is_empty()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.remote_teleport.is_none()
        && callback.lever.is_none()
        && callback.experience.is_none()
        && callback.item_reward.is_none()
        && callback.operation_count() == 0
        && remaining.is_empty()
        && super::super::valid_quest_key(&tool.item)
        && tool.active_item.as_ref().is_none_or(|active| {
            tool.role == SurveyRole::Probe
                && active != &tool.item
                && active.starts_with("oteryn:item.")
                && super::super::valid_quest_key(active)
        })
        && (1..=32).contains(&tool.radius)
        && (1..=4).contains(&tool.areas.len())
        && tool.areas.iter().all(|area| area.valid())
        && callback.storage.len() == 2
        && callback.storage.iter().any(|track| {
            track.track == tool.target_track
                && track.minimum == 0
                && track.maximum == MAX_TARGET
                && track.set == 0
                && !track.preserve
                && !track.read_only
                && !track.increment
                && !track.at_least
                && track.set_if.is_none()
                && track.add.is_none()
        })
        && callback.track_initials.get(&tool.target_track) == Some(&0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survey_candidates_cover_every_embedded_deployable() -> Result<(), String> {
        let mut probes = 0;
        for tool in super::super::embedded_callbacks()?
            .iter()
            .filter_map(|row| row.effects.survey.as_ref())
        {
            if tool.role == SurveyRole::Probe && tool.active_item.is_some() {
                assert_eq!(deployable(&tool.item), Some(tool));
                probes += 1;
            }
        }
        assert!(probes > 0);
        assert!(deployable("ordinary-ground-item").is_none());
        Ok(())
    }

    #[test]
    fn survey_doubleday_issues_tools_and_credits_vote_after_report() -> Result<(), String> {
        use crate::quest::npc_rules::{
            NpcInventorySnapshot, NpcRuleCatalog, NpcRuleEffect, NpcRuleInput, NpcRuleTrigger,
        };
        use std::collections::BTreeMap;
        let loaded = crate::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let runtime = NpcRuleCatalog::runtime()
            .and_then(|catalogue| {
                catalogue.admitted_for_npc("oteryn:npc.doubleday", loaded.catalogue())
            })
            .map_err(|error| format!("{error:?}"))?
            .ok_or("Doubleday catalogue binding")?;
        let callbacks = super::super::load()?;
        let probe = callbacks
            .iter()
            .find(|callback| {
                callback
                    .effects
                    .survey
                    .as_ref()
                    .is_some_and(|tool| tool.role == SurveyRole::Probe)
            })
            .ok_or("missing probe")?;
        let program = runtime
            .program(&probe.quest)
            .ok_or("missing runtime NPC program")?;
        let previous = crate::quest::published_quest_pins::hash(
            b"8ffb414209f642f1fe046e244768457c3d68225e289eb20720edb38c25c19ed6",
        );
        assert!(
            crate::quest::npc_rules::legacy_defaults(loaded.catalogue(), &probe.quest, &previous)
                .is_some()
        );
        let plan = |message: &str, topic, tracks: &BTreeMap<String, i64>| {
            runtime
                .plan_item_exchange(&NpcRuleInput {
                    npc: "oteryn:npc.doubleday",
                    trigger: NpcRuleTrigger::Say,
                    message,
                    player_name: None,
                    topic,
                    tracks,
                    inventory: &NpcInventorySnapshot::default(),
                    now_epoch_seconds: 1_800_000_000,
                    calendar_month: 1,
                    premium_current: true,
                    level: 100,
                    vocation: "knight",
                    sex: 0,
                    outfits: &BTreeMap::new(),
                })
                .map_err(|error| format!("{error:?}"))?
                .ok_or_else(|| format!("missing plan for {message}/{topic}"))
        };
        let mut tracks = BTreeMap::new();
        let mut topic = 0;
        for message in ["experiment", "yes", "probe", "yes"] {
            let next = plan(message, topic, &tracks)?;
            for change in next.track_changes {
                tracks.insert(change.key, change.after);
            }
            if next.next_topic == 0 {
                for tool in callbacks
                    .iter()
                    .filter(|callback| callback.quest == probe.quest)
                    .filter_map(|callback| callback.effects.survey.as_ref())
                {
                    assert!(next.effects.iter().any(|effect| matches!(effect,
                        NpcRuleEffect::GiveItem { item, .. } if item == &tool.item)));
                }
            }
            topic = next.next_topic;
        }
        let tool = probe.effects.survey.as_ref().ok_or("probe configuration")?;
        let mission = probe
            .storage
            .iter()
            .find(|storage| storage.track != tool.target_track)
            .ok_or("mission")?;
        assert_eq!(tracks.get(&mission.track), Some(&mission.minimum));
        tracks.insert(mission.track.clone(), mission.set);
        for message in ["probe", "exchange", "2", "yes", "exchange", "1", "yes"] {
            let next = plan(message, topic, &tracks)?;
            for change in next.track_changes {
                tracks.insert(change.key, change.after);
            }
            topic = next.next_topic;
        }
        let votes = program
            .document
            .tracks
            .iter()
            .find(|track| track.key.ends_with("/voting_points"))
            .ok_or("votes")?;
        assert_eq!(tracks.get(&votes.key), Some(&1));
        assert_eq!(tracks.get(&mission.track), Some(&-1));
        Ok(())
    }

    #[test]
    fn survey_report_returns_only_available_items_once() -> Result<(), String> {
        use std::collections::BTreeMap;
        let reports = crate::quest::reward_callbacks::load()?
            .into_iter()
            .filter(|row| {
                row.key
                    .starts_with("oteryn:quest-reward/dark-trails-doubleday-probe-report")
            })
            .collect::<Vec<_>>();
        for detector in 0..=2 {
            for printout in 0..=2 {
                let bag = BTreeMap::from([
                    ("oteryn:item.tibia.i21192".to_owned(), detector),
                    ("oteryn:item.tibia.i21301".to_owned(), printout),
                ]);
                let mut eligible = reports
                    .iter()
                    .filter(|row| row.inventory.iter().all(|guard| guard.holds(&bag)));
                let report = eligible.next().ok_or("lost equipment blocked a report")?;
                assert!(eligible.next().is_none());
                assert_eq!(
                    report.take.len(),
                    bag.values().filter(|&&count| count > 0).count()
                );
                for item in &report.take {
                    assert!(bag[&item.item] > 0);
                    assert_eq!(item.count, 1);
                }
                let required = &report.participants[0].storage[0];
                assert_eq!(
                    (required.minimum, required.maximum, required.set),
                    (2, 2, 3)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn survey_uses_same_floor_and_inclusive_chebyshev_radius() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let detector = callbacks
            .iter()
            .filter_map(|callback| callback.effects.survey.as_ref())
            .find(|tool| tool.role == SurveyRole::Detector)
            .ok_or("missing detector")?;
        let probe = callbacks
            .iter()
            .filter_map(|callback| callback.effects.survey.as_ref())
            .find(|tool| tool.role == SurveyRole::Probe)
            .ok_or("missing probe")?;
        let area = detector.areas[0];
        let target = area.position(area.size() - 1);
        assert_eq!(target, area.max);
        assert_eq!(detector.area(target), Some(area));
        let edge = Position {
            x: target.x - u16::from(probe.radius),
            y: target.y - u16::from(probe.radius),
            ..target
        };
        assert!(probe.detects(encode(target), edge));
        assert!(!probe.detects(
            encode(target),
            Position {
                x: edge.x - 1,
                ..edge
            }
        ));
        assert!(!probe.detects(
            encode(target),
            Position {
                floor: edge.floor - 1,
                ..edge
            }
        ));
        assert!(!probe.detects(0, edge));
        Ok(())
    }
}
