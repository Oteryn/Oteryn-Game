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

#[test]
fn ruse_dodges_a_live_bite_using_equipped_armor_and_boots() -> TestResult {
    use crate::ability::creature_bite::{
        CreatureBiteDefinition, CreatureBiteLedger, ReentryProtection, commit_ai_bite,
    };
    use crate::ability::{AiAbilityAdapter, RevisionSet};
    use crate::foundation::{MovementLocalPosition, owner_timer::SemanticTimeMicros};
    use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests as fixture};
    use crate::gameplay_transport::attack::{
        ChannelAttackStates,
        player_block::{IncomingCharm, PlayerBiteVitals},
    };
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };

    let content = native(&input()?)?;
    let mut equipment = snapshot(&content, "oteryn:item.tibia.i3394", 2);
    let mut boots = snapshot(&content, "oteryn:item.tibia.i3246", 4)
        .items
        .remove(0);
    boots.item_instance_id = [3; 16];
    equipment.items.push(boots);

    let catalogue = crate::content::charm_source::CanonicalCharmCatalogue::embedded()?;
    let root = GameplayDecisionRoot::from_bytes(content.source_digest());
    // Crystal player.cpp:12185: truncate after applying the boots multiplier.
    for (armor, boots, roll, dodges) in [
        (6, 3, 411, true),
        (6, 3, 412, false),
        (6, 0, 376, true),
        (6, 0, 377, false),
        (0, 3, 0, false),
    ] {
        equipment.items[0].tier = armor;
        equipment.items[1].tier = boots;
        let (sequence, occurrence) = (1_u64..200_000)
            .map(|sequence| {
                let occurrence =
                    DecisionOccurrenceId::from_bytes(u128::from(sequence).to_be_bytes());
                (sequence, occurrence)
            })
            .find(|(_, occurrence)| {
                deterministic_decision_u64(&root, *occurrence, "tier_ruse", 0)
                    .is_ok_and(|draw| draw % 10_001 == roll)
            })
            .ok_or("Ruse boundary roll")?;

        let (mut runtime, player, session) = fixture::runtime_with_player(179);
        let position = |x| MovementLocalPosition { x, y: 10, floor: 7 };
        runtime
            .initialize_movement_test_position(player, position(10))
            .map_err(debug)?;
        let creature = runtime.admit_test_creature(position(11)).map_err(debug)?;
        let now = SemanticTimeMicros::from_micros(1);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                player,
                session,
                fixture::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now.get()),
            )
            .ok_or("actor initialization")?;
        states
            .get_mut(&runtime, player, session)
            .ok_or("player state")?
            .install_equipped_offence(
                equipped_offence(&equipment, &content).ok_or("equipment modifiers")?,
            );
        let mut vitals = PlayerBiteVitals {
            quest_sessions: None,
            charm: Some(IncomingCharm {
                source: creature,
                catalogue: &catalogue,
                root: root.clone(),
                occurrence,
                sequence,
                race: "oteryn:creature.rat",
                base_damage: 0,
            }),
            conditions: None,
            states: &mut states,
            attack: &mut ChannelAttackStates::default(),
            formula: None,
            trained: &mut Vec::new(),
        };
        let hit = commit_ai_bite(
            &mut CreatureBiteLedger::default(),
            &mut runtime,
            &mut vitals,
            AiAbilityAdapter::bite(creature, sequence, player, session, 0, 0),
            CreatureBiteDefinition::new(2_000_000, 50).ok_or("bite definition")?,
            RevisionSet::new(
                "ruleset:ai-v1",
                "content:1",
                "world:ai-v1",
                "formula:bite-v1",
                "simulation:v1",
            )
            .map_err(debug)?,
            ReentryProtection {
                protected_until: None,
            },
            now,
        )
        .map_err(debug)?;
        let expected = if dodges { 0 } else { 50 };
        assert_eq!(
            hit.damage.applied, expected,
            "armor {armor}, boots {boots}, roll {roll}"
        );
        assert_eq!(
            hit.damage.health_after,
            fixture::FACTS.max_health - expected
        );
    }
    Ok(())
}
