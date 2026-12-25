#![allow(
    clippy::unwrap_used,
    reason = "native fixture setup and assertions fail with their exact carrier error"
)]
use super::*;

#[test]
fn cults_requires_every_distinct_guardian_before_essence() {
    let plan = cults::plan();
    let mut progress = Progress::new(plan).unwrap();
    assert!(!progress.ready(10));
    for i in 0..5 {
        assert!(progress.ready(i));
        assert!(!progress.ready(i + 5));
        assert!(progress.record_death(i).unwrap());
        assert!(!progress.record_death(i).unwrap());
        assert!(progress.ready(i + 5));
        assert!(progress.record_death(i + 5).unwrap());
        assert_eq!(progress.ready(10), i == 4);
    }
    assert!(!progress.completed());
    assert!(progress.record_death(10).unwrap());
    assert!(progress.completed());
}

#[test]
fn premature_and_unknown_phase_events_do_not_mutate() {
    let mut progress = Progress::new(cults::plan()).unwrap();
    assert!(progress.record_death(5).is_err());
    assert!(progress.record_death(64).is_err());
    assert_eq!(progress.dead(), 0);
}

fn uuid(tag: u8) -> [u8; 16] {
    [1, 0, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}

#[test]
fn native_cults_proves_deaths_and_retains_admitted_sessions() {
    use oteryn_gameplay_entities::carrier::ActorState;
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reserved = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reserved).unwrap();
    let party = [(player, session)];
    let plan = cults::plan();
    let mut owner = NativePhaseOwner::bind(&runtime, plan, &party).unwrap();
    assert_eq!(owner.pending().count(), 5);
    assert!(owner.victors(&runtime).unwrap().is_none());
    for i in (0..5).flat_map(|i| [i, i + 5]).chain([10]) {
        let key = plan.roles[i].creature;
        let actor = ExactActorRef(
            runtime
                .admit_encounter_fixture_actor(
                    ActorState(0),
                    key,
                    100,
                    Some(oteryn_gameplay_entities::carrier::LocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    }),
                )
                .unwrap(),
        );
        owner.attach(&runtime, i, actor).unwrap();
        assert!(owner.projected_death(&mut runtime, actor).is_err());
        runtime
            .borrow_exact_actor_commit()
            .commit_damage(
                actor,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: b"phase-death",
                    binding: b"phase-death\0lethal",
                    damage: 100,
                },
            )
            .unwrap();
        // Zero HP alone is still not a published native death.
        assert!(owner.projected_death(&mut runtime, actor).is_err());
        let mut death = runtime.borrow_combat_death();
        let receipt = death.committed_lethal_receipt(actor).unwrap();
        death.project_committed_lethal(receipt).unwrap();
        assert!(owner.projected_death(&mut runtime, actor).unwrap());
        assert!(!owner.projected_death(&mut runtime, actor).unwrap());
    }
    assert_eq!(owner.victors(&runtime).unwrap(), Some(party.as_slice()));
    assert_eq!(owner.pending().count(), 0);
}

fn policy(key: &str) -> crate::content::creature_policy::CompiledCreaturePolicy {
    use crate::content::creature_policy::*;
    CompiledCreaturePolicy {
        definition_key: key.into(),
        definition_revision: "test-1".into(),
        display_name: key.into(),
        maximum_health: 100,
        forge_difficulty: None,
        base_speed: 220,
        outfit_look_type: 1,
        object_look_type: None,
        summonable: false,
        convinceable: false,
        mana_cost: None,
        is_familiar: false,
        condition_immunities: vec![],
        defense: Some(0),
        armor: Some(0),
        mitigation: None,
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        flags: CreatureFlags {
            attackable: true,
            illusionable: false,
            health_hidden: false,
        },
        preferred_distance: Some(1),
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
    }
}

#[test]
fn cults_source_hook_replaces_stops_and_retries_refused_native_spawn() {
    use crate::content::creature_policy::CompiledCreaturePolicies;
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let mut policies: Vec<_> = cults::plan()
        .roles
        .iter()
        .map(|role| policy(role.creature))
        .collect();
    policies.push(policy("oteryn:creature.destroyed_pillar"));
    runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact(
                runtime.content_pin().server_artifact_digest(),
                policies,
            )
            .unwrap(),
        )
        .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reserved = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reserved).unwrap();
    let party = [(player, session)];
    let mut pillars = Vec::new();
    let mut stops = Vec::new();
    let keys = cults::plan();
    for i in 0..5 {
        let x = 100 + i as i32 * 3;
        pillars.push(ExactActorRef(
            runtime
                .admit_encounter_fixture_actor(
                    ActorState(0),
                    keys.roles[i].creature,
                    100,
                    Some(LocalPosition {
                        x,
                        y: 100,
                        floor: 7,
                    }),
                )
                .unwrap(),
        ));
        let key = format!("{}_stop", keys.roles[i + 5].creature);
        stops.push(ExactActorRef(
            runtime
                .admit_encounter_fixture_actor(
                    ActorState(0),
                    &key,
                    100,
                    Some(LocalPosition {
                        x,
                        y: 101,
                        floor: 7,
                    }),
                )
                .unwrap(),
        ));
    }
    let pillars: [ExactActorRef; 5] = pillars.try_into().unwrap();
    let stops: [ExactActorRef; 5] = stops.try_into().unwrap();
    let essence_at = MovementLocalPosition {
        x: 120,
        y: 100,
        floor: 7,
    };
    let mut replacement = NativePhaseOwner::bind(&runtime, keys, &party).unwrap();
    // A stale second removal must roll back the first removal and leave the role pending.
    assert!(
        replacement
            .spawn_role(
                &mut runtime,
                0,
                essence_at,
                &[stops[0], stops[0]],
                None,
                |_, _| true,
            )
            .is_err()
    );
    assert!(runtime.contains_live_creature(stops[0]));
    assert!(replacement.pending().any(|(role, _)| role == 0));

    assert!(
        replacement
            .spawn_role(
                &mut runtime,
                0,
                essence_at,
                &[stops[0], player],
                None,
                |_, _| true,
            )
            .is_err()
    );
    assert!(runtime.contains_live_creature(stops[0]));
    assert!(runtime.player_control_facts(player, session).is_ok());

    let mut encounter =
        cults::CultsEncounter::bind(&mut runtime, &party, pillars, stops, essence_at).unwrap();
    let stop_key = format!("{}_stop", keys.roles[5].creature);
    assert!(
        runtime
            .borrow_exact_actor_commit()
            .commit_damage(
                stops[0],
                OwnerDamageCommand {
                    target: stop_key.as_bytes(),
                    occurrence: b"protected-stop",
                    binding: b"protected-stop\0lethal",
                    damage: 100,
                }
            )
            .is_err()
    );
    assert!(runtime.contains_live_creature(stops[0]));
    for i in 0..5 {
        lethal(&mut runtime, pillars[i], keys.roles[i].creature);
        assert!(encounter.projected_death(&mut runtime, pillars[i]).unwrap());
        assert!(encounter.advance(&mut runtime, |_, _| false).is_err());
        assert!(runtime.contains_live_creature(stops[i]));
        if i == 0 {
            // One freed stop slot can hold the guardian but not its decoration. The
            // failed second spawn must restore the stop and keep the phase pending.
            let mut fillers = Vec::new();
            while let Ok(actor) =
                runtime.admit_encounter_fixture_actor(ActorState(0), "oteryn:creature.rat", 1, None)
            {
                fillers.push(ExactActorRef(actor));
            }
            assert!(!fillers.is_empty());
            assert!(encounter.advance(&mut runtime, |_, _| true).is_err());
            assert!(runtime.contains_live_creature(stops[i]));
            for actor in fillers {
                runtime.remove_encounter_actor(actor).unwrap();
            }
        }
        encounter.advance(&mut runtime, |_, _| true).unwrap();
        assert!(!runtime.contains_live_creature(stops[i]));
        let guardian = runtime
            .positioned_melee_census()
            .unwrap()
            .iter()
            .find(|(a, _, _)| {
                runtime.matches_live_creature_identity(*a, keys.roles[i + 5].creature.as_bytes())
            })
            .map(|(a, _, _)| *a)
            .unwrap();
        lethal(&mut runtime, guardian, keys.roles[i + 5].creature);
        assert!(encounter.projected_death(&mut runtime, guardian).unwrap());
        assert!(!encounter.projected_death(&mut runtime, guardian).unwrap());
        encounter.advance(&mut runtime, |_, _| true).unwrap();
        assert!(encounter.victors(&runtime).unwrap().is_none());
        let essence = runtime
            .positioned_melee_census()
            .unwrap()
            .iter()
            .find(|(a, _, _)| {
                runtime.matches_live_creature_identity(*a, keys.roles[10].creature.as_bytes())
            })
            .map(|(a, _, _)| *a);
        assert_eq!(essence.is_some(), i == 4);
        if let Some(essence) = essence {
            lethal(&mut runtime, essence, keys.roles[10].creature);
            encounter.projected_death(&mut runtime, essence).unwrap();
        }
    }
    assert_eq!(encounter.victors(&runtime).unwrap(), Some(party.as_slice()));
}

fn lethal(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef, key: &str) {
    use oteryn_gameplay_entities::OwnerDamageCommand;
    runtime
        .borrow_exact_actor_commit()
        .commit_damage(
            actor,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"phase-death",
                binding: b"phase-death\0lethal",
                damage: 100,
            },
        )
        .unwrap();
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(actor).unwrap();
    death.project_committed_lethal(receipt).unwrap();
}

#[test]
fn invalid_dependency_graphs_are_refused_before_any_native_binding() {
    const CYCLE: [Role; 1] = [Role {
        creature: "oteryn:creature.rat",
        after: 1,
    }];
    assert!(
        Progress::new(Plan {
            roles: &CYCLE,
            terminal: 1
        })
        .is_err()
    );
    assert!(
        Progress::new(Plan {
            roles: &[],
            terminal: 1
        })
        .is_err()
    );
    assert!(
        Progress::new(Plan {
            roles: cults::plan().roles,
            terminal: 1 << 63
        })
        .is_err()
    );
    const FULL: [Role; 64] = [Role {
        creature: "oteryn:creature.rat",
        after: 0,
    }; 64];
    let mut progress = Progress::new(Plan {
        roles: &FULL,
        terminal: 1 << 63,
    })
    .unwrap();
    assert!(!progress.ready(64));
    assert!(progress.record_death(63).unwrap());
    assert!(progress.completed());
}

#[test]
fn fugue_native_combat_closure_qualifies_every_source_attack_and_heal()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../content/creatures/definitions/spell-native-profiles.json");
    let document: crate::content::native_gameplay::CreatureProfilesDocument =
        serde_json::from_slice(&std::fs::read(path)?)?;
    let row = document
        .records
        .iter()
        .find(|row| row.profile.target.key == "oteryn:creature.fugue")
        .ok_or("production Fugue body")?;
    let closure = row.attack_definitions.as_ref().ok_or("Fugue closure")?;
    let creature = &row.profile.target;
    crate::creature_auto_attack::MeleeSource::from_native(
        creature,
        0,
        &closure.records,
        &closure.profiles,
        [1; 32],
    )
    .map_err(|error| format!("Fugue source melee: {error:?}"))?;
    for index in 1..3 {
        crate::creature_damage_spell::SpellSource::from_native(
            creature,
            index,
            &closure.records,
            &closure.profiles,
            [1; 32],
        )
        .map_err(|error| format!("Fugue source spell: {error:?}"))?;
    }
    let heal = crate::self_heal_qualification::QualifiedSelfHealRules::qualify_native_parts(
        &closure.records,
        &closure.profiles,
        &creature.key,
        "oteryn:ability.creature.fugue.defense-1",
    )
    .map_err(|error| format!("Fugue source healing: {error:?}"))?;
    assert_eq!(heal.magnitude_range(), (200, 650));
    assert_eq!(heal.source_schedule(), (2000, 200000));
    let mut detached = closure.records.clone();
    detached.retain(|record| {
        !matches!(
            record,
            crate::content::ProjectReferenceRecord::Formula { .. }
        )
    });
    assert!(
        crate::self_heal_qualification::QualifiedSelfHealRules::qualify_native_parts(
            &detached,
            &closure.profiles,
            &creature.key,
            "oteryn:ability.creature.fugue.defense-1"
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn arbaziloth_replacement_retries_refused_placement() {
    use crate::content::creature_policy::CompiledCreaturePolicies;
    use oteryn_gameplay_entities::{
        ChannelContentPin, ChannelId, MovementLocalPosition, NodeId, WorldId,
    };

    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let boss_key = "oteryn:creature.arbaziloth";
    let forgemaster_key = "oteryn:creature.the_forgemaster";
    let enraged_key = "oteryn:creature.enraged_arbaziloth";
    runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact(
                runtime.content_pin().server_artifact_digest(),
                [boss_key, forgemaster_key, enraged_key]
                    .into_iter()
                    .map(policy)
                    .collect(),
            )
            .unwrap(),
        )
        .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reservation).unwrap();
    let position = MovementLocalPosition {
        x: 34030,
        y: 32330,
        floor: 14,
    };
    let actors = runtime
        .commit_quest_creature_spawn(&[
            (boss_key, 100, position),
            (
                forgemaster_key,
                100,
                MovementLocalPosition {
                    x: 34031,
                    ..position
                },
            ),
        ])
        .unwrap();
    let (boss, forgemaster) = (actors[0], actors[1]);
    let mut encounter = arbaziloth::ArbazilothEncounter::bind(
        &mut runtime,
        &[(player, session)],
        boss,
        forgemaster,
    )
    .unwrap();
    assert!(encounter.is_current(&runtime));
    assert!(runtime.arbaziloth_shields(forgemaster).is_none());
    for (phase, health) in [100, 80, 60, 40].into_iter().enumerate() {
        let occurrence = format!("arbaziloth-phase-{phase}");
        let binding = format!("{occurrence}\0shield-test");
        let command = oteryn_gameplay_entities::OwnerDamageCommand {
            target: boss_key.as_bytes(),
            occurrence: occurrence.as_bytes(),
            binding: binding.as_bytes(),
            damage: health,
        };
        let result = runtime
            .borrow_exact_actor_commit_at(0)
            .commit_damage(boss, command)
            .unwrap();
        assert_eq!(result.health_after, health - 20);
        let shields = runtime.arbaziloth_shields_mut(boss).unwrap();
        assert!(shields.step_on_fire());
        assert!(shields.use_rod(100, 100));
        let replay = runtime
            .borrow_exact_actor_commit()
            .commit_damage(boss, command)
            .unwrap();
        assert!(!replay.applied);
        assert!(!runtime.arbaziloth_shields(boss).unwrap().needs_fire());
    }
    assert_eq!(
        encounter.advance(&mut runtime, 3099, |_, _| true).unwrap(),
        None
    );
    assert!(encounter.advance(&mut runtime, 3100, |_, _| false).is_err());
    assert!(runtime.contains_live_creature(boss));
    assert!(runtime.contains_live_creature(forgemaster));
    let enraged = encounter
        .advance(&mut runtime, 3101, |_, at| at == position)
        .unwrap()
        .unwrap();
    assert!(runtime.matches_live_creature_identity(enraged, enraged_key.as_bytes()));
    assert!(!runtime.contains_live_creature(boss));
    assert!(!runtime.contains_live_creature(forgemaster));
    assert_eq!(
        encounter.advance(&mut runtime, 3102, |_, _| true).unwrap(),
        None
    );
    assert!(!runtime.arbaziloth_doomforge_open());
    assert!(encounter.projected_death(&mut runtime, enraged).is_err());
    lethal(&mut runtime, enraged, enraged_key);
    assert!(encounter.projected_death(&mut runtime, enraged).unwrap());
    assert!(!encounter.projected_death(&mut runtime, enraged).unwrap());
    assert!(runtime.arbaziloth_doomforge_open());
    assert_eq!(
        encounter.victors(&runtime).unwrap().unwrap(),
        &[(player, session)]
    );
    runtime.remove_encounter_actor(enraged).unwrap();
    assert!(
        encounter.is_current(&runtime),
        "projected corpse retains the victory"
    );
    let actors = runtime
        .commit_quest_creature_spawn(&[
            (boss_key, 100, position),
            (
                forgemaster_key,
                100,
                MovementLocalPosition {
                    x: 34031,
                    ..position
                },
            ),
        ])
        .unwrap();
    let next = arbaziloth::ArbazilothEncounter::bind(
        &mut runtime,
        &[(player, session)],
        actors[0],
        actors[1],
    )
    .unwrap();
    assert!(!runtime.arbaziloth_doomforge_open());
    runtime.remove_encounter_actor(actors[0]).unwrap();
    assert!(!next.is_current(&runtime));
}

#[test]
fn staged_damage_requires_distinct_projected_deaths_and_cancels_threshold_hit() {
    use oteryn_gameplay_entities::carrier::{
        ActorState, LocalPosition, encounter_damage::EncounterDamageRule,
    };
    use oteryn_gameplay_entities::*;

    const GUARD: &str = "fixture:creature.guard";
    const BOSS: &str = "fixture:creature.boss";
    const GATE: &str = "fixture:creature.gate";
    const ROLES: &[Role] = &[
        Role {
            creature: GUARD,
            after: 0,
        },
        Role {
            creature: GUARD,
            after: 0,
        },
        Role {
            creature: BOSS,
            after: 0,
        },
    ];
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reservation).unwrap();
    let party = [(player, session)];
    let [first, second, boss, gate, outsider] = [GUARD, GUARD, BOSS, GATE, GUARD].map(|key| {
        ExactActorRef(
            runtime
                .admit_encounter_fixture_actor(
                    ActorState(0),
                    key,
                    100,
                    Some(LocalPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    }),
                )
                .unwrap(),
        )
    });
    let mut fight = super::staged_damage::StagedDamage::bind(
        &mut runtime,
        Plan {
            roles: ROLES,
            terminal: 4,
        },
        &party,
        &[first, second, boss],
        gate,
        50,
    )
    .unwrap();
    assert!(fight.projected_death(&mut runtime, second).is_err());
    lethal(&mut runtime, outsider, GUARD);
    assert!(fight.projected_death(&mut runtime, outsider).is_err());
    lethal(&mut runtime, first, GUARD);
    assert!(fight.projected_death(&mut runtime, first).unwrap());
    assert!(!fight.projected_death(&mut runtime, first).unwrap());
    assert_eq!(
        runtime.encounter_damage_rule(gate),
        Some(EncounterDamageRule::Immune)
    );
    lethal(&mut runtime, second, GUARD);
    assert!(fight.projected_death(&mut runtime, second).unwrap());
    fight.arm(&mut runtime).unwrap();
    let command = OwnerDamageCommand {
        target: GATE.as_bytes(),
        occurrence: b"threshold",
        binding: b"threshold\0hit",
        damage: 100,
    };
    let hit = runtime
        .borrow_exact_actor_commit()
        .commit_damage(gate, command)
        .unwrap();
    assert_eq!(hit.health_before, hit.health_after);
    assert!(fight.gate_reached(&runtime));
    assert!(fight.victors(&runtime).unwrap().is_none());
    fight.open(&mut runtime, 0).unwrap();
    assert!(!runtime.contains_live_creature(gate));
    lethal(&mut runtime, boss, BOSS);
    assert!(fight.projected_death(&mut runtime, boss).unwrap());
    assert_eq!(fight.victors(&runtime).unwrap(), Some(party.as_slice()));
}

#[test]
fn w16_mimar_two_cannons_cycle_exact_native_boss_and_preserve_health() {
    use mimar::{BOSS, Cannon, MimarEncounter};
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};
    use oteryn_gameplay_entities::*;

    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reservation).unwrap();
    let party = [(player, session)];
    // Native phase fixture space, independent of the unqualified Mimar room.
    let position = LocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let spawn = |runtime: &mut ChannelRuntimeV1, identity, health| {
        ExactActorRef(
            runtime
                .admit_encounter_fixture_actor(ActorState(0), identity, health, Some(position))
                .unwrap(),
        )
    };
    let boss = spawn(&mut runtime, BOSS, 50_000);
    let rematch = spawn(&mut runtime, "oteryn:creature.mimar_haffar_final", 65_000);
    assert!(MimarEncounter::bind(&mut runtime, &party, rematch, 0).is_err());
    let mut fight = MimarEncounter::bind(&mut runtime, &party, boss, 0).unwrap();
    assert!(MimarEncounter::bind(&mut runtime, &party, boss, 0).is_err());
    let hit = |runtime: &mut ChannelRuntimeV1, now, occurrence: &[u8], damage| {
        let binding = [occurrence, b"\0w16"].concat();
        runtime
            .borrow_exact_actor_commit_at(now)
            .commit_damage(
                boss,
                OwnerDamageCommand {
                    target: BOSS.as_bytes(),
                    occurrence,
                    binding: &binding,
                    damage,
                },
            )
            .unwrap()
    };
    assert!(runtime.native_callback_movement_locked(boss).unwrap());
    assert_eq!(
        hit(&mut runtime, 1, b"shielded", 100_000).health_after,
        50_000
    );
    assert!(
        !fight
            .load_cannon(&mut runtime, party[0], Cannon::Southwest, 2, |_| false)
            .unwrap()
    );
    let mut spent = 0;
    let mut consume = |key: &str| {
        assert_eq!(key, "oteryn:item.tibia.i54267");
        spent += 1;
        true
    };
    for (cycle, start) in [10, 50_000].into_iter().enumerate() {
        let expected_hp = 50_000 - cycle as i64 * 1_000;
        for _ in 0..10 {
            assert!(
                fight
                    .load_cannon(
                        &mut runtime,
                        party[0],
                        Cannon::Southwest,
                        start,
                        &mut consume
                    )
                    .unwrap()
            );
        }
        assert!(
            !fight
                .load_cannon(
                    &mut runtime,
                    party[0],
                    Cannon::Southwest,
                    start,
                    &mut consume
                )
                .unwrap()
        );
        assert!(runtime.native_callback_movement_locked(boss).unwrap());
        for _ in 0..9 {
            assert!(
                fight
                    .load_cannon(
                        &mut runtime,
                        party[0],
                        Cannon::Southeast,
                        start,
                        &mut consume
                    )
                    .unwrap()
            );
        }
        let one_short = format!("one-short-{cycle}");
        assert_eq!(
            hit(&mut runtime, start, one_short.as_bytes(), 100_000).health_after,
            expected_hp
        );
        assert!(
            fight
                .load_cannon(
                    &mut runtime,
                    party[0],
                    Cannon::Southeast,
                    start,
                    &mut consume
                )
                .unwrap()
        );
        assert!(!runtime.native_callback_movement_locked(boss).unwrap());
        assert!(!hit(&mut runtime, start, one_short.as_bytes(), 100_000).applied);
        assert!(
            !fight
                .load_cannon(
                    &mut runtime,
                    party[0],
                    Cannon::Southwest,
                    start,
                    &mut consume
                )
                .unwrap()
        );

        let open = format!("open-{cycle}");
        let end = start + 45_000;
        assert_eq!(
            hit(&mut runtime, end - 1, open.as_bytes(), 1_000).health_after,
            expected_hp - 1_000
        );

        let before = runtime.read_actor_position(boss).unwrap();
        let center = before.position();
        let moved = MovementLocalPosition {
            x: center.x + 1,
            ..center
        };
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(boss, before, moved)
            .unwrap();
        let expired = format!("expired-{cycle}");
        assert_eq!(
            hit(&mut runtime, end, expired.as_bytes(), 100_000).health_after,
            expected_hp - 1_000
        );
        assert!(fight.advance(&mut runtime, end, |_, _| false).is_err());
        assert!(runtime.native_callback_movement_locked(boss).unwrap());
        assert_eq!(runtime.read_actor_position(boss).unwrap().position(), moved);
        fight
            .advance(&mut runtime, end + 1, |_, at| at == center)
            .unwrap();
        assert_eq!(
            runtime.read_actor_position(boss).unwrap().position(),
            center
        );
        let reclosed = format!("reclosed-{cycle}");
        assert_eq!(
            hit(&mut runtime, end + 1, reclosed.as_bytes(), 100_000).health_after,
            expected_hp - 1_000
        );
    }
    assert_eq!(spent, 40);

    // A third load can settle only the same exact native death, once.
    for cannon in [Cannon::Southwest, Cannon::Southeast] {
        for _ in 0..10 {
            assert!(
                fight
                    .load_cannon(&mut runtime, party[0], cannon, 100_000, |_| true)
                    .unwrap()
            );
        }
    }
    assert_eq!(
        hit(&mut runtime, 100_001, b"lethal", 48_000).health_after,
        0
    );
    assert!(fight.projected_death(&mut runtime, boss).is_err());
    let mut death = runtime.borrow_combat_death();
    let receipt = death.committed_lethal_receipt(boss).unwrap();
    death.project_committed_lethal(receipt).unwrap();
    assert!(fight.projected_death(&mut runtime, boss).unwrap());
    assert!(!fight.projected_death(&mut runtime, boss).unwrap());
    assert_eq!(fight.victors(&runtime).unwrap(), Some(party.as_slice()));

    let fresh = spawn(&mut runtime, BOSS, 50_000);
    let fresh_fight = MimarEncounter::bind(&mut runtime, &party, fresh, 100_000).unwrap();
    assert!(runtime.native_callback_movement_locked(fresh).unwrap());
    fresh_fight
        .advance(&mut runtime, 999_999, |_, _| true)
        .unwrap();
    assert!(runtime.contains_live_creature(fresh));
    assert!(
        !fresh_fight
            .load_cannon(&mut runtime, party[0], Cannon::Southwest, 1_000_000, |_| {
                true
            })
            .unwrap()
    );
    fresh_fight
        .advance(&mut runtime, 1_000_000, |_, _| true)
        .unwrap();
    assert!(!runtime.contains_live_creature(fresh));
    assert!(fresh_fight.victors(&runtime).unwrap().is_none());
    assert!(runtime.contains_live_creature(rematch));
}

#[test]
fn ferumbras_linked_deaths_require_exact_actors_and_retry_at_the_recorded_position()
-> Result<(), CarrierError> {
    use crate::content::creature_policy::CompiledCreaturePolicies;
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        ChannelContentPin::test(world),
    )?;
    runtime.install_companion_policies(
        CompiledCreaturePolicies::from_active_artifact(
            runtime.content_pin().server_artifact_digest(),
            ferumbras::plan()
                .roles
                .iter()
                .map(|role| role.creature)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(policy)
                .collect(),
        )
        .unwrap(),
    )?;
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session)?;
    let player = runtime.commit_fresh_session(reservation)?;
    let anchor = MovementLocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let mut fight =
        ferumbras::FerumbrasEncounter::bind(&mut runtime, (player, session), anchor, |_, _| true)?;
    let foreign = runtime.commit_quest_creature_spawn(&[(ferumbras::SPLINTER, 100, anchor)])?[0];
    assert!(!fight.contains(foreign));
    assert!(fight.projected_death(&mut runtime, foreign).is_err());
    let splinters: Vec<_> = fight.phase.actors[..ferumbras::SPLINTER_COUNT]
        .iter()
        .copied()
        .flatten()
        .collect();
    assert_eq!(splinters.len(), ferumbras::SPLINTER_COUNT);
    let kill = |runtime: &mut ChannelRuntimeV1, actor, key: &str| -> Result<(), CarrierError> {
        runtime.borrow_exact_actor_commit().commit_damage(
            actor,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: b"ferumbras-phase-death",
                binding: b"ferumbras-phase-death\0lethal",
                damage: 100,
            },
        )?;
        let mut owner = runtime.borrow_combat_death();
        let receipt = owner.committed_lethal_receipt(actor)?;
        owner.project_committed_lethal(receipt)?;
        Ok(())
    };
    for (ordinal, actor) in splinters.into_iter().enumerate() {
        let before = runtime.read_actor_position(actor)?;
        let death_cell = MovementLocalPosition {
            x: anchor.x + 1,
            ..anchor
        };
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(actor, before, death_cell)?;
        assert!(fight.projected_death(&mut runtime, actor).is_err());
        kill(&mut runtime, actor, ferumbras::SPLINTER)?;
        let (_, at) = runtime.borrow_combat_death().projected_death(actor)?;
        assert!(fight.projected_death(&mut runtime, actor)?);
        assert!(!fight.projected_death(&mut runtime, actor)?);
        assert!(fight.advance(&mut runtime, |_, _| false).is_err());
        runtime.remove_encounter_actor(actor)?;
        assert!(runtime.read_actor_position(actor).is_err());
        fight.advance(&mut runtime, |_, _| true)?;
        fight.advance(&mut runtime, |_, _| true)?;
        if ordinal + 1 < ferumbras::SPLINTER_COUNT {
            let essence = fight.phase.actors[ferumbras::SPLINTER_COUNT + ordinal].unwrap();
            assert!(runtime.matches_live_creature_identity(essence, ferumbras::ESSENCE.as_bytes()));
            assert_eq!(runtime.read_actor_position(essence)?.position(), at);
            assert!(kill(&mut runtime, essence, ferumbras::ESSENCE).is_err());
            assert_eq!(fight.phase.actors[ferumbras::DESTABILIZED_ROLE], None);
        }
    }
    let destabilized = fight.phase.actors[ferumbras::DESTABILIZED_ROLE].unwrap();
    assert_eq!(fight.terminal(), None);
    assert!(!fight.completed(&runtime));
    let before = runtime.read_actor_position(destabilized)?;
    runtime
        .borrow_movement_position()
        .commit_creature_relocation(
            destabilized,
            before,
            MovementLocalPosition {
                y: anchor.y + 1,
                ..anchor
            },
        )?;
    kill(&mut runtime, destabilized, ferumbras::DESTABILIZED)?;
    assert!(fight.projected_death(&mut runtime, destabilized)?);
    fight.advance(&mut runtime, |_, _| true)?;
    let shell = fight.terminal().unwrap();
    assert_ne!(shell, destabilized);
    assert_eq!(runtime.read_actor_position(shell)?.position(), anchor);
    assert!(!fight.completed(&runtime));
    kill(&mut runtime, shell, ferumbras::SHELL)?;
    assert!(fight.projected_death(&mut runtime, shell)?);
    assert!(fight.completed(&runtime));
    Ok(())
}

#[test]
fn king_zelos_linked_life_commits_and_replays_across_exact_actors() -> Result<(), CarrierError> {
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).map_err(|_| CarrierError::WrongScope)?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).map_err(|_| CarrierError::WrongScope)?,
        NodeId::decode(&uuid(3)).map_err(|_| CarrierError::WrongScope)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        ChannelContentPin::test(world),
    )?;
    let key = "oteryn:creature.shard_of_magnor";
    let actors = (100..104)
        .map(|x| {
            runtime.admit_encounter_actor(
                key,
                100,
                MovementLocalPosition {
                    x,
                    y: 100,
                    floor: 7,
                },
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let shards: [ExactActorRef; 4] = actors.try_into().map_err(|_| CarrierError::PlanConflict)?;
    gates::link_life(&mut runtime, shards, key)?;
    let hit = OwnerDamageCommand {
        target: key.as_bytes(),
        occurrence: b"linked-hit",
        binding: b"linked-hit\0test",
        damage: 30,
    };
    let first = runtime
        .borrow_exact_actor_commit()
        .commit_damage(shards[0], hit)?;
    assert!(first.applied);
    assert_eq!(first.health_after, 70);
    assert!(
        !runtime
            .borrow_exact_actor_commit()
            .commit_damage(shards[3], hit)?
            .applied
    );
    assert!(
        shards
            .iter()
            .all(|&actor| runtime.live_creature_health(actor) == Some(70))
    );
    runtime.remove_encounter_actor(shards[3])?;
    assert!(
        runtime
            .borrow_exact_actor_commit()
            .commit_damage(
                shards[0],
                OwnerDamageCommand {
                    occurrence: b"stale-member",
                    binding: b"stale-member\0test",
                    ..hit
                }
            )
            .is_err()
    );
    assert_eq!(runtime.live_creature_health(shards[0]), Some(70));
    Ok(())
}

#[test]
fn health_phase_floor_prevents_overshoot_and_releases_damage() {
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let key = "oteryn:creature.rat";
    let first = ExactActorRef(
        runtime
            .admit_encounter_fixture_actor(
                oteryn_gameplay_entities::carrier::ActorState(0),
                key,
                100,
                None,
            )
            .unwrap(),
    );
    let hit = |runtime: &mut ChannelRuntimeV1, occurrence: &'static [u8]| {
        runtime.borrow_exact_actor_commit().commit_damage(
            first,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence,
                binding: &[occurrence, b"\0phase-floor"].concat(),
                damage: 100,
            },
        )
    };
    runtime.set_encounter_damage_floor(first, Some(25)).unwrap();
    assert_eq!(hit(&mut runtime, b"first").unwrap().health_after, 25);
    runtime.set_encounter_damage_floor(first, None).unwrap();
    assert_eq!(hit(&mut runtime, b"first").unwrap().health_after, 25);
    assert_eq!(hit(&mut runtime, b"second").unwrap().health_after, 0);
}

#[test]
fn q115_curse_transfer_restarts_clock_and_cannot_bounce_or_rescue_expired_holder() {
    use super::timed::{CurseStage, TransferableCurse};
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let mut player = |tag| {
        let session = GameSessionId::decode(&uuid(tag)).unwrap();
        let reserved = runtime.reserve_fresh_session(session).unwrap();
        runtime.commit_fresh_session(reserved).unwrap()
    };
    let first = player(4);
    let second = player(5);
    let mut curse = TransferableCurse::new(15_000, 10_000);
    assert!(curse.start(first, 1_000));
    assert!(!curse.start(second, 2_000));
    assert_eq!(curse.status(16_000), Some((first, CurseStage::Second)));
    assert!(curse.transfer(first, second, 20_000));
    assert!(!curse.transfer(second, first, 21_000));
    assert_eq!(curse.status(34_999), Some((second, CurseStage::First)));
    assert_eq!(curse.status(35_000), Some((second, CurseStage::Second)));
    assert_eq!(curse.status(45_000), Some((second, CurseStage::Eject)));
    assert!(!curse.transfer(second, player(6), 45_000));
    curse.clear();
    assert!(curse.start(first, 45_001));
}

#[test]
fn q115_native_damage_honors_window_and_reset_floor() {
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let boss = ExactActorRef(
        runtime
            .admit_encounter_fixture_actor(
                oteryn_gameplay_entities::carrier::ActorState(0),
                "oteryn:creature.faceless_bane",
                100,
                None,
            )
            .unwrap(),
    );
    gates::protect(&mut runtime, &[boss]).unwrap();
    let hit = |runtime: &mut ChannelRuntimeV1, now, occurrence, binding| {
        runtime.borrow_exact_actor_commit_at(now).commit_damage(
            boss,
            OwnerDamageCommand {
                target: b"oteryn:creature.faceless_bane",
                occurrence,
                binding,
                damage: 100,
            },
        )
    };
    assert!(hit(&mut runtime, 100, b"closed", b"closed\0hit").is_err());
    gates::open_until(&mut runtime, boss, 160, 20).unwrap();
    let result = hit(&mut runtime, 101, b"open", b"open\0hit").unwrap();
    assert_eq!(result.health_after, 20);
    let repeat = hit(&mut runtime, 102, b"open", b"open\0hit").unwrap();
    assert_eq!(repeat.health_after, 20);
    assert!(hit(&mut runtime, 160, b"expired", b"expired\0hit").is_err());
}

#[test]
fn timed_phase_window_authorizes_only_current_native_damage() -> Result<(), CarrierError> {
    use oteryn_gameplay_entities::carrier::{ActorState, LocalPosition};
    use oteryn_gameplay_entities::*;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        ChannelContentPin::test(world),
    )?;
    let key = "oteryn:creature.mimar_haffar";
    let boss = ExactActorRef(runtime.admit_encounter_fixture_actor(
        ActorState(0),
        key,
        100,
        Some(LocalPosition {
            x: 100,
            y: 100,
            floor: 7,
        }),
    )?);
    timed::publish_window(&mut runtime, boss, None)?;
    let mut phase = crate::bosses::summer_2026::mimar_cannons()?;
    assert!(phase.charge(10, 0, 100, None)?);
    assert!(phase.charge(20, 1, 100, None)?);
    timed::publish_window(&mut runtime, boss, phase.window())?;
    let mut damage = |now, occurrence: &[u8]| {
        let binding = [occurrence, b"\0timed-window-hit"].concat();
        runtime.borrow_exact_actor_commit_at(now).commit_damage(
            boss,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence,
                binding: &binding,
                damage: 5,
            },
        )
    };
    assert!(damage(19, b"before-open").is_err());
    assert!(damage(20, b"on-open").is_ok());
    assert!(damage(45_019, b"last-open").is_ok());
    assert!(damage(45_020, b"closed").is_err());
    assert!(!damage(45_020, b"last-open")?.applied);
    assert!(
        runtime
            .borrow_exact_actor_commit_at(45_020)
            .commit_raw_creature_damage_batch(
                &[boss],
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: b"closed-batch",
                    binding: b"closed-batch\0timed-window-hit",
                    damage: 5,
                },
                |_| Ok(()),
            )
            .is_err()
    );
    assert_eq!(runtime.read_encounter_fixture_health(boss), 90);
    Ok(())
}
