//! Native Drome wave fixture shared by the Dispatch scenario and the policy regression.
use super::{CompiledCreaturePolicies, ConditionType};
use crate::content::{
    ProjectV2AuthoringProfile, ProjectV2AuthoringProfileData, ProjectV2CandidateValue,
    validate_native_gameplay_profile,
};
use std::collections::BTreeSet;

const CANDIDATES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/reference/content-prep/arena-rules-content-1/admission-evidence/tibiadrome-creature-candidates.json"
));

pub fn fixture_policies(
    original: &CompiledCreaturePolicies,
) -> Result<CompiledCreaturePolicies, Box<dyn std::error::Error>> {
    let base = original
        .policies()
        .iter()
        .find(|row| row.definition_key == "oteryn:creature.rat");
    let candidates: Vec<ProjectV2AuthoringProfile> = serde_json::from_str(CANDIDATES)?;
    assert_eq!(candidates.len(), 5);
    let mut candidate_keys = BTreeSet::new();
    let mut missing = Vec::new();
    for candidate in &candidates {
        validate_native_gameplay_profile(candidate).map_err(|error| format!("{error:?}"))?;
        let ProjectV2AuthoringProfileData::Creature(profile) = &candidate.data else {
            return Err("Drome creature candidate".into());
        };
        let key = &candidate.target.key;
        assert!(
            candidate_keys.insert(key),
            "duplicate Drome candidate {key}"
        );
        if original
            .policies()
            .iter()
            .any(|row| &row.definition_key == key)
        {
            continue;
        }
        // Older artifacts need synthetic speed and appearance for this fixture.
        let mut row = base.ok_or("fixture rat policy")?.as_ref().clone();
        let bool_fact = |path: &str| -> Result<bool, Box<dyn std::error::Error>> {
            profile
                .fields
                .iter()
                .find_map(|field| match &field.value {
                    ProjectV2CandidateValue::Boolean(value) if field.field_path == path => {
                        Some(*value)
                    }
                    _ => None,
                })
                .ok_or_else(|| format!("missing Drome boolean fact {path}").into())
        };
        row.definition_key.clone_from(key);
        row.definition_revision
            .clone_from(&candidate.target.revision);
        row.display_name = row.definition_key.clone();
        row.maximum_health = i64::try_from(profile.health.ok_or("Drome base HP")?)?;
        row.flags.illusionable = bool_fact("oteryn:creature.flags.illusionable")?;
        row.summonable = bool_fact("oteryn:creature.summoning.summonable")?;
        row.convinceable = bool_fact("oteryn:creature.summoning.convinceable")?;
        row.mana_cost = None;
        row.condition_immunities.clear();
        if bool_fact("oteryn:creature.condition_immunities.paralysis")? {
            row.condition_immunities.push(ConditionType::Paralysis);
        }
        missing.push(row);
    }
    if missing.is_empty() {
        return Ok(original.clone());
    }
    let rows = original
        .policies()
        .iter()
        .map(|row| row.as_ref().clone())
        .chain(missing)
        .collect();
    CompiledCreaturePolicies::from_active_artifact(original.source_digest(), rows)
        .map_err(|error| format!("{error:?}").into())
}

#[cfg(test)]
#[test]
fn w17_drome_fixture_uses_admitted_native_wave_policies() -> Result<(), Box<dyn std::error::Error>>
{
    use super::{Path, callback_native_policy_fixture_at};
    use std::sync::Arc;

    let manifest =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/spells.manifest.json");
    let native = callback_native_policy_fixture_at(&manifest)?;
    let original = native.policies();
    let policies = fixture_policies(original)?;
    assert_eq!(policies.source_digest(), original.source_digest());
    let candidates: Vec<ProjectV2AuthoringProfile> = serde_json::from_str(CANDIDATES)?;
    for candidate in candidates {
        let key = &candidate.target.key;
        let admitted = original
            .policies()
            .iter()
            .find(|policy| &policy.definition_key == key)
            .ok_or_else(|| format!("missing admitted Drome policy {key}"))?;
        let mut matches = policies
            .policies()
            .iter()
            .filter(|policy| &policy.definition_key == key);
        let wave = matches
            .next()
            .ok_or_else(|| format!("missing wave policy {key}"))?;
        assert!(matches.next().is_none(), "duplicate wave policy {key}");
        assert!(
            Arc::ptr_eq(wave, admitted),
            "wave replaced admitted policy {key}"
        );
    }
    Ok(())
}
