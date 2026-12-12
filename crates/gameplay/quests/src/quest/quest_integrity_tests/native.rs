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
