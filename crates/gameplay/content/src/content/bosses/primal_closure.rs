//! Source-bound data consumed by the production Primal cadence and death owners.
//! Crystal201189f the_primal_menace.lua:27-39,66-69,156-347;
//! hazard_primal.lua:24-91 and creaturescripts_the_primal_menace_killed.lua:3-18.
use crate::content::native_gameplay::{
    CreatureProfileRecord, ItemProfileRecord, NativeGameplayState,
};
use crate::content::{ProjectV2AuthoringProfileData, ReferenceItemField};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/encounters/bosses/primal-roles.json"),
    primal_menace_key: Key,
    fungosaurus_key: Key,
);

pub const PRIMAL_MENACE_KEY: &str = PROFILE.primal_menace_key;
pub const FUNGOSAURUS_KEY: &str = PROFILE.fungosaurus_key;
// One roster supplies both data qualification and actual native scheduled spawns.
// Invalid embedded branches are a build defect.
#[allow(clippy::expect_used)]
static BEAST_KEYS: std::sync::LazyLock<[String; 11]> = std::sync::LazyLock::new(|| {
    let shard: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/definitions/encounters-00000-00107.json"
    ))
    .expect("encounter definitions");
    let rules = &shard["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|row| row["declaration"]["identity"]["key"] == "oteryn:encounter.the_primal_menace")
        .expect("primal encounter")["authoring"]["profile"]["details"]["rules"];
    let wave = rules
        .as_array()
        .expect("rules")
        .iter()
        .find(|r| r["key"] == "primal_initial_add_wave")
        .expect("initial wave");
    let branches = wave["actions"][0]["branches"]
        .as_array()
        .expect("beast branches");
    assert_eq!(branches.len(), 11);
    std::array::from_fn(|i| {
        branches[i]["actions"][0]["creature"]["key"]
            .as_str()
            .expect("beast")
            .to_owned()
    })
});
pub static PRIMAL_BEAST_POOL: std::sync::LazyLock<[&'static str; 11]> =
    std::sync::LazyLock::new(|| BEAST_KEYS.each_ref().map(String::as_str));
/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    std::sync::LazyLock::force(&BEAST_KEYS);
    std::sync::LazyLock::force(&PRIMAL_BEAST_POOL);
}
#[test]
fn primal_pool_is_sorted_and_unique() {
    assert!(PRIMAL_BEAST_POOL.windows(2).all(|w| w[0] < w[1]));
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    #[serde(rename = "source")]
    _source: String,
    corpse_items: [u32; 4],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/primal/corpse-items.json"
    ))
    .expect("invalid embedded corpse-items")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert!(DATA.corpse_items.windows(2).all(|w| w[1] == w[0] + 1));
}
/// Only the complete current generation can construct this capability. Both the
/// room qualifier and its real native cadence consume it; callback spelling alone
/// never admits an encounter, a creature or a portable Item.
pub struct QualifiedPrimalClosure {
    digest: [u8; 32],
}
impl QualifiedPrimalClosure {
    pub fn source_digest(&self) -> [u8; 32] {
        self.digest
    }
    pub(super) fn implements(&self, hook: &str) -> bool {
        matches!(
            hook,
            "ThePrimalMenaceDeath" | "ThePrimeOrdealBossDeath" | "mType.onThink"
        )
    }
}

pub fn qualify(native: &NativeGameplayState) -> Option<QualifiedPrimalClosure> {
    for key in (*PRIMAL_BEAST_POOL)
        .into_iter()
        .chain([PRIMAL_MENACE_KEY, FUNGOSAURUS_KEY])
    {
        let record = native
            .creature_profiles()
            .records
            .iter()
            .find(|r| r.profile.target.key == key)?;
        let policy = native
            .policies()
            .policies()
            .iter()
            .find(|p| p.definition_key == key)?;
        if policy.maximum_health <= 0 || !abilities_closed(record) {
            return None;
        }
    }
    // Crystal the_primal_menace.lua:79,118: source corpse and literal empty loot. An absent
    // binding is Unknown, not a source proof that a kill has no loot entries.
    let rewards = native.reward_table().row(PRIMAL_MENACE_KEY).ok()?;
    let corpse = rewards.corpse_item.as_ref()?;
    let loot = rewards.loot_table_ref.as_ref()?;
    if corpse.family != "Item"
        || corpse.production_key != super::activity_template::primal::PRIMAL_CORPSE
        || loot.family != "Loot"
        || loot.production_key != super::activity_template::primal::PRIMAL_LOOT
        || loot.revision_ref != "definition-r1"
        || !rewards.loot_table.entries.is_empty()
    {
        return None;
    }
    // The source corpse's complete decay chain stays on existing Item owners.
    for id in DATA.corpse_items {
        native.item_policy(&format!("oteryn:item.tibia.i{id}"), "definition-r1")?;
    }
    // hazard_primal.lua:78-87 creates a real immovable, unpickupable pod. It
    // blocks no tile; only this exact pinned source policy may project it.
    let pod = native
        .item_policy(
            super::activity_template::primal::PRIMAL_POD,
            "definition-r1",
        )?
        .record();
    if !pod_closed(pod) {
        return None;
    }
    Some(QualifiedPrimalClosure {
        digest: native.source_digest(),
    })
}

fn pod_closed(pod: &ItemProfileRecord) -> bool {
    let ReferenceItemField::Known(physical) = &pod.semantics.physical else {
        return false;
    };
    physical.movable == ReferenceItemField::Known(false)
        && physical.pickupable == ReferenceItemField::Known(false)
        && pod.attributes.blocks_movement == Some(false)
}

pub(super) fn abilities_closed(record: &CreatureProfileRecord) -> bool {
    check_abilities(record, false)
}

pub(super) fn abilities_closed_with_summons(record: &CreatureProfileRecord) -> bool {
    check_abilities(record, true)
}

fn check_abilities(record: &CreatureProfileRecord, allow_summons: bool) -> bool {
    let Some(crate::content::ProjectV2AuthoringProfile {
        data: ProjectV2AuthoringProfileData::Behavior(behavior),
        ..
    }) = &record.behavior
    else {
        return false;
    };
    (allow_summons || behavior.summons.is_none())
        && behavior.event_bindings.is_empty()
        && behavior
            .attacks
            .iter()
            .chain(behavior.defenses.iter())
            .all(|attack| {
                record
                    .monster_melee
                    .as_ref()
                    .is_some_and(|m| m.ability == attack.ability)
                    || record
                        .source_item_abilities
                        .iter()
                        .any(|p| p.target == attack.ability)
                    || record
                        .attack_definitions
                        .as_ref()
                        .is_some_and(|d| d.profiles.iter().any(|p| p.target == attack.ability))
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primal_closure_requires_exact_source_pod_and_complete_ability_profiles() -> Result<(), String>
    {
        let items: crate::content::native_gameplay::ItemProfilesDocument =
            serde_json::from_slice(include_bytes!(
                "../../../../../../content/items/definitions/spell-native-profiles.json"
            ))
            .map_err(|e| e.to_string())?;
        let pod = items
            .records
            .iter()
            .find(|r| r.production_definition.production_key == "oteryn:item.tibia.i39176")
            .ok_or("actual source Primal pod profile")?;
        assert!(pod_closed(pod));
        let mut changed = pod.clone();
        changed.attributes.blocks_movement = Some(true);
        assert!(!pod_closed(&changed));
        let ReferenceItemField::Known(physical) = &mut changed.semantics.physical else {
            return Err("source physical facts".into());
        };
        changed.attributes.blocks_movement = Some(false);
        physical.pickupable = ReferenceItemField::Known(true);
        assert!(!pod_closed(&changed));
        let ReferenceItemField::Known(physical) = &mut changed.semantics.physical else {
            return Err("source physical facts".into());
        };
        physical.pickupable = ReferenceItemField::Known(false);
        physical.movable = ReferenceItemField::Unknown;
        assert!(!pod_closed(&changed));
        let creatures: crate::content::native_gameplay::CreatureProfilesDocument =
            serde_json::from_slice(include_bytes!(
                "../../../../../../content/creatures/definitions/spell-native-profiles.json"
            ))
            .map_err(|e| e.to_string())?;
        for key in (*PRIMAL_BEAST_POOL)
            .into_iter()
            .chain([PRIMAL_MENACE_KEY, FUNGOSAURUS_KEY])
        {
            let source = creatures
                .records
                .iter()
                .find(|r| r.profile.target.key == key)
                .ok_or_else(|| format!("source profile {key}"))?;
            assert!(
                abilities_closed(source),
                "actual source ability closure {key}"
            );
            let mut unsupported = source.clone();
            let Some(crate::content::ProjectV2AuthoringProfile {
                data: ProjectV2AuthoringProfileData::Behavior(behavior),
                ..
            }) = &mut unsupported.behavior
            else {
                return Err("source Behavior profile".into());
            };
            let attack = behavior.attacks.first_mut().ok_or("source attack")?;
            attack.ability.revision = "unadmitted-revision".into();
            assert!(
                !abilities_closed(&unsupported),
                "a missing ability cannot inherit its source name"
            );
        }
        Ok(())
    }
}
