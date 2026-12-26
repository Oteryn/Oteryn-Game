//! Ordinary authored abilities use the same retained, fenced source transaction
//! as native combat. Actor identities, map flags and target predecessors come
//! from the actual owners; the client supplies only a spatial proposal.
use super::*;
#[cfg(test)]
use crate::spell::ResolvedEffect;
#[cfg(test)]
use crate::spell::cast::PaidOrdinaryCast;
#[cfg(test)]
use crate::spell::chain::{ChainCreature, ChainStart, ChainWorld};
#[cfg(test)]
use crate::spell::combat_batch::{OwnerCombatChange, OwnerCombatEffect};
#[cfg(test)]
use crate::spell::native_combat::Element;
#[cfg(test)]
use sha2::Digest;

pub use oteryn_gameplay_spell_rules::dispatch_plans::ordinary_combat::applicable;

pub use oteryn_gameplay_spell_rules::ordinary_combat::World;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::ability;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::{append_harmony_gain_healing, geometry, impact_asset_binding, modify_conditions, spell_damage_element};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::permits_self_origin;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::resolve_attack_target;

#[path = "ordinary_combat/prepare.rs"]
mod preparation;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use preparation::aim;
#[cfg(test)]
pub(in crate::gameplay_transport) use preparation::aimed_origin;
#[cfg(test)]
pub(in crate::gameplay_transport) use preparation::Aim;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::native_combat_cast::ordinary_combat::{due_chain_presentations, prepare_due};

#[cfg(test)]
mod tests {
    #![allow(clippy::items_after_test_module)]
    #![allow(clippy::panic)]
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::spell::cast::prepare_ordinary_owner_cast_with_caster;
    fn source(key: &str) -> SpellDefinition {
        let catalog: Value = serde_json::from_slice(include_bytes!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
        ))
        .unwrap();
        let row = catalog["bundles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["bundle"]["spell"]["identity"]["key"] == key)
            .unwrap();
        oteryn_gameplay_content::content::spell_data::authoring::spell_from_bundle(
            &row["bundle"],
            &row["dependencies"],
        )
        .unwrap()
    }

    #[test]
    fn crystal_equipment_monk_spenders_select_bond_and_impact()
    -> Result<(), Box<dyn std::error::Error>> {
        check_monk_bond(
            &[
                ("i50167", Element::Earth, "green_tigerclash"),
                ("i3277", Element::Physical, "white_tigerclash"),
                ("i50251", Element::Energy, "pink_tigerclash"),
                ("i50157", Element::Earth, "green_tigerclash"),
                ("i51119", Element::Earth, "green_tigerclash"),
                ("i50159", Element::Energy, "pink_tigerclash"),
                ("i50166", Element::Energy, "pink_tigerclash"),
                ("i50171", Element::Energy, "pink_tigerclash"),
            ],
            &["tiger_clash", "greater_tiger_clash", "devastating_knockout"],
        )
    }

    #[test]
    fn crystal_equipment_monk_jabs_select_bond_and_impact() -> Result<(), Box<dyn std::error::Error>>
    {
        check_monk_bond(
            &[("i50167", Element::Earth, "green_tigerclash")],
            &["swift_jab", "double_jab", "forceful_uppercut"],
        )
    }

    #[test]
    fn crystal_monk_area_spells_use_their_distinct_bond_impacts()
    -> Result<(), Box<dyn std::error::Error>> {
        for (spell, impact) in [
            ("greater_flurry_of_blows", "pink_flurryofblows"),
            ("mystic_repulse", "pink_energypulse"),
            ("thousand_fist_blows", "green_flurryofblows"),
        ] {
            check_monk_bond(&[("i50251", Element::Energy, impact)], &[spell])?;
        }
        Ok(())
    }

    fn check_monk_bond(
        weapons: &[(&str, Element, &str)],
        spells: &[&str],
    ) -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::{
            NativeGameplayInput, compile_native_gameplay, decode,
        };
        use crate::durability::{
            character_equipment::{EquipmentSnapshot, EquippedItem},
            item_mint::TypedDefinitionRef,
        };
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut input =
            NativeGameplayInput::from_manifest(&root.join("content/spells.manifest.json"))?;
        input.source_world = None;
        let room = crate::content::qualify_native_entry_room(
            crate::content::native_gameplay_test_world_id()?,
        )?;
        let artifact = compile_native_gameplay(room.compiled(), &input)?;
        let state = decode(&artifact.server_artifact)?.state;
        let mut equipment = EquipmentSnapshot {
            character: [1; 16],
            content_digest: state.source_digest(),
            character_revision: 1,
            revision: 1,
            combat_mode: None,
            items: vec![EquippedItem {
                wear: None,
                slot: 5,
                item_instance_id: [2; 16],
                tier: 0,
                quantity: 1,
                state_revision: 1,
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i50167".into(),
                    revision_ref: "definition-r1".into(),
                },
            }],
        };
        for &(weapon, expected, cue) in weapons {
            equipment.items[0].definition.production_key = format!("oteryn:item.tibia.{weapon}");
            for key in spells {
                let key = format!("candidate:spell/{key}");
                let spell = state
                    .spell_book()
                    .spells
                    .iter()
                    .find(|spell| spell.key == key)
                    .ok_or("published Monk spell")?;
                let (damage_type, authored_impact) = spell
                    .authored
                    .as_ref()
                    .and_then(|source| {
                        source.dependencies.effects.iter().find_map(|effect| {
                            Some((
                                effect.damage_type.as_deref()?,
                                effect
                                    .presentation
                                    .as_ref()?
                                    .impact_asset_binding
                                    .as_deref()?,
                            ))
                        })
                    })
                    .ok_or("published spell damage and impact")?;
                let actual = spell_damage_element(&state, &equipment, spell, damage_type)
                    .map_err(|error| format!("{error:?}"))?;
                assert_eq!(actual, expected, "{key} with {weapon}");
                assert_eq!(
                    impact_asset_binding(spell, Some(actual), authored_impact),
                    format!("canary.appearance:effect/{cue}"),
                    "{key} with {weapon}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn ordinary_builder_pure_policy_prepare_preserves_wheel_gate_and_gain_cap() {
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let pos = |x| TilePosition { x, y: 0, floor: 7 };
        let world = World {
            origin: pos(1),
            sight_origin: pos(0),
            direction: Direction::East,
            caster: ChainCreature {
                id: 1,
                actor: "actor:monk".into(),
                position: pos(0),
            },
            creatures: vec![ChainCreature {
                id: 2,
                actor: "creature:target".into(),
                position: pos(1),
            }],
            legal: BTreeSet::from([2]),
            sight: BTreeSet::from([(pos(0), pos(1))]),
            tiles: BTreeMap::new(),
        };
        let operational = OperationalCastFacts {
            caster_position: pos(0),
            target_position: Some(pos(1)),
            target: Some(crate::spell::target::CastTarget {
                caster: 1,
                creature: 2,
                actor: "creature:target".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        for key in [
            "chained_penance",
            "double_jab",
            "forceful_uppercut",
            "greater_flurry_of_blows",
            "mystic_repulse",
            "swift_jab",
            "thousand_fist_blows",
        ] {
            let spell = source(&format!("candidate:spell/{key}"));
            assert_eq!(spell.harmony_role, Some(crate::spell::HarmonyRole::Builder));
            let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
            for charges in [0, 4, 5] {
                let mut state = PlayerSpellState::new(
                    CharacterCastFacts {
                        vocation: Vocation::Monk,
                        level: 600,
                        magic_level: 100,
                        max_health: 5000,
                        max_mana: 10000,
                        max_soul: 100,
                    },
                    charges,
                    0,
                )
                .unwrap();
                state
                    .make_playable(SemanticTimeMicros::from_micros(0))
                    .unwrap();
                let caster = CasterState {
                    harmony_multiplier: state.owned_harmony_multiplier(&spell).unwrap(),
                    vocation: Vocation::Monk,
                    level: 600,
                    magic_level: 100,
                    premium: crate::spell::CasterPremium::Current,
                    mana: 10000,
                    max_mana: 10000,
                    soul: 100,
                    learned: BTreeSet::from([spell.key.clone()]),
                    attack_skill: 100,
                    attack_value: 10,
                    attack_factor: 1.0,
                    shielding_skill: 100,
                    melee_weapon: true,
                    shield_defense: Some(100),
                };
                let before = state.clone();
                let mut draws = 0;
                let result = prepare_ordinary_owner_cast_with_caster(
                    &book,
                    &state,
                    &spell,
                    &operational,
                    SemanticTimeMicros::from_micros(1000),
                    &caster,
                    None,
                    Some((
                        &world,
                        ChainStart {
                            target: Some(2),
                            attacked: None,
                        },
                    )),
                    &mut |minimum, _| {
                        draws += 1;
                        minimum
                    },
                );
                // No Wheel owner input was supplied. Preserve the real gate;
                // do not fabricate unlock evidence to turn this into a success.
                if spell
                    .authored
                    .as_ref()
                    .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true))
                {
                    assert!(
                        matches!(&result, Err(SpellCastDisposition::Rejected)),
                        "{key}"
                    );
                    assert_eq!(draws, 0, "{key}");
                    assert_eq!(state, before, "{key}");
                }
                let paid = if spell
                    .authored
                    .as_ref()
                    .is_some_and(|p| p.header.requirements.wheel_unlock == Some(true))
                {
                    // Explicit pure current-policy input, not a real Wheel
                    // producer/read or owned build admission qualification.
                    let mut unit_policy = operational.clone();
                    unit_policy.wheel_unlocked = Some(true);
                    prepare_ordinary_owner_cast_with_caster(
                        &book,
                        &state,
                        &spell,
                        &unit_policy,
                        SemanticTimeMicros::from_micros(1000),
                        &caster,
                        None,
                        Some((
                            &world,
                            ChainStart {
                                target: Some(2),
                                attacked: None,
                            },
                        )),
                        &mut |minimum, _| minimum,
                    )
                    .unwrap_or_else(|e| {
                        panic!("{key} with explicit unit policy at {charges}: {e:?}")
                    })
                } else {
                    result.unwrap_or_else(|e| panic!("{key} at {charges} charges: {e:?}"))
                };
                let gained = u8::from(charges < 5);
                assert_eq!(state, before);
                assert_eq!(paid.harmony_gained, gained, "{key}");
                assert_eq!(paid.harmony_gain_healing.is_some(), gained > 0, "{key}");
                assert_eq!(
                    paid.next.vitals().harmony,
                    u32::from(charges + gained),
                    "{key}"
                );
                assert_eq!(paid.next.revision(), state.revision() + 1, "{key}");
                assert_eq!(
                    paid.next.vitals().mana,
                    10000 - paid.anchor.paid_mana,
                    "{key}"
                );
                assert_eq!(
                    paid.anchor.paid_mana,
                    crate::spell::mana_cost(&spell, &caster),
                    "{key}"
                );
            }
        }
    }

    struct CmsOwnerFixture {
        runtime: ChannelRuntimeV1,
        states: ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        spell: SpellDefinition,
        book: crate::spell::SpellBook,
        before: PlayerSpellState,
    }

    fn cms_owner_fixture(shield: bool) -> CmsOwnerFixture {
        let (mut runtime, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(32);
        runtime.initialize_first_entry_position(actor).unwrap();
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Sorcerer,
                    level: 200,
                    magic_level: 0,
                    max_health: 2000,
                    max_mana: 2000,
                    max_soul: 100,
                },
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        if shield {
            crate::spell::actor_conditions::apply_combat_change(
                states.get_mut(&runtime, actor, session).unwrap(),
                &OwnerCombatChange::ManaShield(crate::spell::combat_batch::ManaShieldState {
                    capacity: 300,
                    expires_ms: 2000,
                }),
                0,
            )
            .unwrap();
        }
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let spell = source("candidate:spell/cancel_magic_shield");
        assert!(spell.authored.is_some());
        assert!(matches!(spell.execution, Execution::Effects(_)));
        assert!(spell.premium);
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        CmsOwnerFixture {
            runtime,
            states,
            actor,
            session,
            spell,
            book,
            before,
        }
    }

    fn cms_source_prepare(
        f: &CmsOwnerFixture,
        now: u64,
        draw: &mut dyn FnMut(i64, i64) -> i64,
    ) -> Result<PaidOrdinaryCast, SpellCastDisposition> {
        let before = f.states.get(&f.runtime, f.actor, f.session).unwrap();
        let facts = before.character_facts();
        // Pure entitlement input for this numerical/condition consumer test;
        // the actual canonical source header is intact. Not premium admission proof.
        let caster = crate::spell::CasterState {
            harmony_multiplier: before.owned_harmony_multiplier(&f.spell).unwrap(),
            vocation: facts.vocation,
            level: facts.level,
            magic_level: 0,
            premium: crate::spell::CasterPremium::Current,
            mana: before.vitals().mana,
            max_mana: facts.max_mana,
            soul: before.vitals().soul,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: false,
            shield_defense: None,
        };
        let p = f.runtime.read_actor_position(f.actor).unwrap().position();
        let operational = OperationalCastFacts {
            caster_position: TilePosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            },
            target_position: None,
            target: None,
            line_of_sight_clear: Some(true),
            direction_available: false,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        prepare_ordinary_owner_cast_with_caster(
            &f.book,
            before,
            &f.spell,
            &operational,
            SemanticTimeMicros::from_micros(now),
            &caster,
            None,
            None,
            draw,
        )
    }

    /// Calls the actual source condition-lowering consumer used by production
    /// lower, then returns its genuine PlayerConditions + paid batch to real owners.
    fn cms_source_condition_batch(
        f: &CmsOwnerFixture,
        paid: &PaidOrdinaryCast,
        now: u64,
    ) -> Result<OwnerCombatBatch, SpellCastDisposition> {
        let expected = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .owned_conditions()
            .clone();
        let mut next = expected.clone();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([31; 32]);
        let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now,
            base_speed: 110,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([32; 16]),
        };
        modify_conditions(
            &mut next,
            &paid.resolution.effects,
            Some(crate::spell::combat_execution::actor_atom(f.actor)),
            &[],
            &facts,
            true,
            (0, 0, false),
        )?;
        Ok(OwnerCombatBatch {
            caster: f.actor,
            attacker: CharacterId::decode(&[
                1, 0x90, 0, 0, 0, 40, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 40,
            ])
            .unwrap(),
            current_lease_generation: 1,
            command: CommandRef::new(f.session, crate::foundation::CommandId::new(1).unwrap()),
            occurrence: AbilityOccurrence::new(
                "spell-cast:cms-owner",
                crate::ability::RevisionSet::new(
                    "rules:1",
                    "content:1",
                    "world:1",
                    "formula:1",
                    "sim:1",
                )
                .unwrap(),
            )
            .unwrap()
            .into(),
            binding: b"{\"canonical_cms_condition_consumer\":true}".to_vec(),
            anchor: Some(paid.anchor.clone()),
            now_us: Some(oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now)),
            now_ms: now / 1000,
            deferred: None,
            effects: vec![OwnerCombatEffect {
                target: f.actor,
                sub_ordinal: 0,
                change: OwnerCombatChange::PlayerConditions {
                    expected: Box::new(expected),
                    next: Box::new(next),
                },
            }],
        })
    }

    #[test]
    fn ordinary_cms_source_prepare_requires_active_shield_before_draw_or_payment() {
        for scenario in 0..4 {
            let mut f = cms_owner_fixture(scenario != 0);
            if scenario == 2 {
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            if scenario == 3 {
                // A real condition application in the future of the cast clock.
                crate::spell::actor_conditions::remove_condition(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    "manashield",
                )
                .unwrap();
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ManaShield(crate::spell::combat_batch::ManaShieldState {
                        capacity: 300,
                        expires_ms: 2000,
                    }),
                    1500,
                )
                .unwrap();
            }
            let before = f
                .states
                .get(&f.runtime, f.actor, f.session)
                .unwrap()
                .clone();
            let mut draws = 0;
            let now = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            let result = cms_source_prepare(&f, now, &mut |minimum, _| {
                draws += 1;
                minimum
            });
            assert_eq!(
                result.err(),
                Some(if scenario == 3 {
                    SpellCastDisposition::Rejected
                } else {
                    SpellCastDisposition::TargetIllegal
                })
            );
            assert_eq!(draws, 0);
            assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&before));
        }
    }

    #[test]
    fn ordinary_cms_source_lower_rechecks_current_capacity_without_owner_mutation() {
        for scenario in 0..3 {
            let mut f = cms_owner_fixture(true);
            let paid =
                cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
            if scenario == 0 {
                crate::spell::actor_conditions::remove_condition(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    "manashield",
                )
                .unwrap();
            } else if scenario == 2 {
                crate::spell::actor_conditions::apply_combat_change(
                    f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
                    &OwnerCombatChange::ConsumeManaShield {
                        expected_capacity: 300,
                        amount: 300,
                    },
                    1000,
                )
                .unwrap();
            }
            let before = f
                .states
                .get(&f.runtime, f.actor, f.session)
                .unwrap()
                .clone();
            let now = if scenario == 1 { 2_000_000 } else { 1_000_000 };
            assert_eq!(
                cms_source_condition_batch(&f, &paid, now).err(),
                Some(SpellCastDisposition::TargetIllegal)
            );
            assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&before));
        }
    }

    #[test]
    fn ordinary_cms_source_removes_active_shield_pays_once_and_replays() {
        let mut f = cms_owner_fixture(true);
        let paid = cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
        assert_eq!(paid.anchor.paid_mana, 50);
        let batch = cms_source_condition_batch(&f, &paid, 1_000_000).unwrap();
        let staged = f.runtime.stage_spell_batch(&batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &batch, Some(paid.next.clone())).unwrap();
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert_eq!(after.vitals().mana, 1950);
        assert_eq!(after.revision(), f.before.revision() + 1);
        assert_eq!(after.owned_conditions().mana_shield_at(1_000_000), None);
        let replay = f.runtime.stage_spell_batch(&batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&after));
    }

    #[test]
    fn ordinary_cms_source_stale_condition_predecessor_rolls_back_removal_and_payment() {
        let mut f = cms_owner_fixture(true);
        let paid = cms_source_prepare(&f, 1_000_000, &mut |_, _| panic!("CMS has no RNG")).unwrap();
        let batch = cms_source_condition_batch(&f, &paid, 1_000_000).unwrap();
        let staged = f.runtime.stage_spell_batch(&batch).unwrap();
        let proof = stage_player_batch(&f.runtime, &f.states, &batch, Some(paid.next)).unwrap();
        crate::spell::actor_conditions::apply_combat_change(
            f.states.get_mut(&f.runtime, f.actor, f.session).unwrap(),
            &OwnerCombatChange::ConsumeManaShield {
                expected_capacity: 300,
                amount: 1,
            },
            1000,
        )
        .unwrap();
        let current = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert!(matches!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
            Err(Error::SnapshotChanged)
        ));
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&current));
        assert_eq!(current.vitals().mana, 1999);
        assert_eq!(
            current.owned_conditions().mana_shield_at(1_000_000),
            Some(299)
        );
        assert_eq!(current.revision(), f.before.revision());
    }

    struct BuilderOwnerFixture {
        runtime: ChannelRuntimeV1,
        states: ChannelSpellStates,
        actor: ExactActorRef,
        session: GameSessionId,
        target: ExactActorRef,
        paid: PaidOrdinaryCast,
        batch: OwnerCombatBatch,
        before: PlayerSpellState,
    }

    fn builder_owner_fixture(charges: u8) -> BuilderOwnerFixture {
        use crate::gameplay_transport::actor_spell::tests::{runtime_with_capacity, wound};
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let (mut runtime, actor, session) = runtime_with_capacity(31, 3);
        runtime
            .initialize_movement_test_position(
                actor,
                MovementLocalPosition {
                    x: 10,
                    y: 10,
                    floor: 7,
                },
            )
            .unwrap();
        // admit_test_creature binds target_identity to this creature key, not its placement atom.
        let target = runtime
            .admit_test_creature(MovementLocalPosition {
                x: 11,
                y: 10,
                floor: 7,
            })
            .unwrap();
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                CharacterCastFacts {
                    vocation: Vocation::Monk,
                    level: 200,
                    magic_level: 0,
                    max_health: 2000,
                    max_mana: 2000,
                    max_soul: 100,
                },
                (charges, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        wound(&mut states, actor, session, 10);
        let before = states.get(&runtime, actor, session).unwrap().clone();
        let spell = source("candidate:spell/swift_jab");
        // Genuine free/no-learning source header: no premium/group/party proof is fabricated.
        assert!(!spell.premium);
        assert!(!spell.learning_required);
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        let caster = CasterState {
            harmony_multiplier: crate::spell::harmony::HarmonyMultiplier::ONE,
            vocation: Vocation::Monk,
            level: 200,
            magic_level: 0,
            premium: crate::spell::CasterPremium::NotCurrent,
            mana: 2000,
            max_mana: 2000,
            soul: 100,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: true,
            shield_defense: None,
        };
        let position = |actor| {
            let p = runtime.read_actor_position(actor).unwrap().position();
            TilePosition {
                x: p.x,
                y: p.y,
                floor: p.floor,
            }
        };
        let operational = OperationalCastFacts {
            caster_position: position(actor),
            target_position: Some(position(target)),
            target: Some(crate::spell::target::CastTarget {
                caster: u64::from(actor.actor_local_id()),
                creature: u64::from(target.actor_local_id()),
                actor: "test:creature".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        let now = SemanticTimeMicros::from_micros(100_000);
        let paid = prepare_ordinary_owner_cast_with_caster(
            &book,
            &before,
            &spell,
            &operational,
            now,
            &caster,
            None,
            None,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        let magnitude = paid
            .resolution
            .effects
            .iter()
            .find_map(|e| {
                if let ResolvedEffect::Damage { magnitude, .. } = e {
                    Some(*magnitude)
                } else {
                    None
                }
            })
            .expect("genuine Swift Jab damage");
        let occurrence = AbilityOccurrence::new(
            "spell-cast:builder-owner",
            crate::ability::RevisionSet::new(
                "rules:1",
                "content:1",
                "world:1",
                "formula:1",
                "sim:1",
            )
            .unwrap(),
        )
        .unwrap();
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: CharacterId::decode(&[
                1, 0x90, 0, 0, 0, 40, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 40,
            ])
            .unwrap(),
            current_lease_generation: 1,
            command: CommandRef::new(session, crate::foundation::CommandId::new(1).unwrap()),
            occurrence: occurrence.into(),
            binding: b"builder-current-owner-boundary".to_vec(),
            anchor: Some(paid.anchor.clone()),
            now_us: None,
            now_ms: 100,
            deferred: None,
            effects: vec![OwnerCombatEffect {
                target,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: "test:creature".into(),
                    magnitude,
                },
            }],
        };
        BuilderOwnerFixture {
            runtime,
            states,
            actor,
            session,
            target,
            paid,
            batch,
            before,
        }
    }

    fn builder_target_health(f: &BuilderOwnerFixture) -> i64 {
        f.runtime
            .creature_combat_facts(f.target, 100)
            .unwrap()
            .health
    }

    #[test]
    fn pkg8_virtue_healing_receipt_reports_only_missing_hp() {
        use crate::foundation::runtime_actor_spell_types::PlayerBatchProof;
        let mut f = builder_owner_fixture(0);
        let healing = oteryn_gameplay_spell_rules::native_actor_states::HealingRollPlan {
            bounds: oteryn_gameplay_spell_rules::native_actor_states::MagnitudeBounds {
                minimum: 10000,
                maximum: 10000,
            },
            sustain_percent_after_draw: 0,
        };
        append_harmony_gain_healing(
            &mut f.batch,
            Some(&healing),
            Some(f.actor),
            1,
            0,
            &mut |low, _| low,
        )
        .unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        let receipt = proof.health_receipt(f.actor, 1).unwrap();
        assert_eq!(receipt.health_before, 10);
        assert_eq!(
            receipt.health_after,
            i64::from(f.before.character_facts().max_health)
        );
        assert_eq!(
            receipt.health_after - receipt.health_before,
            i64::from(f.before.character_facts().max_health - 10)
        );
    }

    #[test]
    fn pkg8_virtue_healing_draw_has_normal_quartile() {
        let mut f = builder_owner_fixture(0);
        let healing = oteryn_gameplay_spell_rules::native_actor_states::HealingRollPlan {
            bounds: oteryn_gameplay_spell_rules::native_actor_states::MagnitudeBounds {
                minimum: 100,
                maximum: 1100,
            },
            sustain_percent_after_draw: 0,
        };
        append_harmony_gain_healing(
            &mut f.batch,
            Some(&healing),
            Some(f.actor),
            1,
            0,
            &mut |low, high| low + (high - low) / 4,
        )
        .unwrap();
        let OwnerCombatChange::Heal { magnitude, .. } = f.batch.effects.last().unwrap().change
        else {
            panic!("heal");
        };
        assert!(
            (400..500).contains(&magnitude),
            "normal lower quartile: {magnitude}"
        );
    }

    #[test]
    fn news_8944_builder_heals_monk_and_ally_in_one_commit_and_replays_once() {
        use crate::gameplay_transport::actor_spell::tests::wound;
        let mut f = builder_owner_fixture(3);
        let session = GameSessionId::decode(&{
            let mut bytes = *f.session.as_bytes();
            bytes[15] ^= 1;
            bytes
        })
        .unwrap();
        let reservation = f.runtime.reserve_fresh_session(session).unwrap();
        let ally = f.runtime.commit_fresh_session(reservation).unwrap();
        f.runtime
            .initialize_movement_test_position(
                ally,
                MovementLocalPosition {
                    x: 10,
                    y: 11,
                    floor: 7,
                },
            )
            .unwrap();
        f.states
            .initialize(
                &f.runtime,
                ally,
                session,
                f.before.character_facts(),
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .unwrap();
        wound(&mut f.states, ally, session, 50);
        let healing = f.paid.harmony_gain_healing.as_ref().unwrap();
        let amount = healing.finish_draw(healing.bounds.minimum).unwrap() as u32;
        let mut draws = 0;
        append_harmony_gain_healing(
            &mut f.batch,
            Some(healing),
            Some(ally),
            1,
            0,
            &mut |minimum, _| {
                draws += 1;
                minimum
            },
        )
        .unwrap();
        assert_eq!(draws, 1);
        assert_eq!(f.batch.effects.len(), 3);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let monk_after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        let ally_after = f.states.get(&f.runtime, ally, session).unwrap().clone();
        assert_eq!(monk_after.vitals().health, 10 + amount);
        assert_eq!(ally_after.vitals().health, 50 + amount);
        assert_eq!(monk_after.vitals().mana, 1997);
        assert_eq!(monk_after.vitals().harmony, 4);
        let replay = f.runtime.stage_spell_batch(&f.batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&monk_after)
        );
        assert_eq!(f.states.get(&f.runtime, ally, session), Some(&ally_after));
    }

    #[test]
    fn news_8944_two_target_heal_requires_capacity_before_drawing() {
        let mut f = builder_owner_fixture(3);
        let before = format!("{:?}", f.batch);
        // One damage effect plus the two healing effects would exceed the
        // batch limit when all but one remaining slots are delayed work.
        let delayed = crate::spell::combat_batch::MAX_EFFECTS - 2;
        assert!(
            append_harmony_gain_healing(
                &mut f.batch,
                f.paid.harmony_gain_healing.as_ref(),
                Some(f.target),
                1,
                delayed,
                &mut |_, _| panic!("capacity refusal must precede the healing roll"),
            )
            .is_err()
        );
        assert_eq!(format!("{:?}", f.batch), before);
    }

    #[test]
    fn ordinary_builder_lowered_self_heal_commits_damage_payment_harmony_once_and_replays() {
        let mut f = builder_owner_fixture(3);
        let original_target = builder_target_health(&f);
        let healing = f.paid.harmony_gain_healing.as_ref().unwrap();
        let amount = healing.finish_draw(healing.bounds.minimum).unwrap() as u32;
        let cue = append_harmony_gain_healing(
            &mut f.batch,
            Some(healing),
            Some(f.actor),
            1,
            0,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        assert!(cue.is_some());
        assert_eq!(f.batch.effects.len(), 2);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert_eq!(
            (
                after.vitals().health,
                after.vitals().mana,
                after.vitals().harmony
            ),
            (10 + amount, 1997, 4)
        );
        assert_eq!(after.revision(), f.before.revision() + 1);
        let after_target = builder_target_health(&f);
        assert!(after_target < original_target);
        let replay = f.runtime.stage_spell_batch(&f.batch).unwrap();
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut f.states, replay, None)
                .unwrap()
                .applied
        );
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&after));
        assert_eq!(builder_target_health(&f), after_target);
    }

    #[test]
    fn ordinary_builder_at_cap_lowers_no_heal_but_commits_single_damage_payment() {
        let mut f = builder_owner_fixture(5);
        assert_eq!(f.paid.harmony_gained, 0);
        assert!(f.paid.harmony_gain_healing.is_none());
        assert!(
            append_harmony_gain_healing(&mut f.batch, None, None, 1, 0, &mut |_, _| panic!(
                "cap must not draw a passive heal"
            ))
            .unwrap()
            .is_none()
        );
        assert_eq!(f.batch.effects.len(), 1);
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        assert!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof))
                .unwrap()
                .applied
        );
        let after = f.states.get(&f.runtime, f.actor, f.session).unwrap();
        assert_eq!(
            (
                after.vitals().health,
                after.vitals().mana,
                after.vitals().harmony
            ),
            (10, 1997, 5)
        );
        assert_eq!(after.revision(), f.before.revision() + 1);
    }

    #[test]
    fn ordinary_builder_stale_player_predecessor_rolls_back_damage_heal_payment_and_harmony() {
        let mut f = builder_owner_fixture(3);
        let target_before = builder_target_health(&f);
        append_harmony_gain_healing(
            &mut f.batch,
            f.paid.harmony_gain_healing.as_ref(),
            Some(f.actor),
            1,
            0,
            &mut |minimum, _| minimum,
        )
        .unwrap();
        let staged = f.runtime.stage_spell_batch(&f.batch).unwrap();
        let proof =
            stage_player_batch(&f.runtime, &f.states, &f.batch, Some(f.paid.next.clone())).unwrap();
        f.states
            .get_mut(&f.runtime, f.actor, f.session)
            .unwrap()
            .advance_batch_revision()
            .unwrap();
        let current = f
            .states
            .get(&f.runtime, f.actor, f.session)
            .unwrap()
            .clone();
        assert!(matches!(
            commit_owner_batch(&mut f.runtime, &mut f.states, staged, Some(proof)),
            Err(Error::SnapshotChanged)
        ));
        assert_eq!(f.states.get(&f.runtime, f.actor, f.session), Some(&current));
        assert_eq!(
            (
                current.vitals().health,
                current.vitals().mana,
                current.vitals().harmony
            ),
            (10, 2000, 3)
        );
        assert_eq!(builder_target_health(&f), target_before);
    }

    #[test]
    fn ordinary_builder_missing_selected_heal_target_refuses_before_draw_without_batch_mutation() {
        let mut f = builder_owner_fixture(3);
        let before = format!("{:?}", f.batch);
        let mut draws = 0;
        assert!(
            append_harmony_gain_healing(
                &mut f.batch,
                f.paid.harmony_gain_healing.as_ref(),
                None,
                1,
                0,
                &mut |minimum, _| {
                    draws += 1;
                    minimum
                }
            )
            .is_err()
        );
        assert_eq!(draws, 0);
        assert_eq!(format!("{:?}", f.batch), before);
        assert_eq!(
            f.states.get(&f.runtime, f.actor, f.session),
            Some(&f.before)
        );
        assert_eq!(builder_target_health(&f), 20);
    }

    #[test]
    fn genuine_lightning_selects_and_pays_once_without_cast_time_draw_then_uses_due_stats() {
        use crate::spell::cast::CharacterCastFacts;
        use crate::spell::{CasterState, Vocation};
        let spell = source("candidate:spell/lightning");
        let mut state = PlayerSpellState::new(
            CharacterCastFacts {
                vocation: Vocation::Sorcerer,
                level: 100,
                magic_level: 50,
                max_health: 500,
                max_mana: 5000,
                max_soul: 100,
            },
            0,
            0,
        )
        .unwrap();
        state
            .apply_owner_premium_transition(true, Some(100_000_000))
            .unwrap();
        let mut caster = CasterState {
            harmony_multiplier: crate::spell::harmony::HarmonyMultiplier::ONE,
            vocation: Vocation::Sorcerer,
            level: 100,
            magic_level: 50,
            premium: crate::spell::CasterPremium::Current,
            mana: 5000,
            max_mana: 5000,
            soul: 100,
            learned: BTreeSet::new(),
            attack_skill: 10,
            attack_value: 7,
            attack_factor: 1.0,
            shielding_skill: 10,
            melee_weapon: false,
            shield_defense: None,
        };
        let at = |x| TilePosition { x, y: 0, floor: 7 };
        let world = World {
            origin: at(1),
            sight_origin: at(0),
            direction: Direction::East,
            caster: ChainCreature {
                id: 1,
                actor: "actor:caster".into(),
                position: at(0),
            },
            creatures: [2, 3]
                .map(|id| ChainCreature {
                    id,
                    actor: format!("actor:{id}"),
                    position: at(i32::try_from(id - 1).unwrap()),
                })
                .to_vec(),
            legal: BTreeSet::from([2, 3]),
            sight: BTreeSet::from([(at(0), at(1)), (at(0), at(2)), (at(1), at(2))]),
            tiles: (0..=2)
                .map(|x| {
                    (
                        at(x),
                        TileFlags {
                            present: true,
                            protection: false,
                            solid: false,
                            floor_change: false,
                            projectile: false,
                        },
                    )
                })
                .collect(),
        };
        let facts = OperationalCastFacts {
            caster_position: at(0),
            target_position: Some(at(1)),
            target: Some(crate::spell::target::CastTarget {
                caster: 1,
                creature: 2,
                actor: "actor:2".into(),
                master: None,
            }),
            line_of_sight_clear: Some(true),
            direction_available: true,
            wheel_unlocked: None,
            in_protection_zone: false,
            target_tile_solid: Some(false),
            target_tile_creature: Some(true),
        };
        let before = state.clone();
        let mut cast_draws = 0;
        let book = crate::spell::SpellBook::canonical(vec![spell.clone()]).unwrap();
        let paid = prepare_ordinary_owner_cast_with_caster(
            &book,
            &state,
            &spell,
            &facts,
            SemanticTimeMicros::from_micros(1000),
            &caster,
            None,
            Some((
                &world,
                ChainStart {
                    target: Some(2),
                    attacked: None,
                },
            )),
            &mut |minimum, _| {
                cast_draws += 1;
                minimum
            },
        )
        .unwrap();
        assert_eq!(cast_draws, 0);
        assert_eq!(state, before);
        assert_eq!(
            paid.anchor.paid_mana,
            crate::spell::mana_cost(&spell, &caster)
        );
        assert_eq!(paid.next.vitals().mana, 5000 - paid.anchor.paid_mana);
        assert_eq!(paid.resolution.chain.len(), 2);
        assert_eq!(paid.resolution.chain[0].hit.delay_micros, 0);
        assert_eq!(paid.resolution.chain[1].hit.delay_micros, 50_000);
        let mut due_draws = 0;
        let mut due = |_, maximum| {
            due_draws += 1;
            maximum
        };
        let first =
            crate::spell::cast::resolve_ordinary_due_effects(&spell, &caster, 0, &mut due).unwrap();
        caster.magic_level = 100;
        caster.mana = 0; // A due callback never repeats initial resource eligibility.
        let second =
            crate::spell::cast::resolve_ordinary_due_effects(&spell, &caster, 1, &mut due).unwrap();
        assert_eq!(due_draws, 2);
        let amount = |effects: &[ResolvedEffect]| match &effects[0] {
            ResolvedEffect::Damage { magnitude, .. } => *magnitude,
            _ => panic!("source damage"),
        };
        assert!(amount(&second) > amount(&first));
        assert_eq!(paid.next.vitals().mana, 5000 - paid.anchor.paid_mana);
    }

    #[test]
    fn c11_sorcerer_party_bonus_scales_every_retained_ignite_tick_once() {
        use oteryn_gameplay_domain::domain::condition::ConditionValues;
        use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionStore};
        let spell = source("candidate:spell/ignite");
        let dependencies = &spell.authored.as_ref().unwrap().dependencies;
        let profile = dependencies
            .effects
            .iter()
            .find(|p| p.operation == "condition")
            .unwrap();
        let effects = [ResolvedEffect::ResolvedOther {
            profile: profile.clone(),
            dependencies: dependencies.clone(),
        }];
        let mut store = ConditionStore::<String>::new();
        let root = oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([31; 32]);
        let facts = ApplicationFacts {
            now: 0,
            base_speed: 100,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: false,
            decision_root: &root,
            occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes([32; 16]),
        };
        modify_conditions(
            &mut store,
            &effects,
            Some("caster".into()),
            &[],
            &facts,
            false,
            (8, 0, false),
        )
        .unwrap();
        let ConditionValues::DamageSequence { steps, len, .. } =
            store.instances()[0].definition().values()
        else {
            panic!("Ignite damage sequence");
        };
        assert_eq!(len, 1);
        assert_eq!(
            (steps[0].amount, steps[0].repetitions, steps[0].interval_ms),
            (48, 25, 3000)
        );
    }

    #[test]
    fn source_presentation_only_has_no_state_effect_and_substituted_condition_is_refused() {
        let spell = source("candidate:spell/aura_of_exposed_weakness");
        let mut effect = spell.authored.as_ref().unwrap().dependencies.effects[0].clone();
        assert!(crate::spell::actor_conditions::is_presentation_only(
            &effect
        ));
        effect.duration_ms = Some(1000);
        assert!(!crate::spell::actor_conditions::is_presentation_only(
            &effect
        ));
    }
}
