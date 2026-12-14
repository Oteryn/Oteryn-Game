use super::{Finding, TestResult, array_field, finding, indexed_records, repository, text_field};
use crate::quest::authored_bindings::BoundQuest;
use crate::quest::{QuestComparison, QuestStateCatalogue};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub(super) struct Content {
    definitions: BTreeSet<String>,
}

impl Content {
    pub(super) fn load(items: BTreeSet<String>) -> TestResult<Self> {
        let mut definitions = items;
        for (index, pointer) in [
            (
                "content/creatures/definitions/index.json",
                "/definition/identity/key",
            ),
            (
                "content/npcs/definitions/index.json",
                "/declaration/identity/key",
            ),
        ] {
            indexed_records(index, |row| {
                definitions.insert(text_field(row, pointer)?.to_owned());
                Ok(())
            })?;
        }
        let supplemental: Value = serde_json::from_slice(&std::fs::read(
            repository().join("content/creatures/definitions/spell-native-profiles.json"),
        )?)?;
        for row in array_field(&supplemental, "/records")? {
            definitions.insert(text_field(row, "/profile/target/key")?.to_owned());
        }
        Ok(Self { definitions })
    }

    pub(super) fn check(&self, owner: &str, value: &Value, findings: &mut Vec<Finding>) {
        match value {
            Value::Array(entries) => {
                for entry in entries {
                    self.check(owner, entry, findings);
                }
            }
            Value::Object(fields) => {
                for (name, field) in fields {
                    // Donor citations are not arguments to a live content lookup.
                    if name != "source" && name != "sources" {
                        self.check(owner, field, findings);
                    }
                }
            }
            Value::String(key)
                if ["oteryn:item.", "oteryn:creature.", "oteryn:npc."]
                    .iter()
                    .any(|prefix| key.starts_with(prefix))
                    && !self.definitions.contains(key) =>
            {
                findings.push(finding(
                    "unknown-native-reference",
                    format!("{owner}/{key}"),
                ));
            }
            _ => {}
        }
    }
}

pub(super) fn check_tracks(
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) {
    for track in &binding.tracks {
        if !catalogue.track(&track.key).is_some_and(|lowered| {
            lowered.quest == binding.quest
                && (lowered.initial, lowered.min, lowered.max)
                    == (track.initial, track.minimum, track.maximum)
        }) {
            findings.push(finding("storage-owner-or-bounds", &track.key));
        }
    }
}

// Explore the storage projection of the compiled catalogue. Physical ingress
// and operation-specific predicates require a dispatch journey.
pub(super) fn check_stage_reachability(
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) -> TestResult {
    let mut by_stage = BTreeMap::new();
    for stage in &binding.stages {
        if stage.is_native_encounter() {
            continue;
        }
        let mut keys = Vec::new();
        for declared in stage.transitions(&binding.quest)? {
            if catalogue.transition(&declared.key).is_some() {
                keys.push(declared.key);
            } else {
                findings.push(finding(
                    "unmounted-transition",
                    format!("{}/{}", stage.key, declared.key),
                ));
            }
        }
        by_stage.insert(&stage.key, keys);
    }
    let candidates: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == binding.quest)
        .collect();
    // Project out independent legacy side quests. Include all writers of a
    // relevant track and recursively include every operand needed by a writer.
    let mut tracks: BTreeSet<_> = binding.tracks.iter().map(|track| &track.key).collect();
    loop {
        let before = tracks.len();
        for transition in &candidates {
            if transition
                .effects
                .iter()
                .any(|effect| tracks.contains(&effect.track))
            {
                tracks.extend(transition.effects.iter().map(|effect| &effect.track));
            }
        }
        if tracks.len() == before {
            break;
        }
    }
    let transitions: Vec<_> = candidates
        .into_iter()
        .filter(|transition| {
            by_stage
                .values()
                .flatten()
                .any(|key| *key == transition.key)
                || transition
                    .effects
                    .iter()
                    .any(|effect| tracks.contains(&effect.track))
        })
        .collect();
    let initial = (BTreeMap::new(), 1_800_000_000_i64);
    let mut pending = VecDeque::from([initial.clone()]);
    let mut seen = BTreeSet::from([initial]);
    let mut enabled = BTreeSet::new();
    while let Some((state, now)) = pending.pop_front() {
        for &transition in &transitions {
            let earliest = transition.effects.iter().fold(now, |earliest, effect| {
                let value = state
                    .get(&effect.track)
                    .copied()
                    .or_else(|| catalogue.track(&effect.track).map(|track| track.initial))
                    .unwrap_or_default();
                match effect.from {
                    QuestComparison::ElapsedAtLeast(seconds) => {
                        earliest.max(value.saturating_add(seconds))
                    }
                    QuestComparison::ElapsedLessThan(_) => earliest.max(value),
                    _ => earliest,
                }
            });
            if let Ok(changes) = catalogue.evaluate(transition, &state, earliest) {
                enabled.insert(&transition.key);
                let mut next = state.clone();
                for change in changes {
                    if catalogue
                        .track(&change.track)
                        .is_some_and(|track| track.initial == change.after)
                    {
                        next.remove(&change.track);
                    } else {
                        next.insert(change.track, change.after);
                    }
                }
                if seen.insert((next.clone(), earliest)) {
                    pending.push_back((next, earliest));
                }
            }
        }
        if by_stage.values().flatten().all(|key| enabled.contains(key)) {
            return Ok(());
        }
        if seen.len() > 10_000 {
            findings.push(finding("storage-graph-state-limit", &binding.quest));
            return Ok(());
        }
    }
    for (stage, keys) in by_stage {
        for key in keys {
            if !enabled.contains(&key) {
                findings.push(finding(
                    "unreachable-native-transition",
                    format!("{stage}/{key}"),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check_admission_and_rewards(
    recipe: &Value,
    binding: &BoundQuest,
    catalogue: &QuestStateCatalogue,
    findings: &mut Vec<Finding>,
) -> TestResult {
    use crate::quest::authored_bindings::Trigger;

    let first = recipe["stages"]
        .as_array()
        .and_then(|stages| stages.first())
        .ok_or("recipe start stage")?;
    if let Some(stage) = binding
        .stages
        .iter()
        .find(|stage| first["key"] == stage.key)
    {
        let requirements = &recipe["requirements"];
        let wanted_level = requirements["min_level"]
            .as_u64()
            .ok_or("recipe minimum level")?;
        let wanted_premium = requirements["premium"]
            .as_bool()
            .ok_or("recipe premium gate")?;
        let wanted_promotion = requirements["prerequisites"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|requirement| requirement == "Vocation promotion");
        let level = u64::from(
            binding
                .admission
                .as_ref()
                .map_or(0, |gate| gate.minimum_level),
        );
        let premium = binding.admission.as_ref().is_some_and(|gate| gate.premium);
        let mut check = |local_level: u32, local_premium, promotion| {
            let level = level.max(u64::from(local_level));
            if level.max(1) != wanted_level.max(1) {
                findings.push(finding("entry-level-mismatch", &stage.key));
            }
            if (premium || local_premium) != wanted_premium {
                findings.push(finding("entry-premium-mismatch", &stage.key));
            }
            if promotion != wanted_promotion {
                findings.push(finding("entry-vocation-promotion-mismatch", &stage.key));
            }
        };
        match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => {
                let initial = BTreeMap::new();
                let alternate_openings = alternatives.iter().filter(|alternative| {
                    // A stage may also bundle its later check-ins. Only alternatives
                    // open at initial progress can bypass the primary entry gate.
                    catalogue
                        .transition(&alternative.key)
                        .is_some_and(|transition| {
                            catalogue
                                .evaluate(transition, &initial, 1_800_000_000)
                                .is_ok()
                        })
                        && alternative.requires.iter().all(|requirement| {
                            catalogue
                                .track(&requirement.track)
                                .is_none_or(|track| track.quest != binding.quest)
                                || requirement.holds(catalogue, &initial)
                        })
                });
                for callback in std::iter::once(callback.as_ref()).chain(alternate_openings) {
                    check(
                        callback.minimum_level.unwrap_or_default().max(
                            callback
                                .requirements
                                .as_ref()
                                .map_or(0, |requirements| requirements.min_level),
                        ),
                        callback.requires_premium
                            || callback
                                .requirements
                                .as_ref()
                                .is_some_and(|requirements| requirements.premium),
                        false,
                    );
                }
            }
            Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                let character = callback.character_requirements.as_ref();
                let admission = callback.admission.as_ref();
                check(
                    callback.minimum_level.unwrap_or_default(),
                    callback.requires_premium
                        || callback.premium_required
                        || character.is_some_and(|gate| gate.premium)
                        || admission.is_some_and(|gate| gate.premium),
                    character.is_some_and(|gate| gate.promoted)
                        || admission.is_some_and(|gate| gate.promotion),
                );
            }
            _ => check(0, false, false),
        }
    }
    if recipe["repeat"]["kind"] == "once" {
        for stage in binding.stages.iter().filter(|stage| stage.completes) {
            let recurring_payout = match &stage.trigger {
                Trigger::NpcDialogue {
                    callback,
                    alternatives,
                } => std::iter::once(callback.as_ref())
                    .chain(alternatives)
                    .any(recurring_item_payout),
                Trigger::CarriedUse { callback } => recurring_item_payout(callback),
                Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                    callback.effects.item_reward_per_use
                        || callback.effects.item_reward_cycle.is_some()
                }
                _ => false,
            };
            if recurring_payout {
                findings.push(finding("recurring-once-only-terminal-reward", &stage.key));
            }
        }
    }
    Ok(())
}

fn recurring_item_payout(callback: &crate::quest::reward_callbacks::RewardCallback) -> bool {
    (callback.give.is_some() || !callback.weighted_rewards.is_empty())
        && (callback.repeatable
            || callback.per_occurrence_mint
            || callback.is_paid_exchange()
            || callback.counter.is_some())
}
