use super::*;

#[test]
fn crystal_equipment_ranged_proficiency_split_truncates_each_part() {
    let arrow = RangedDamage::Distance {
        attack: 41,
        launcher_attack: 0,
        elemental_attack: 40,
        element: Element::Fire,
        chance: 0,
        cap: 100,
        launcher_bonus: 0,
    };
    assert_eq!(arrow.split(107), Some((54, 52, Element::Fire)));
}

#[test]
fn area_arrow_miss_can_land_at_center_and_on_movable_blockers() {
    let open_ground = native_combat_cast::TileFlags {
        projectile: false,
        solid: false,
        floor_change: false,
        protection: false,
        present: true,
    };
    let wall = native_combat_cast::TileFlags {
        solid: true,
        ..open_ground
    };
    let missing_ground = native_combat_cast::TileFlags {
        present: false,
        ..open_ground
    };
    assert_eq!(
        MISS_OFFSETS
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>(),
        (-1..=1)
            .flat_map(|x| (-1..=1).map(move |y| (x, y)))
            .collect()
    );
    assert!(missile_can_land(Some((wall, false))));
    assert!(!missile_can_land(Some((wall, true))));
    assert!(!missile_can_land(Some((missing_ground, false))));
    assert!(!missile_can_land(None));
}

#[test]
fn crystal_scripted_arrow_masks_and_damage_bounds() {
    let origin = MovementLocalPosition {
        x: 5,
        y: 5,
        floor: 7,
    };
    for (arrow, expected) in [(ScriptedArrow::Burst, 9), (ScriptedArrow::Diamond, 21)] {
        let count = (3..=7)
            .flat_map(|x| (3..=7).map(move |y| (x, y)))
            .filter(|&(x, y)| arrow.affects(origin, MovementLocalPosition { x, y, ..origin }))
            .count();
        assert_eq!(count, expected);
    }
    let inputs = FormulaInputs {
        level: 154,
        magic_level: 0,
        base_power: None,
        attack_skill: 80,
        attack_value: 37,
        attack_factor: 1.0,
        shielding_skill: 0,
        shield_defense: None,
    };
    assert_eq!(ScriptedArrow::Diamond.bounds(&inputs), (30, 297));
    assert_eq!(ScriptedArrow::Burst.bounds(&inputs), (0, 296));
}

const STORMS: [(u32, ScriptedArrow, Element); 5] = [
    (53168, ScriptedArrow::Shatterstorm, Element::Physical),
    (53169, ScriptedArrow::Firestorm, Element::Fire),
    (53170, ScriptedArrow::Terrastorm, Element::Earth),
    (53171, ScriptedArrow::Froststorm, Element::Ice),
    (53172, ScriptedArrow::Thunderstorm, Element::Energy),
];

/// A launcher loadout whose projectile is `id`, with physical ammunition facts.
fn storm_loadout(id: u32) -> Result<Arc<RangedLoadout>, Box<dyn std::error::Error>> {
    let mut shot = bolt_loadouts()?.0;
    Arc::make_mut(&mut shot)
        .projectile
        .as_mut()
        .ok_or("projectile")?
        .definition
        .production_key = format!("oteryn:item.tibia.i{id}");
    Ok(shot)
}

#[test]
fn storm_arrows_cover_thirteen_squares_with_their_own_element()
-> Result<(), Box<dyn std::error::Error>> {
    let origin = MovementLocalPosition {
        x: 5,
        y: 5,
        floor: 7,
    };
    let inputs = FormulaInputs {
        level: 154,
        magic_level: 0,
        base_power: None,
        attack_skill: 80,
        attack_value: 37,
        attack_factor: 1.0,
        shielding_skill: 0,
        shield_defense: None,
    };
    for (id, arrow, element) in STORMS {
        let count = (2..=8)
            .flat_map(|x| (2..=8).map(move |y| (x, y)))
            .filter(|&(x, y)| arrow.affects(origin, MovementLocalPosition { x, y, ..origin }))
            .count();
        assert_eq!(count, 13, "{arrow:?}");
        assert!(arrow.is_area());
        assert_eq!(arrow.bounds(&inputs), ScriptedArrow::Burst.bounds(&inputs));
        let shot = storm_loadout(id)?;
        assert_eq!(shot.scripted_arrow(), Some(arrow));
        let physical = element == Element::Physical;
        assert_eq!(
            shot.split(100),
            Some(if physical {
                (100, 0, element)
            } else {
                (0, 100, element)
            }),
            "{arrow:?}"
        );
        assert_eq!(shot.elemental_primary(), !physical);
        // The damage text takes the colour of this element.
        assert_eq!(shot.primary_element(), analyser_element(element));
    }
    Ok(())
}

#[test]
fn storm_arrow_element_meets_creature_armor_resistance_and_immunity()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::content::creature_policy::{CreatureExactRatio, CreatureResistance};
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;
    let (_, actor, session) = runtime_with_player(0x72);
    // The native fixture needs a larger stack than the test thread has.
    let mut policy = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<_, String> {
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let native =
                crate::content::native_gameplay::callback_native_policy_fixture_at(&manifest)
                    .map_err(|error| format!("{error:?}"))?;
            let policy = native.policies().policies().first().ok_or("policy")?;
            Ok((**policy).clone())
        })?
        .join()
        .map_err(|_| "native policy worker panicked")??;
    policy.mitigation = None;
    policy.armor = Some(0);
    policy.resistances = vec![CreatureResistance {
        damage_type: "fire".to_owned(),
        percent: CreatureExactRatio {
            numerator: 50,
            denominator: 1,
        },
    }];
    policy.damage_immunities = Vec::new();
    let constants = AttackConstants::checked_in().ok_or("constants")?;
    let root = GameplayDecisionRoot::from_bytes([7; 32]);
    let lineage = CommandRef::new(
        session,
        crate::foundation::CommandId::new(1).map_err(|e| format!("{e:?}"))?,
    );
    let shot = storm_loadout(53169)?;
    let hit =
        |policy: &crate::content::creature_policy::CompiledCreaturePolicy| -> Option<[i64; 2]> {
            creature_damage(
                &shot,
                policy,
                shot.split(100)?,
                (&root, constants, actor, lineage, 0),
                None,
            )
            .map(|landed| landed.parts)
        };
    assert_eq!(hit(&policy), Some([0, 50]), "resistance");
    policy.armor = Some(1_000);
    assert_eq!(hit(&policy), Some([0, 0]), "armor");
    policy.armor = Some(0);
    policy.damage_immunities = vec!["fire".to_owned()];
    assert_eq!(hit(&policy), Some([0, 0]), "immunity");
    assert!(immune(&shot, &policy, &EquippedOffence::default()));
    Ok(())
}

#[test]
fn t174_converted_arrow_analyser_keeps_resolved_fire_element() -> Result<(), &'static str> {
    let offence = oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
        elemental_conversion: Some((Element::Fire, 50)),
        ..Default::default()
    };
    let arrow = RangedDamage::Distance {
        attack: 40,
        launcher_attack: 0,
        elemental_attack: 0,
        element: Element::Physical,
        chance: 0,
        cap: 100,
        launcher_bonus: 0,
    };
    let (physical, elemental, element) = arrow.split(100).ok_or("arrow damage")?;
    let (physical, elemental, element) = offence
        .convert_physical(physical, elemental, element)
        .ok_or("conversion")?;
    assert_eq!((physical, elemental), (50, 50));
    assert_eq!(
        analyser_element(element),
        oteryn_protocol_oteryn::damage_element::DamageElement::Fire
    );
    Ok(())
}

#[test]
fn t174_elemental_distance_split_uses_projectile_attack() -> Result<(), String> {
    use oteryn_gameplay_content::content::native_gameplay::{
        NativeGameplayInput, compile_native_gameplay, decode,
    };
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/spells.manifest.json");
    let mut source = NativeGameplayInput::from_manifest(&manifest).map_err(|e| format!("{e:?}"))?;
    source.source_world = None;
    let mut id = [5; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let world = crate::foundation::WorldId::decode(&id).map_err(|e| format!("{e:?}"))?;
    let room = crate::content::qualify_native_entry_room(world).map_err(|e| format!("{e:?}"))?;
    let artefact =
        compile_native_gameplay(room.compiled(), &source).map_err(|e| format!("{e:?}"))?;
    let native = decode(&artefact.server_artifact)
        .map_err(|e| format!("{e:?}"))?
        .state;
    let item = |slot, production_key: &str| EquippedItem {
        wear: None,
        tier: 0,
        slot,
        item_instance_id: [slot; 16],
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: production_key.into(),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
        state_revision: 1,
    };
    let mut equipment = EquipmentSnapshot {
        character: id,
        content_digest: native.source_digest(),
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: vec![
            item(5, "oteryn:item.tibia.i52332"),
            item(10, "oteryn:item.tibia.i763"),
        ],
    };
    let mut shot = loadout(&native, &equipment, &[], 200)
        .flatten()
        .ok_or("Crypt Spine and flaming arrow loadout")?;
    let RangedDamage::Distance { attack, .. } = &mut Arc::make_mut(&mut shot).damage else {
        return Err("distance loadout".into());
    };
    *attack += 2;
    assert_eq!(shot.formula().map(|(_, attack, _)| attack), Some(38));
    assert_eq!(shot.split(100), Some((53, 46, Element::Fire)));
    let (formula, attack_value, _) = shot.formula().ok_or("distance formula")?;
    let inputs = crate::spell::formula::FormulaInputs {
        level: 200,
        magic_level: 0,
        base_power: None,
        attack_skill: 100,
        attack_value,
        attack_factor: 1.0,
        shielding_skill: 0,
        shield_defense: None,
    };
    let (minimum, maximum) = formula.bounds(&inputs).map_err(|err| format!("{err:?}"))?;
    assert_eq!(
        shot.roll_bounds(&formula, &inputs, true),
        Some((minimum / 2, maximum / 2))
    );
    assert_eq!(
        shot.roll_bounds(&formula, &inputs, false),
        Some((minimum / 4, maximum))
    );

    equipment.items = vec![item(5, "oteryn:item.tibia.i25735")];
    let throwing = loadout(&native, &equipment, &[], 200)
        .flatten()
        .ok_or("leaf star loadout")?;
    let RangedDamage::Distance { attack, .. } = throwing.damage else {
        return Err("throwing loadout".into());
    };
    assert_eq!(throwing.formula().map(|(_, value, _)| value), Some(attack));
    assert_eq!(throwing.split(99), Some((95, 3, Element::Earth)));
    Ok(())
}

#[test]
fn ranged_range_los_ammunition_and_mana_gates() {
    assert_eq!(
        shot_gate(6, 7, true, true, 5, 1),
        Err(ShotRefusal::OutOfRange)
    );
    assert_eq!(
        shot_gate(6, 4, false, true, 5, 1),
        Err(ShotRefusal::NotVisible)
    );
    assert_eq!(
        shot_gate(6, 4, true, false, 5, 1),
        Err(ShotRefusal::NoAmmunition)
    );
    assert_eq!(
        shot_gate(6, 4, true, true, 0, 1),
        Err(ShotRefusal::NotEnoughMana)
    );
    // No minimum range is authored. A close target must not produce a
    // misleading refusal or hide a real ammunition failure.
    for distance in [0, 1] {
        assert_eq!(shot_gate(6, distance, true, true, 1, 1), Ok(()));
        assert_eq!(
            shot_gate(6, distance, true, false, 1, 1),
            Err(ShotRefusal::NoAmmunition)
        );
    }
    assert_eq!(shot_gate(6, 4, true, true, 1, 1), Ok(()));
}
#[test]
fn srx3_actual_health_forgotten_keeps_ranged_secondary_and_selects_magic_primary()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let world = crate::content::native_gameplay_test_world_id()
                .map_err(|error| format!("{error:?}"))?;
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let native =
                crate::content::native_gameplay::callback_native_policy_fixture_at(&manifest)
                    .map_err(|error| format!("{error:?}"))?;
            let id = |tag| {
                let mut bytes = [tag; 16];
                bytes[6] = 0x70;
                bytes[8] = 0x80;
                bytes
            };
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world,
                crate::foundation::ChannelId::decode(&id(101))
                    .map_err(|error| format!("{error:?}"))?,
                crate::foundation::NodeId::decode(&id(102))
                    .map_err(|error| format!("{error:?}"))?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                2,
                crate::foundation::ChannelContentPin::from_activation(
                    world,
                    1,
                    native.source_digest(),
                    [2; 32],
                    [3; 32],
                    [4; 32],
                    (100, 100, 7),
                ),
            )
            .map_err(|error| format!("{error:?}"))?;
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(|error| format!("{error:?}"))?;
            let key = "oteryn:creature.lady_tenebris";
            let maximum = runtime
                .companion_policy(key)
                .map_err(|error| format!("{error:?}"))?
                .maximum_health;
            let actor = runtime
                .admit_source_pinned_lab_creature(
                    crate::foundation::MovementLocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    },
                    key,
                    maximum,
                )
                .map_err(|error| format!("{error:?}"))?;
            runtime
                .install_creature_policy(actor, key)
                .map_err(|error| format!("{error:?}"))?;
            let observation = runtime
                .observe_native_health_change(
                    actor,
                    &|_: crate::foundation::ExactActorRef,
                      _: crate::foundation::MovementPositionSnapshot| { None },
                )
                .map_err(|error| format!("{error:?}"))?
                .ok_or("actual attached native HealthForgotten observation")?;
            runtime
                .validate_native_health_change_observation(&observation)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                native_health_primary_components(false, [31, 11], Some(&observation)),
                Some([62, 11]),
                "distance elemental contribution is SECONDARY and unchanged"
            );
            assert_eq!(
                native_health_primary_components(false, [0, 11], Some(&observation)),
                Some([0, 11]),
                "a blocked primary cannot turn its secondary into a primary"
            );
            assert_eq!(
                native_health_primary_components(true, [0, 11], Some(&observation)),
                Some([0, 22]),
                "wand/rod elemental slot is its only PRIMARY"
            );
            assert_eq!(
                native_health_primary_components(false, [31, 11], None),
                Some([31, 11])
            );
            Ok(())
        })?
        .join()
        .map_err(|_| "native ranged HealthForgotten worker panicked")?
        .map_err(Into::into)
}

#[test]
fn ammunition_level_skips_spectral_bolt_for_legacy_slot_bolt()
-> Result<(), Box<dyn std::error::Error>> {
    let (low, high) = bolt_loadouts()?;
    assert_eq!(low.projectile.as_ref().ok_or("legacy bolt")?.slot, 10);
    assert_eq!(
        low.projectile
            .as_ref()
            .ok_or("legacy bolt")?
            .definition
            .production_key,
        "oteryn:item.tibia.i3446"
    );
    assert_eq!(
        high.projectile
            .as_ref()
            .ok_or("spectral bolt")?
            .definition
            .production_key,
        "oteryn:item.tibia.i35902"
    );
    Ok(())
}

#[test]
fn ranged_refresh_discards_ammunition_selected_before_level_up()
-> Result<(), Box<dyn std::error::Error>> {
    let (low, high) = bolt_loadouts()?;
    let facts = super::super::WeaponFacts {
        weapon: super::super::SwingWeapon::Fists,
        item_key: Some(low.weapon.definition.production_key.clone()),
        content_digest: low.equipment.content_digest,
        ranged: Some(low),
    };
    assert!(facts.matches_level(Some(149)));
    assert!(!facts.matches_level(Some(150)));
    assert_eq!(high.ammunition_selection_level, Some(150));
    Ok(())
}

fn bolt_loadouts() -> Result<(Arc<RangedLoadout>, Arc<RangedLoadout>), Box<dyn std::error::Error>> {
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::gameplay_transport::actor_spell::tests::runtime_with_player;
    let (runtime, _, _) = runtime_with_player(0x71);
    let (controller, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        runtime.binding().runtime_scope().world_id(),
        None,
    );
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let item = |slot, id| EquippedItem {
        tier: 0,
        slot,
        item_instance_id: [slot; 16],
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
        state_revision: 1,
        wear: None,
    };
    let equipment = EquipmentSnapshot {
        character: [1; 16],
        content_digest: runtime.content_pin().server_artifact_digest(),
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: vec![item(6, 3349), item(10, 3446)],
    };
    let quiver = [item(6, 35902)];
    Ok((
        loadout(native, &equipment, &quiver, 149)
            .flatten()
            .ok_or("level 149 loadout")?,
        loadout(native, &equipment, &quiver, 150)
            .flatten()
            .ok_or("level 150 loadout")?,
    ))
}
