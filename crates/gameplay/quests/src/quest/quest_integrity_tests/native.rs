use super::{Finding, TestResult, array_field, finding, indexed_records, repository, text_field};
use crate::quest::QuestStateCatalogue;
use crate::quest::authored_bindings::BoundQuest;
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
    let transitions: Vec<_> = catalogue
        .transitions
        .values()
        .filter(|transition| transition.quest == binding.quest)
        .collect();
    let initial = BTreeMap::new();
    let mut pending = VecDeque::from([initial.clone()]);
    let mut seen = BTreeSet::from([initial]);
    let mut enabled = BTreeSet::new();
    while let Some(state) = pending.pop_front() {
        for &transition in &transitions {
            if let Ok(changes) = catalogue.evaluate(transition, &state, 1_800_000_000) {
                enabled.insert(&transition.key);
                let mut next = state.clone();
                for change in changes {
                    next.insert(change.track, change.after);
                }
                if seen.insert(next.clone()) {
                    pending.push_back(next);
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
