use super::*;
use crate::content::native_gameplay::{ItemProfilesDocument, NativeGameplayInput};
use crate::durability::character_equipment::EquippedItem;
use crate::durability::item_mint::TypedDefinitionRef;
use oteryn_gameplay_content::content::item_abilities::{AbilitySuppression, ItemAbility};
use std::error::Error;
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn input() -> Result<NativeGameplayInput, Box<dyn Error>> {
    // The pinned manifest is read once per test process; every caller gets its own copy,
    // which `fixture_input` may then change without affecting any other case.
    static INPUT: std::sync::LazyLock<Result<NativeGameplayInput, String>> =
        std::sync::LazyLock::new(|| -> Result<NativeGameplayInput, String> {
            let mut input = NativeGameplayInput::from_manifest(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../content/spells.manifest.json"),
            )
            .map_err(|error| format!("{error:?}"))?;
            // These fixtures exercise the production item profiles in the accepted entry room.
            // Compiling the unrelated source-world carrier in every ability case adds contention
            // to the concurrent PostgreSQL owners without exercising another equipment path.
            input.source_world = None;
            Ok(input)
        });
    Ok(INPUT.clone()?)
}

fn native(input: &NativeGameplayInput) -> Result<NativeGameplayState, Box<dyn Error>> {
    let world = crate::foundation::WorldId::decode(&[
        1, 0x90, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
    ])?;
    let (controller, _) = activated(input, world)?;
    Ok(controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native state")?
        .clone())
}

fn activated(
    input: &NativeGameplayInput,
    world: crate::foundation::WorldId,
) -> TestResult<(
    crate::content::ContentActivationController,
    crate::content::NativeEntryContentPin,
)> {
    use crate::content::{
        ContentActivationController, NativeEntryActivationIssuance, NodeBootQuiescence,
        activate_native_entry_room_with_gameplay,
    };
    let room = crate::content::qualify_selected_native_gameplay_room(world, input)?;
    let issuance = NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let mut controller = ContentActivationController::new();
    let pin = activate_native_entry_room_with_gameplay(
        &mut controller,
        &NodeBootQuiescence::before_channel_runtime(),
        world,
        &issuance,
        input,
    )
    .map_err(debug)?;
    Ok((controller, pin))
}

fn snapshot(content: &NativeGameplayState, key: &str, slot: u8) -> EquipmentSnapshot {
    EquipmentSnapshot {
        character: [1; 16],
        content_digest: content.source_digest(),
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: vec![EquippedItem {
            wear: None,
            tier: 0,
            slot,
            item_instance_id: [2; 16],
            quantity: 1,
            state_revision: 1,
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            },
        }],
    }
}

pub(in crate::gameplay_transport) fn tier_proc_content() -> TestResult<NativeGameplayState> {
    native(&input()?)
}

pub(in crate::gameplay_transport) fn momentum_equipment(
    tiered_helmet: bool,
) -> TestResult<EquippedOffence> {
    let content = native(&input()?)?;
    let mut gear = snapshot(&content, "oteryn:item.tibia.i3351", 1);
    gear.items[0].tier = u8::from(tiered_helmet);
    let mut boots = snapshot(&content, "oteryn:item.tibia.i3551", 4);
    boots.items[0].tier = 1;
    boots.items[0].item_instance_id = [3; 16];
    gear.items.extend(boots.items);
    equipped_offence(&gear, &content).ok_or_else(|| "Momentum equipment".into())
}

fn fixture_input(
    modifiers: serde_json::Value,
    speed: Option<i32>,
) -> Result<NativeGameplayInput, Box<dyn Error>> {
    let mut input = input()?;
    let pin = input.item_profiles.as_mut().ok_or("profiles")?;
    let mut profiles: serde_json::Value = serde_json::from_slice(&pin.bytes)?;
    let record = profiles["records"]
        .as_array_mut()
        .ok_or("records")?
        .iter_mut()
        .find(|r| r["production_definition"]["production_key"] == "oteryn:item.tibia.i2854")
        .ok_or("backpack")?;
    record["semantics"]["skill_modifiers"] = serde_json::json!({"state":"KNOWN","value":{"modifiers":{"state":"KNOWN","value":modifiers}}});
    record["attributes"]["speed_bonus"] = serde_json::to_value(speed)?;
    pin.bytes = serde_json::to_vec(&profiles)?;
    use sha2::{Digest, Sha256};
    pin.sha256 = Sha256::digest(&pin.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(input)
}

fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

fn debug(error: impl std::fmt::Debug) -> Box<dyn Error> {
    format!("{error:?}").into()
}

#[path = "equipment_effects_owner_tests/ability_tests.rs"]
mod ability_tests;
#[path = "equipment_effects_owner_tests/armor_tests.rs"]
mod armor_tests;
#[path = "equipment_effects_owner_tests/committed_moves_tests.rs"]
mod committed_moves_tests;
#[path = "equipment_effects_owner_tests/defence_tests.rs"]
mod defence_tests;
#[path = "equipment_effects_owner_tests/first_entry_tests.rs"]
mod first_entry_tests;
#[path = "equipment_effects_owner_tests/offence_tests.rs"]
mod offence_tests;
#[path = "equipment_effects_owner_tests/postgres_scenario.rs"]
mod postgres_scenario;
#[path = "equipment_effects_owner_tests/source_parity_tests.rs"]
mod source_parity_tests;

fn reference_tiers(name: &str, field: &str) -> TestResult<[u32; 3]> {
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../rulesets/items/imbuements/catalogue.json"
    ))?;
    let definition = catalogue["definitions"]
        .as_array()
        .and_then(|definitions| {
            definitions
                .iter()
                .find(|definition| definition["name"] == name)
        })
        .ok_or("reference imbuement")?;
    let amount = |tier: usize| -> TestResult<u32> {
        Ok(u32::try_from(
            definition["tiers"][tier]["effect"][field]
                .as_u64()
                .ok_or("reference tier amount")?,
        )?)
    };
    Ok([amount(0)?, amount(1)?, amount(2)?])
}

fn check_worn_imbuement(
    name: &str,
    category: u8,
    key: &str,
    slot: u8,
    effective: impl Fn(&crate::spell::cast::PlayerSpellState) -> Option<u32>,
) -> TestResult {
    use crate::durability::character_build::DurableBuildState;
    use crate::durability::imbuement::EquippedImbuement;
    use crate::spell::cast::{CharacterCastFacts, PlayerSpellState};
    static CONTENT: std::sync::LazyLock<Result<NativeGameplayState, String>> =
        std::sync::LazyLock::new(|| {
            input()
                .and_then(|input| native(&input))
                .map_err(|error| error.to_string())
        });
    let content = CONTENT.as_ref().map_err(String::as_str)?;
    let equipment = snapshot(content, key, slot);
    let mut state = PlayerSpellState::new(
        CharacterCastFacts {
            vocation: crate::spell::Vocation::Knight,
            level: 8,
            magic_level: 3,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        },
        0,
        0,
    )
    .ok_or("player state")?;
    state
        .load_owned_build(&DurableBuildState::new(
            "knight".to_owned(),
            (3, 0),
            [
                (11, 0),
                (12, 0),
                (13, 0),
                (14, 0),
                (15, 0),
                (16, 0),
                (17, 0),
            ],
        )?)
        .map_err(debug)?;
    let mut install =
        |equipment: &EquipmentSnapshot, rows: &[EquippedImbuement]| -> TestResult<u32> {
            let effects =
                equipment_effects_inner(equipment, content, false, rows).ok_or("worn effects")?;
            let offence = equipped_offence_inner(equipment, content, rows).ok_or("worn offence")?;
            install_prepared_effects(&mut state, effects, 0, None, false, offence, 0);
            effective(&state).ok_or_else(|| "live stat".into())
        };
    let base = install(&equipment, &[])?;
    for (index, expected) in reference_tiers(name, "amount")?.into_iter().enumerate() {
        let mut row = EquippedImbuement {
            item: equipment.items[0].item_instance_id,
            slot: 0,
            category,
            tier: u8::try_from(index + 1)?,
            remaining_ms: 1,
            occurrence: id(3),
        };
        assert_eq!(
            install(&equipment, std::slice::from_ref(&row))?,
            base + expected
        );
        let mut removed = equipment.clone();
        removed.items.clear();
        assert_eq!(install(&removed, std::slice::from_ref(&row))?, base);
        row.remaining_ms = 0;
        assert_eq!(install(&equipment, std::slice::from_ref(&row))?, base);
    }
    Ok(())
}

macro_rules! weapon_imbuement_test {
    ($test:ident, $name:literal, $category:literal, $key:literal, $index:literal) => {
        #[test]
        fn $test() -> TestResult {
            check_worn_imbuement($name, $category, $key, 6, |state| {
                Some(state.swing_skills($index, 0)??.attack)
            })
        }
    };
}

weapon_imbuement_test!(
    chop_matches_reference,
    "Chop",
    13,
    "oteryn:item.tibia.i3302",
    3
);
weapon_imbuement_test!(
    slash_matches_reference,
    "Slash",
    19,
    "oteryn:item.tibia.i3264",
    2
);
weapon_imbuement_test!(
    bash_matches_reference,
    "Bash",
    14,
    "oteryn:item.tibia.i3279",
    1
);
weapon_imbuement_test!(
    precision_matches_reference,
    "Precision",
    15,
    "oteryn:item.tibia.i3349",
    4
);
weapon_imbuement_test!(
    punch_matches_reference,
    "Punch",
    16,
    "oteryn:item.tibia.i50157",
    0
);

#[test]
fn blockade_matches_reference() -> TestResult {
    check_worn_imbuement("Blockade", 18, "oteryn:item.tibia.i3409", 6, |state| {
        Some(state.swing_skills(2, 0)??.shielding)
    })
}

#[test]
fn epiphany_matches_reference() -> TestResult {
    check_worn_imbuement("Epiphany", 17, "oteryn:item.tibia.i3075", 6, |state| {
        state.owned_effective_magic_level(0).ok()
    })
}

#[test]
fn swiftness_matches_reference() -> TestResult {
    check_worn_imbuement("Swiftness", 9, "oteryn:item.tibia.i3079", 4, |state| {
        use crate::spell::actor_conditions::{movement_speed, movement_speed_with_worn_equipment};
        let installed = movement_speed(state, 0, 0);
        let qualified_delta = i64::from(installed) - i64::from(state.owned_base_speed());
        assert_eq!(
            movement_speed_with_worn_equipment(state, 0, 0, qualified_delta),
            installed
        );
        Some(u32::from(installed))
    })
}

#[test]
fn featherweight_matches_reference() -> TestResult {
    use oteryn_gameplay_items::item_capacity::{
        CapacityMove, CapacityPlan, CapacityRefusal, IncomingWeight, capacity_with_featherweight,
        plan_capacity, project_global_capacity_centi_oz,
    };
    use oteryn_gameplay_items::item_transfer::InventoryItem;

    let base = project_global_capacity_centi_oz(8, "knight").map_err(debug)?;
    let wheel = 1_000;
    let unimbued = base + wheel;
    let item = InventoryItem {
        item_instance_id: id(3),
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i3031".into(),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
    };
    let admission = |capacity, carried_weight, unit_weight| {
        plan_capacity(CapacityMove::IntoCharacter {
            capacity: Some(capacity),
            carried_weight: Some(carried_weight),
            incoming: &[IncomingWeight {
                item: &item,
                weight_definition: &item.definition,
                unit_weight: Some(unit_weight),
            }],
        })
    };
    for (index, increase_bps) in reference_tiers("Featherweight", "increase_bps")?
        .into_iter()
        .enumerate()
    {
        let bonus = base * u64::from(increase_bps) / 10_000;
        let limit = unimbued + bonus;
        let tier = u8::try_from(index + 1)?;
        let capacity = capacity_with_featherweight(base, wheel, Some((tier, 1))).map_err(debug)?;
        assert_eq!(
            admission(capacity, limit - 1, 1),
            Ok(CapacityPlan::Incoming {
                weight_before: limit - 1,
                added_weight: 1,
                weight_after: limit,
                remaining_capacity: 0,
            })
        );
        assert_eq!(
            admission(capacity, limit, 1),
            Err(CapacityRefusal::Overweight {
                required: limit + 1,
                capacity: limit,
            })
        );
        for worn in [None, Some((tier, 0))] {
            let capacity = capacity_with_featherweight(base, wheel, worn).map_err(debug)?;
            assert_eq!(
                admission(capacity, limit - 1, 1),
                Err(CapacityRefusal::Overweight {
                    required: limit,
                    capacity: unimbued,
                })
            );
        }
    }
    Ok(())
}

#[test]
fn dmg3_installed_protection_tiers_expiry_custody_and_catalogue() -> TestResult {
    use crate::content::ReferenceResistanceKind as Kind;
    use crate::durability::imbuement::EquippedImbuement;
    let content = native(&input()?)?;
    let mut equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../rulesets/items/imbuements/catalogue.json"
    ))?;
    for (category, element, name) in [
        (2, Kind::Death, "Lich Shroud"),
        (3, Kind::Earth, "Snake Skin"),
        (4, Kind::Energy, "Cloud Fabric"),
        (5, Kind::Fire, "Dragon Hide"),
        (6, Kind::Holy, "Demon Presence"),
        (7, Kind::Ice, "Quara Scale"),
    ] {
        for tier in 1..=3 {
            let mut installed = EquippedImbuement {
                item: [2; 16],
                slot: 0,
                category,
                tier,
                remaining_ms: 1,
                occurrence: [3; 16],
            };
            let effects = equipment_effects_inner(
                &equipment,
                &content,
                false,
                std::slice::from_ref(&installed),
            )
            .ok_or("effects")?;
            let expected = catalogue["definitions"]
                .as_array()
                .ok_or("definitions")?
                .iter()
                .find(|d| d["name"] == name)
                .ok_or("definition")?["tiers"][usize::from(tier - 1)]["effect"]["absorb_bps"]
                .as_i64()
                .ok_or("absorb")?
                / 100;
            assert_eq!(effects.protections[&element].numerator, expected);
            installed.remaining_ms = 0;
            assert!(
                !equipment_effects_inner(
                    &equipment,
                    &content,
                    false,
                    std::slice::from_ref(&installed)
                )
                .ok_or("expired")?
                .protections
                .contains_key(&element)
            );
            installed.remaining_ms = 1;
            installed.item = [99; 16];
            assert!(
                !equipment_effects_inner(
                    &equipment,
                    &content,
                    false,
                    std::slice::from_ref(&installed)
                )
                .ok_or("custody")?
                .protections
                .contains_key(&element)
            );
        }
    }
    equipment.items[0].slot = 10;
    let installed = EquippedImbuement {
        item: [2; 16],
        slot: 0,
        category: 3,
        tier: 3,
        remaining_ms: 100,
        occurrence: [3; 16],
    };
    assert!(
        equipment_effects_inner(&equipment, &content, false, &[installed])
            .ok_or("wrong slot")?
            .protections
            .is_empty()
    );
    Ok(())
}

#[test]
fn dmg3_installed_offence_tiers_add_before_clamp_and_expired_rows_do_not_contribute() -> TestResult
{
    use crate::durability::imbuement::EquippedImbuement;
    let modifier = |kind| {
        serde_json::json!({"kind":kind,
        "parameter":{"state":"KNOWN","value":{"kind":"RATIONAL_PERCENT","value":{"numerator":-1,"denominator":1}}},
        "evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}})
    };
    let content = native(&fixture_input(
        serde_json::json!([
            modifier("CRITICAL_HIT_CHANCE"),
            modifier("CRITICAL_HIT_DAMAGE"),
            modifier("LIFE_LEECH_AMOUNT"),
            modifier("MANA_LEECH_AMOUNT")
        ]),
        Some(0),
    )?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    for tier in 1..=3 {
        let mut installed: Vec<_> = [(0, 0), (1, 10), (2, 11)]
            .into_iter()
            .map(|(slot, category)| EquippedImbuement {
                item: [2; 16],
                slot,
                category,
                tier,
                remaining_ms: 1,
                occurrence: [3; 16],
            })
            .collect();
        let result = equipped_offence_inner(&equipment, &content, &installed).ok_or("offence")?;
        let index = usize::from(tier - 1);
        assert_eq!(
            (
                result.critical_chance,
                result.critical_damage,
                result.life_leech,
                result.mana_leech
            ),
            (
                400,
                [400, 1400, 3900][index],
                [400, 900, 2400][index],
                [200, 400, 700][index]
            )
        );
        for row in &mut installed {
            row.remaining_ms = 0;
        }
        assert_eq!(
            equipped_offence_inner(&equipment, &content, &installed),
            Some(EquippedOffence::default())
        );
    }
    Ok(())
}

#[test]
fn wheel_ascetic_mantra_uses_positive_items_in_the_six_source_slots() -> TestResult {
    let mantra = |value| {
        serde_json::json!({"kind":"MANTRA",
        "parameter":{"state":"KNOWN","value":{"kind":"SIGNED_POINTS","value":value}},
        "evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}})
    };
    let content = native(&fixture_input(serde_json::json!([mantra(10)]), Some(0))?)?;
    let mut equipment = snapshot(&content, "oteryn:item.tibia.i2854", 1);
    let item = equipment.items[0].clone();
    equipment.items = [1, 2, 3, 4, 7, 8]
        .into_iter()
        .map(|slot| {
            let mut item = item.clone();
            item.slot = slot;
            item.item_instance_id = id(slot);
            item
        })
        .collect();
    assert_eq!(equipped_mantra(&equipment, &content), Some(60));
    for slot in [5, 6, 9, 10] {
        let equipment = snapshot(&content, "oteryn:item.tibia.i2854", slot);
        assert_eq!(
            equipped_mantra(&equipment, &content),
            Some(0),
            "slot {slot} is excluded by Crystal's total"
        );
    }
    let negative = native(&fixture_input(serde_json::json!([mantra(-10)]), Some(0))?)?;
    let equipment = snapshot(&negative, "oteryn:item.tibia.i2854", 1);
    assert_eq!(
        equipped_mantra(&equipment, &negative),
        Some(0),
        "only a positive item's Mantra contributes"
    );
    Ok(())
}

#[test]
fn elemental_melee_conversion_requires_the_items_own_allowance() -> TestResult {
    use crate::content::ProjectV2RangedElement as E;
    use crate::durability::imbuement::EquippedImbuement;

    let content = native(&input()?)?;
    let scorch = EquippedImbuement {
        item: [2; 16],
        slot: 0,
        category: 20,
        tier: 3,
        remaining_ms: 1,
        occurrence: [3; 16],
    };
    // Crystal items.xml:8263 and :82792. Sword allows conversion and Inferniarch Battleaxe
    // has intrinsic fire with slots for other imbuements.
    for (item, expected) in [("i3264", Some((E::Fire, 50))), ("i49523", None)] {
        let equipment = snapshot(&content, &format!("oteryn:item.tibia.{item}"), 5);
        let offence = equipped_offence_inner(&equipment, &content, std::slice::from_ref(&scorch))
            .ok_or("worn offence")?;
        assert_eq!(offence.elemental_conversion, expected, "{item}");
    }
    Ok(())
}

#[test]
fn t174_equipped_elemental_conversion_reaches_attack_projection() -> TestResult {
    use crate::content::ProjectV2RangedElement as E;
    use crate::durability::imbuement::EquippedImbuement;
    let content = native(&input()?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i3264", 5);
    for (category, element) in [
        (20, E::Fire),
        (21, E::Earth),
        (22, E::Ice),
        (23, E::Energy),
        (24, E::Death),
    ] {
        for (tier, percent) in [(1, 10), (2, 25), (3, 50)] {
            let mut installed = EquippedImbuement {
                item: [2; 16],
                slot: 0,
                category,
                tier,
                remaining_ms: 1,
                occurrence: [3; 16],
            };
            let offence =
                equipped_offence_inner(&equipment, &content, std::slice::from_ref(&installed))
                    .ok_or("offence")?;
            assert_eq!(offence.elemental_conversion, Some((element, percent)));
            assert_eq!(
                offence.convert_physical(100, 0, E::Physical),
                Some((100 - i64::from(percent), i64::from(percent), element))
            );
            installed.remaining_ms = 0;
            assert_eq!(
                equipped_offence_inner(&equipment, &content, &[installed])
                    .ok_or("expired")?
                    .elemental_conversion,
                None
            );
        }
    }
    Ok(())
}

#[test]
fn t174_equipped_vibrancy_reaches_condition_projection() -> TestResult {
    use crate::durability::imbuement::EquippedImbuement;
    let content = native(&input()?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i3079", 4);
    for category in [12, 25] {
        for (tier, percent) in [(1, 15), (2, 25), (3, 50)] {
            let mut installed = EquippedImbuement {
                item: [2; 16],
                slot: 0,
                category,
                tier,
                remaining_ms: 1,
                occurrence: [3; 16],
            };
            let offence =
                equipped_offence_inner(&equipment, &content, std::slice::from_ref(&installed))
                    .ok_or("offence")?;
            assert_eq!(offence.paralysis_deflection_percent, percent);
            use oteryn_gameplay_domain::domain::condition::{ConditionValues, SpeedRange};
            use oteryn_gameplay_foundation::foundation::condition::{
                ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionStore,
            };
            use oteryn_simulation_determinism::{
                DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
            };
            let definition = ConditionDefinition::new(
                "t174.paralysis",
                1,
                ConditionValues::Speed {
                    paralysis: true,
                    duration_ms: 10_000,
                    range: SpeedRange {
                        a_min: 0,
                        b_min: 40,
                        a_max: 0,
                        b_max: 40,
                    },
                },
            )
            .ok_or("definition")?;
            let mut outcomes = [false; 2];
            for seed in 0..64 {
                let root = GameplayDecisionRoot::from_bytes([seed; 32]);
                let occurrence = DecisionOccurrenceId::from_bytes([4; 16]);
                let facts = ApplicationFacts {
                    now: 0,
                    base_speed: 200,
                    mana_shield_capacity: 0,
                    target_reentry_protected: false,
                    source_reentry_protected: false,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence,
                };
                let mut store = ConditionStore::<String>::new();
                let removed = crate::spell::source_player_conditions::deflect_equipped_paralysis(
                    &mut store,
                    &definition,
                    offence.paralysis_deflection_percent,
                    false,
                    &facts,
                )
                .map_err(debug)?;
                let roll = deterministic_decision_u64(
                    &root,
                    occurrence,
                    "oteryn.imbuement.vibrancy.v1",
                    0,
                )? % 100
                    + 1;
                assert_eq!(removed, roll <= u64::from(percent));
                outcomes[usize::from(removed)] = true;
                if !removed {
                    store
                        .apply(
                            &definition,
                            Some("creature".into()),
                            ConditionSourceKind::Creature,
                            &[],
                            &facts,
                        )
                        .map_err(debug)?;
                    assert_eq!(store.instances().len(), 1);
                    assert!(
                        crate::spell::source_player_conditions::deflect_equipped_paralysis(
                            &mut store,
                            &definition,
                            offence.paralysis_deflection_percent,
                            true,
                            &facts
                        )
                        .map_err(debug)?
                    );
                    assert!(
                        store.instances().is_empty(),
                        "repeated PvP paralysis is removed and deflected"
                    );
                }
            }
            assert_eq!(outcomes, [true, true]);
            installed.remaining_ms = 0;
            assert_eq!(
                equipped_offence_inner(&equipment, &content, &[installed])
                    .ok_or("expired")?
                    .paralysis_deflection_percent,
                0
            );
        }
    }
    Ok(())
}

#[test]
fn crystal_equipment_worn_death_ring_penalty_applies_once() -> TestResult {
    use oteryn_gameplay_content::content::item_abilities::AbilitySkill;
    let content = native(&input()?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i6299", 8);
    let effects = equipment_effects(&equipment, &content).ok_or("Death Ring effects")?;
    assert_eq!(effects.skills.get(&AbilitySkill::Shield), Some(&-10));
    Ok(())
}

#[test]
fn crystal_equipment_timed_protection_reaches_combat_effects() -> TestResult {
    use crate::content::ReferenceResistanceKind as Kind;
    let content = native(&input()?)?;
    for (id, slot, element, percent) in [
        (23474, 1, Kind::Energy, 8),
        (23477, 4, Kind::Energy, 10),
        (22061, 7, Kind::Physical, 6),
        (22127, 1, Kind::Physical, 4),
        (22128, 1, Kind::Physical, 4),
        (22129, 1, Kind::Physical, 4),
        (22130, 1, Kind::Physical, 4),
        (22132, 1, Kind::Physical, 4),
    ] {
        let equipment = snapshot(&content, &format!("oteryn:item.tibia.i{id}"), slot);
        let effects = equipment_effects(&equipment, &content).ok_or("timed gear effects")?;
        assert_eq!(
            effects
                .protections
                .get(&element)
                .map(|ratio| (ratio.numerator, ratio.denominator)),
            Some((percent, 1)),
            "Item {id}"
        );
    }
    Ok(())
}

#[test]
fn crystal_equipment_shrine_offers_declared_families() -> TestResult {
    let content = native(&input()?)?;
    for (id, slots) in [(3101, 1), (31577, 1), (50167, 2)] {
        let policy = content
            .item_policy_for_source_id(id)
            .ok_or("equipment policy")?;
        let allowance =
            crate::gameplay_transport::imbuement::allowance(&policy.record().semantics.imbuement)
                .ok_or_else(|| format!("Item {id} missing shrine allowance"))?;
        assert_eq!(allowance.slot_count, slots, "Item {id}");
        assert_eq!(
            allowance.offers.is_empty(),
            id == 3101,
            "Item {id} shrine offers"
        );
    }
    Ok(())
}
