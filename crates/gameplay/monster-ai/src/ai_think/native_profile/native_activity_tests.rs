//! Actual pinned native policies/current Instance census; no callback authority is fabricated.
#![allow(
    clippy::expect_used,
    reason = "source fixture assertions require explicit failures"
)]
use super::*;
use crate::ai_think::summon_plan::MonsterThinkReader;
use oteryn_gameplay_entities::{
    ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
    ConditionSourceKind, ConditionValues, NativeSummonAdmissionSpec,
};

fn uuid(tag: u8) -> [u8; 16] {
    [1, 144, 0, 0, 0, tag, 112, 0, 128, 0, 0, 0, 0, 0, 0, tag]
}
fn at(x: i32, y: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor: 7 }
}
fn run(
    case: impl FnOnce(&NativeGameplayState, ChannelRuntimeV1) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let world = crate::content::native_gameplay_test_world_id()
                .map_err(|error| format!("{error:?}"))?;
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let native = crate::content::native_gameplay::retained_callback_native_fixture_at(
                world, &manifest,
            );
            let scope = crate::foundation::RuntimeScopeRefV1::instance(world, uuid(2))
                .map_err(|error| format!("{error:?}"))?;
            let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
                scope,
                crate::foundation::NodeId::decode(&uuid(3)).map_err(|e| format!("{e:?}"))?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                16,
                crate::content::channel_content_pin::ChannelContentPin::from_activation(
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
            case(&native, runtime)
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "native activity test thread".to_owned())?
}
fn actor(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    position: MovementLocalPosition,
) -> Result<ExactActorRef, String> {
    runtime
        .spawn_arena_opponent(key, position, |_, _| Some(true))
        .map_err(|error| format!("{error:?}"))
}
fn reference(
    native: &NativeGameplayState,
    key: &str,
) -> Result<crate::content::ProjectV2DefinitionRef, String> {
    native
        .creature_profiles()
        .records
        .iter()
        .find(|record| record.profile.target.key == key)
        .map(|record| record.profile.target.clone())
        .ok_or_else(|| format!("actual native {key}"))
}
struct NoSummons {
    called: bool,
}
impl MonsterThinkReader for NoSummons {
    async fn summon_facts(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ThinkOccurrence,
        _: Option<ExactActorRef>,
        _: Option<&[MovementLocalPosition]>,
    ) -> Option<super::super::profile_schedule::MonsterSummonFacts> {
        self.called = true;
        None
    }
}
fn think(
    table: &mut CreatureAiTable,
    runtime: &mut ChannelRuntimeV1,
    players: &[super::super::targeting::TargetCandidate],
    now: u64,
) -> Result<Vec<(ExactActorRef, ThinkReport)>, String> {
    let root = super::super::think_tests::root();
    let revisions = super::super::think_tests::revisions();
    let batch = table
        .reserve_current_thinks(runtime, now)
        .ok_or("current source reserve")?;
    let mut reader = NoSummons { called: false };
    let polled = {
        let future = table.run_reserved_current_thinks(
            runtime,
            batch,
            &root,
            &revisions,
            players,
            &mut reader,
            |_, _, _, _, _| {},
        );
        let mut future = std::pin::pin!(future);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        std::future::Future::poll(future.as_mut(), &mut context)
    };
    assert!(
        !reader.called,
        "the actual test creature has no summon schedule"
    );
    match polled {
        std::task::Poll::Ready(reports) => Ok(reports),
        std::task::Poll::Pending => Err("no source summon IO".into()),
    }
}

#[test]
fn srx3_fresh_native_empty_instance_has_no_invented_first_think() -> Result<(), String> {
    run(|native, mut runtime| {
        let rat = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(
                &runtime,
                native,
                rat,
                &reference(native, "oteryn:creature.rat")?,
                0,
            )
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            table.due(rat),
            None,
            "Game.placeCreature has no player spectator and ordinary fresh monster starts idle"
        );
        assert!(
            table
                .reserve_current_thinks(&mut runtime, 0)
                .expect("source reserve")
                .occurrences()
                .is_empty()
        );
        Ok(())
    })
}

#[test]
fn srx3_native_monster_uses_symmetric_eleven_tile_source_perception() -> Result<(), String> {
    run(|native, mut runtime| {
        let rat = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let session =
            crate::foundation::GameSessionId::decode(&uuid(4)).map_err(|e| format!("{e:?}"))?;
        let reserved = runtime
            .reserve_fresh_session(session)
            .map_err(|e| format!("{e:?}"))?;
        let player = runtime
            .commit_fresh_session(reserved)
            .map_err(|e| format!("{e:?}"))?;
        runtime
            .initialize_pinned_test_position(player, at(111, 111))
            .map_err(|e| format!("{e:?}"))?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(
                &runtime,
                native,
                rat,
                &reference(native, "oteryn:creature.rat")?,
                0,
            )
            .map_err(|e| format!("{e:?}"))?;
        let players = [super::super::targeting::TargetCandidate {
            actor: player,
            position: at(111, 111),
            eligible: true,
            invisible: false,
            recifar_disguise: false,
            health: 100,
            damage: 0,
        }];
        let reports = think(&mut table, &mut runtime, &players, 0)?;
        assert_eq!(reports.len(), 1);
        assert_eq!(
            reports[0].1.target,
            Some(player),
            "source Creature.canSee uses11x11, independently of client8x6 view"
        );
        assert!(!reports[0].1.idle);
        Ok(())
    })
}

#[test]
fn native_monster_think_emits_one_authored_voice_when_due() -> Result<(), String> {
    run(|native, mut runtime| {
        let position = at(100, 100);
        let rat = actor(&mut runtime, "oteryn:creature.rat", position)?;
        let session =
            crate::foundation::GameSessionId::decode(&uuid(4)).map_err(|e| format!("{e:?}"))?;
        let reserved = runtime
            .reserve_fresh_session(session)
            .map_err(|e| format!("{e:?}"))?;
        let player = runtime
            .commit_fresh_session(reserved)
            .map_err(|e| format!("{e:?}"))?;
        let next_tile = at(101, 100);
        runtime
            .initialize_pinned_test_position(player, next_tile)
            .map_err(|e| format!("{e:?}"))?;
        let players = [super::super::targeting::TargetCandidate {
            actor: player,
            position: next_tile,
            eligible: true,
            invisible: false,
            recifar_disguise: false,
            health: 100,
            damage: 0,
        }];

        let creature = reference(native, "oteryn:creature.rat")?;
        let profile = project_native(&runtime, native, &creature).map_err(|e| format!("{e:?}"))?;
        let mut behavior = profile.behavior().clone();
        let voices = behavior
            .voices
            .as_mut()
            .ok_or("native projection lost the Rat voice")?;
        assert_eq!(voices.entries[0].text, "Meep!");
        // Make the due roll certain without changing the admitted content fixture on disk.
        voices.chance_ppm = 1_000_000;
        let interval = voices.interval_ms;
        let profile =
            CreatureBehaviourProfile::project_native(Some(&behavior), profile.abilities())
                .map_err(|e| format!("{e:?}"))?;
        let mut table = CreatureAiTable::default();
        table.admit(CreatureAiState::new(rat, profile, position), 0);

        let step = CREATURE_THINK_INTERVAL_MILLIS;
        let due_tick = interval.div_ceil(step);
        for tick in 1..=due_tick + 1 {
            let now = table.due(rat).ok_or("active Rat has no scheduled think")?;
            let reports = think(&mut table, &mut runtime, &players, now)?;
            assert_eq!(reports.len(), 1);
            assert_eq!(
                reports[0].1.voice_index,
                (tick == due_tick).then_some(0),
                "one Rat voice on the due think only"
            );
            assert!(think(&mut table, &mut runtime, &players, now)?.is_empty());
        }
        Ok(())
    })
}

#[test]
fn srx3_fresh_native_canonical_condition_prevents_idle_without_players() -> Result<(), String> {
    run(|native, mut runtime| {
        let rat = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let definition = ConditionDefinition::new(
            "source.native.activity",
            1,
            ConditionValues::Light {
                level: 4,
                duration_ms: 5000,
            },
        )
        .ok_or("source light")?;
        let root = super::super::think_tests::root();
        let plan = runtime
            .prepare_actor_condition(
                rat,
                None,
                ActorConditionTransition::Apply {
                    definition: &definition,
                    source: ConditionSource {
                        actor: rat,
                        session: None,
                        kind: ConditionSourceKind::SelfUse,
                    },
                    immunities: &[],
                    facts: ApplicationFacts {
                        now: 0,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: false,
                        decision_root: &root,
                        occurrence: oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(
                            [3; 16],
                        ),
                    },
                },
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .map_err(|e| format!("{e:?}"))?;
        runtime
            .commit_actor_condition(
                &plan,
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .map_err(|e| format!("{e:?}"))?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(
                &runtime,
                native,
                rat,
                &reference(native, "oteryn:creature.rat")?,
                0,
            )
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(table.due(rat), Some(0));
        let reports = think(&mut table, &mut runtime, &[], 0)?;
        assert!(!reports[0].1.idle);
        assert_eq!(table.due(rat), Some(1_000_000));
        Ok(())
    })
}

#[test]
fn srx3_native_default_faction_intrinsic_summon_stays_active_without_players() -> Result<(), String>
{
    run(|native, mut runtime| {
        let parent = actor(&mut runtime, "oteryn:creature.demon", at(100, 100))?;
        let child_ref = reference(native, "oteryn:creature.fire_elemental")?;
        let record = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target == child_ref)
            .ok_or("actual fire elemental")?;
        let Data::Creature(cp) = &record.profile.data else {
            return Err("actual creature family".into());
        };
        let parent_ref = reference(native, "oteryn:creature.demon")?;
        let parent_record = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target == parent_ref)
            .ok_or("actual demon")?;
        let Data::Behavior(behavior) = &parent_record
            .behavior
            .as_ref()
            .ok_or("demon behavior")?
            .data
        else {
            return Err("actual behavior family".into());
        };
        let summons = behavior.summons.as_ref().ok_or("actual demon summons")?;
        let (index, entry) = summons
            .entries
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.creature == child_ref)
            .ok_or("actual source summon slot")?;
        let spec = NativeSummonAdmissionSpec::qualified(
            &parent_ref.key,
            &child_ref.key,
            i64::try_from(cp.health.ok_or("native HP")?).map_err(|e| e.to_string())?,
            index,
            summons.max_summons,
            entry.count,
            native.source_digest(),
        )
        .map_err(|e| format!("{e:?}"))?;
        let stamp = runtime.issue_owner_work().map_err(|e| format!("{e:?}"))?;
        let child = runtime
            .admit_current_native_summon(stamp, parent, &spec, at(101, 100))
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            runtime
                .native_summon_role(child)
                .map_err(|e| format!("{e:?}"))?,
            Some(parent)
        );
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(&runtime, native, child, &child_ref, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(table.due(child), Some(0));
        let reports = think(&mut table, &mut runtime, &[], 0)?;
        assert!(
            !reports[0].1.idle,
            "default-faction source intrinsic summon is not an idle ordinary creature"
        );
        assert_eq!(table.due(child), Some(1_000_000));
        Ok(())
    })
}

#[test]
fn srx3_fresh_native_spawn_return_fact_keeps_off_home_creature_active() -> Result<(), String> {
    run(|native, mut runtime| {
        let rat = actor(&mut runtime, "oteryn:creature.rat", at(101, 100))?;
        let reference = reference(native, "oteryn:creature.rat")?;
        let profile = project_native(&runtime, native, &reference).map_err(|e| format!("{e:?}"))?;
        let mut state = CreatureAiState::new(rat, profile, at(100, 100));
        // A controlled AI input, not a map placement grant. The actual native
        // admission above populates this same private field exclusively from
        // runtime.creature_spawn_cell; the movement owner still owns all steps.
        state.spawn = Some(at(100, 100));
        state.creature_key = Some(reference.key);
        state.creature_revision = Some(reference.revision);
        let mut table = CreatureAiTable::default();
        table
            .admit_current_native_state(&runtime, state, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(table.due(rat), Some(0));
        let reports = think(&mut table, &mut runtime, &[], 0)?;
        assert!(matches!(reports[0].1.goal,MovementGoal::WalkBack{spawn} if spawn==at(100,100)));
        assert!(!reports[0].1.idle);
        assert_eq!(table.due(rat), Some(1_000_000));
        Ok(())
    })
}

#[test]
fn srx3_native_game_created_birth_position_is_not_a_cpp_spawn_zone() -> Result<(), String> {
    run(|native, mut runtime| {
        let rat = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let before = runtime
            .read_actor_position(rat)
            .map_err(|e| format!("{e:?}"))?;
        runtime
            .borrow_movement_position()
            .commit_creature_relocation(rat, before, at(101, 100))
            .map_err(|e| format!("{e:?}"))?;
        let reference = reference(native, "oteryn:creature.rat")?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(&runtime, native, rat, &reference, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            table.due(rat),
            None,
            "Crystal Monster::isInSpawnLocation returns true without spawnMonster; a Game-created birth position grants no walkback or initial onThink"
        );
        assert!(think(&mut table, &mut runtime, &[], 0)?.is_empty());
        Ok(())
    })
}

#[test]
fn srx3_plagirath_registered_spell_flag_selects_actual_native_target_without_profile_rewrite()
-> Result<(), String> {
    run(|native, mut runtime| {
        let key = "oteryn:creature.plagirath";
        let source = reference(native, key)?;
        let caster = actor(&mut runtime, key, at(100, 100))?;
        let session = crate::foundation::GameSessionId::decode(&uuid(77))
            .map_err(|error| format!("{error:?}"))?;
        let reservation = runtime
            .reserve_fresh_session(session)
            .map_err(|error| format!("{error:?}"))?;
        let player = runtime
            .commit_fresh_session(reservation)
            .map_err(|error| format!("{error:?}"))?;
        runtime
            .initialize_pinned_test_position(player, at(101, 100))
            .map_err(|error| format!("{error:?}"))?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(&runtime, native, caster, &source, 0)
            .map_err(|error| format!("{error:?}"))?;
        let players = [super::super::targeting::TargetCandidate {
            actor: player,
            position: at(101, 100),
            eligible: true,
            invisible: false,
            recifar_disguise: false,
            health: 100,
            damage: 0,
        }];
        let before = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target == source)
            .ok_or("actual native Plagirath")?
            .clone();
        let mut selected = false;
        for sequence in 0..1024_u64 {
            let reports = think(&mut table, &mut runtime, &players, sequence * 1_000_000)?;
            for (_, report) in reports {
                for proposal in report.proposals {
                    if proposal.ability.key == "oteryn:ability.spell.plagirath_bog" {
                        assert_eq!(
                            report.target,
                            Some(player),
                            "actual native AI has an independently selected combat target"
                        );
                        assert_eq!(
                            proposal.target, player,
                            "pinned plagirath_bog.lua65 registered needTarget(true) must reach actual proposal, not caster self"
                        );
                        selected = true;
                    }
                }
            }
            if selected {
                break;
            }
        }
        assert!(
            selected,
            "actual native shared schedule must select source Plagirath callback"
        );
        assert_eq!(
            native
                .creature_profiles()
                .records
                .iter()
                .find(|record| record.profile.target == source),
            Some(&before),
            "source callback targeting projection cannot rewrite any native profile/behavior bytes"
        );
        Ok(())
    })
}

#[test]
fn srx3_native_cross_floor_target_list_keeps_thinks_without_attack_target() -> Result<(), String> {
    run(|native, mut runtime| {
        let mut table = CreatureAiTable::default();
        let reference = reference(native, "oteryn:creature.rat")?;
        let mut candidates = Vec::new();
        let mut cases = Vec::new();
        for (ordinal, floor) in [13, 12, 11].into_iter().enumerate() {
            let x = 100 + i32::try_from(ordinal).map_err(|e| e.to_string())? * 100;
            let caster_at = MovementLocalPosition {
                x,
                y: 100,
                floor: 14,
            };
            let player_at = MovementLocalPosition { floor, ..caster_at };
            let caster = actor(&mut runtime, "oteryn:creature.rat", caster_at)?;
            let session = crate::foundation::GameSessionId::decode(&uuid(80 + ordinal as u8))
                .map_err(|e| format!("{e:?}"))?;
            let reservation = runtime
                .reserve_fresh_session(session)
                .map_err(|e| format!("{e:?}"))?;
            let player = runtime
                .commit_fresh_session(reservation)
                .map_err(|e| format!("{e:?}"))?;
            runtime
                .initialize_pinned_test_position(player, player_at)
                .map_err(|e| format!("{e:?}"))?;
            candidates.push(super::super::targeting::TargetCandidate {
                actor: player,
                position: player_at,
                eligible: true,
                invisible: false,
                recifar_disguise: false,
                health: 100,
                damage: 0,
            });
            table
                .admit_native_creature(&runtime, native, caster, &reference, 0)
                .map_err(|e| format!("{e:?}"))?;
            cases.push((caster, floor >= 12));
        }
        let reports = think(&mut table, &mut runtime, &candidates, 0)?;
        for (caster, perceived) in cases {
            let report = reports.iter().find(|(actor, _)| *actor == caster);
            if perceived {
                let report = &report
                    .ok_or("source +/-2 floor spectator must schedule actual think")?
                    .1;
                assert_eq!(
                    report.target, None,
                    "source isTarget separately requires the same floor"
                );
                assert!(
                    !report.idle,
                    "cross-floor source targetList keeps parked forms active"
                );
                assert_eq!(table.due(caster), Some(1_000_000));
            } else {
                assert!(
                    report.is_none(),
                    "a source floor difference of three grants no initial think"
                );
                assert_eq!(table.due(caster), None);
            }
        }
        Ok(())
    })
}

#[test]
fn bloodjaw_source_retarget_uses_native_viewport_on_the_same_floor() -> Result<(), String> {
    run(|native, mut runtime| {
        const KEY: &str = "oteryn:creature.elder_bloodjaw";
        let bloodjaw = actor(&mut runtime, KEY, at(100, 100))?;
        let mut players = Vec::new();
        for (seed, position, accepted) in [
            (4, at(101, 100), true),
            (5, at(100, 91), true),
            (6, at(89, 100), true),
            (7, at(111, 100), true),
            (8, at(100, 89), true),
            (9, at(100, 111), true),
            (10, at(88, 100), false),
            (11, at(112, 100), false),
            (12, at(100, 88), false),
            (13, at(100, 112), false),
            (
                14,
                MovementLocalPosition {
                    floor: 6,
                    ..at(100, 100)
                },
                false,
            ),
            (
                15,
                MovementLocalPosition {
                    floor: 8,
                    ..at(100, 100)
                },
                false,
            ),
        ] {
            let session = crate::foundation::GameSessionId::decode(&uuid(seed))
                .map_err(|e| format!("{e:?}"))?;
            let reserved = runtime
                .reserve_fresh_session(session)
                .map_err(|e| format!("{e:?}"))?;
            let player = runtime
                .commit_fresh_session(reserved)
                .map_err(|e| format!("{e:?}"))?;
            runtime
                .initialize_pinned_test_position(player, position)
                .map_err(|e| format!("{e:?}"))?;
            players.push((player, position, accepted));
        }
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(&runtime, native, bloodjaw, &reference(native, KEY)?, 0)
            .map_err(|e| format!("{e:?}"))?;
        let stamp = runtime.issue_owner_work().map_err(|e| format!("{e:?}"))?;
        let adjacent = players.first().ok_or("missing adjacent player")?.0;
        // Nine tiles north is outside the client view but inside the native monster view.
        assert!(!super::super::targeting::sees(at(100, 91), at(100, 100)));
        for (player, position, accepted) in players {
            assert!(
                table
                    .set_current_bloodjaw_target(&runtime, stamp, bloodjaw, adjacent, 0)
                    .map_err(|e| format!("{e:?}"))?
            );
            assert_eq!(
                table
                    .set_current_bloodjaw_target(&runtime, stamp, bloodjaw, player, 1)
                    .map_err(|e| format!("{e:?}"))?,
                accepted,
                "source target eligibility at {position:?}"
            );
            assert_eq!(
                table.state(bloodjaw).and_then(|state| state.target()),
                accepted.then_some(player),
                "an out-of-range or cross-floor target must clear the previous target"
            );
        }
        Ok(())
    })
}

struct CatalogReader<'a> {
    native: &'a NativeGameplayState,
    roster_profile: Option<&'a crate::content::ProjectV2DefinitionRef>,
}

impl MonsterThinkReader for CatalogReader<'_> {
    async fn summon_facts(
        &mut self,
        runtime: &ChannelRuntimeV1,
        occurrence: ThinkOccurrence,
        target: Option<ExactActorRef>,
        _: Option<&[MovementLocalPosition]>,
    ) -> Option<super::super::profile_schedule::MonsterSummonFacts> {
        // Isolate the real catalog and count reads from the map, which supplies a clear route.
        use crate::monster_summon::NativeSummonCatalog;
        let catalog = match self.roster_profile {
            Some(creature) => NativeSummonCatalog::from_native(runtime, self.native, creature),
            None => NativeSummonCatalog::for_actor(runtime, self.native, occurrence.actor),
        }
        .ok()?;
        Some(catalog.facts(runtime, occurrence, target))
    }
}

fn adjacent_player(
    runtime: &mut ChannelRuntimeV1,
) -> Result<super::super::targeting::TargetCandidate, String> {
    let session = crate::foundation::GameSessionId::decode(&uuid(77))
        .map_err(|error| format!("{error:?}"))?;
    let reservation = runtime
        .reserve_fresh_session(session)
        .map_err(|error| format!("{error:?}"))?;
    let actor = runtime
        .commit_fresh_session(reservation)
        .map_err(|error| format!("{error:?}"))?;
    let position = at(101, 100);
    runtime
        .initialize_pinned_test_position(actor, position)
        .map_err(|error| format!("{error:?}"))?;
    Ok(super::super::targeting::TargetCandidate {
        actor,
        position,
        eligible: true,
        invisible: false,
        recifar_disguise: false,
        health: 100,
        damage: 0,
    })
}

fn catalog_think(
    state: &mut CreatureAiState,
    runtime: &ChannelRuntimeV1,
    reader: &mut impl MonsterThinkReader,
    players: &[super::super::targeting::TargetCandidate],
    sequence: u64,
) -> Result<ThinkReport, String> {
    let facts = CreatureThinkFacts {
        position: at(100, 100),
        health: u64::MAX,
        has_active_condition: false,
        players,
        now_us: sequence * 1_000_000,
        root: &super::super::think_tests::root(),
        revisions: &super::super::think_tests::revisions(),
    };
    let future = state.think_current(sequence, &facts, runtime, Some(reader), None, None);
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::future::Future::poll(future.as_mut(), &mut context) {
        std::task::Poll::Ready(report) => report.map_err(|error| format!("{error:?}")),
        std::task::Poll::Pending => Err("catalog fixture must be immediately ready".into()),
    }
}

#[test]
fn eshtaba_shaped_native_think_keeps_attacks_with_repeated_summons() -> Result<(), String> {
    use super::super::profile_schedule::ScheduleList;

    run(|native, mut runtime| {
        let key = "oteryn:creature.eshtaba_the_conjurer";
        let creature = reference(native, key)?;
        let caster = actor(&mut runtime, key, at(100, 100))?;
        let player = adjacent_player(&mut runtime)?;
        let profile =
            project_native(&runtime, native, &creature).map_err(|error| format!("{error:?}"))?;
        let attack = &profile.behavior().attacks[0].ability;
        let mut abilities = profile.abilities().clone();
        // Eshtaba's real attack goes to the melee owner. Use a spell body here so
        // this think must emit an attack proposal while retaining the authored summons.
        abilities
            .get_mut(attack)
            .and_then(|ability| ability.details.as_deref_mut())
            .ok_or("Eshtaba attack body")?
            .kind = crate::content::ProjectV2AbilityKind::Spell;
        let shaped = CreatureBehaviourProfile::project_native(Some(profile.behavior()), &abilities)
            .map_err(|error| format!("{error:?}"))?;
        let mut state = CreatureAiState::new(caster, shaped, at(100, 100));
        let mut reader = CatalogReader {
            native,
            roster_profile: None,
        };

        let first = catalog_think(&mut state, &runtime, &mut reader, &[player], 0)?;
        let due = catalog_think(&mut state, &runtime, &mut reader, &[player], 1)?;
        assert_eq!([first.refusal, due.refusal], [None, None]);
        assert_eq!(due.target, Some(player.actor));
        assert_eq!(
            due.proposals
                .iter()
                .filter(|proposal| proposal.list == ScheduleList::Attack)
                .map(|proposal| (&proposal.ability, proposal.entry_index, proposal.target))
                .collect::<Vec<_>>(),
            [(attack, 0, player.actor)]
        );
        assert_eq!(
            catalog_think(&mut state, &runtime, &mut reader, &[player], 1)?,
            due,
            "replaying a think preserves the selected proposals"
        );
        Ok(())
    })
}

#[test]
fn all_native_monster_profiles_think_without_schedule_refusals() -> Result<(), String> {
    run(|native, mut runtime| {
        let caster = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let player = adjacent_player(&mut runtime)?;
        let mut refusals = Vec::new();
        for record in &native.creature_profiles().records {
            let creature = &record.profile.target;
            let profile = project_native(&runtime, native, creature)
                .map_err(|error| format!("{}: {error:?}", creature.key))?;
            // The roster sweep reuses one actor and fresh schedule state for each exact profile.
            let mut state = CreatureAiState::new(caster, profile, at(100, 100));
            let mut reader = CatalogReader {
                native,
                roster_profile: Some(creature),
            };
            for sequence in 0..2 {
                let report = catalog_think(&mut state, &runtime, &mut reader, &[player], sequence)?;
                assert!(!report.over_budget, "{} at think {sequence}", creature.key);
                if let Some(refusal) = report.refusal {
                    refusals.push((creature.key.as_str(), sequence, refusal));
                }
            }
        }
        assert_eq!(refusals, []);
        Ok(())
    })
}

/// Crystal monster.cpp `isOpponent`: a hostile monster attacks the summons of a player as it
/// attacks the player.
#[test]
fn a_wild_monster_targets_the_convinced_creature_of_a_player() -> Result<(), String> {
    use crate::ai_think::companion::CompanionOrder;
    run(|native, mut runtime| {
        let session =
            crate::foundation::GameSessionId::decode(&uuid(4)).map_err(|e| format!("{e:?}"))?;
        let reserved = runtime
            .reserve_fresh_session(session)
            .map_err(|e| format!("{e:?}"))?;
        let player = runtime
            .commit_fresh_session(reserved)
            .map_err(|e| format!("{e:?}"))?;
        runtime
            .initialize_pinned_test_position(player, at(104, 100))
            .map_err(|e| format!("{e:?}"))?;
        let wild = actor(&mut runtime, "oteryn:creature.rat", at(100, 100))?;
        let convinced = actor(&mut runtime, "oteryn:creature.rat", at(101, 100))?;
        let rat = reference(native, "oteryn:creature.rat")?;
        let mut table = CreatureAiTable::default();
        for creature in [wild, convinced] {
            table
                .admit_native_creature(&runtime, native, creature, &rat, 0)
                .map_err(|e| format!("{e:?}"))?;
        }
        assert_eq!(table.due(convinced), Some(0), "wild until it is convinced");

        let snapshot = runtime
            .companion_snapshot(convinced)
            .map_err(|e| format!("{e:?}"))?;
        runtime
            .compare_assign_companion(player, session, &snapshot)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            runtime
                .player_companions()
                .iter()
                .map(|(actor, master, familiar)| (*actor, master.actor, *familiar))
                .collect::<Vec<_>>(),
            [(convinced, player, false)]
        );
        table
            .refresh_current_native_creature(&runtime, native, convinced)
            .map_err(|e| format!("{e:?}"))?;
        assert!(table.state(convinced).is_none(), "its wild thinks are over");
        table
            .admit_companion(&runtime, native, convinced, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert!(table.is_companion(convinced));
        assert_eq!(table.due(convinced), None);
        table
            .refresh_current_native_creature(&runtime, native, convinced)
            .map_err(|e| format!("{e:?}"))?;
        assert!(table.is_companion(convinced), "the refresh keeps it");

        // The player is in view and no legal target; the companion stands in a protection zone.
        let players = [super::super::targeting::TargetCandidate {
            actor: player,
            position: at(104, 100),
            eligible: false,
            invisible: false,
            recifar_disguise: false,
            health: 100,
            damage: 0,
        }];
        let reports = think(&mut table, &mut runtime, &players, 0)?;
        assert_eq!(reports.len(), 1, "the companion does not think with them");
        assert_eq!(reports[0].0, wild);
        assert_eq!(reports[0].1.target, None);

        table.order_companion(
            convinced,
            CompanionOrder {
                attack: None,
                follow: Some(player),
                exposed: true,
                protection: None,
            },
        );
        let now = table.due(wild).ok_or("the wild rat stays awake")?;
        let reports = think(&mut table, &mut runtime, &players, now)?;
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].1.target, Some(convinced));
        assert!(
            reports[0]
                .1
                .proposals
                .iter()
                .all(|proposal| proposal.target != convinced),
            "its melee owner bites the companion; no spell owner is asked"
        );
        Ok(())
    })
}

struct OpenCells;
impl crate::monster_summon::SummonLocationPolicy for OpenCells {
    fn current_target_reachable(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: ExactActorRef,
        _: crate::foundation::RuntimeWorkStamp,
    ) -> Option<bool> {
        Some(true)
    }
    fn current_cell_admits(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: &crate::content::ProjectV2DefinitionRef,
        _: MovementLocalPosition,
        _: crate::foundation::RuntimeWorkStamp,
    ) -> Option<bool> {
        Some(true)
    }
}

/// Crystal monster.cpp:1412-1414 shows each child once: a replayed report brings none.
#[test]
fn a_consumed_report_names_each_child_it_brought_once() -> Result<(), String> {
    run(|native, mut runtime| {
        let parent = actor(&mut runtime, "oteryn:creature.demon", at(100, 100))?;
        let target = adjacent_player(&mut runtime)?;
        let parent_ref = reference(native, "oteryn:creature.demon")?;
        let mut table = CreatureAiTable::default();
        table
            .admit_native_creature(&runtime, native, parent, &parent_ref, 0)
            .map_err(|e| format!("{e:?}"))?;
        let profile =
            project_native(&runtime, native, &parent_ref).map_err(|error| format!("{error:?}"))?;
        let mut state = CreatureAiState::new(parent, profile, at(100, 100));
        let mut reader = CatalogReader {
            native,
            roster_profile: None,
        };
        let mut owner = crate::monster_summon::NativeSummonOwner::default();
        for sequence in 1..200 {
            let report = catalog_think(&mut state, &runtime, &mut reader, &[target], sequence)?;
            if report.summon_proposals.is_empty() {
                continue;
            }
            owner.consume_report(
                &mut runtime,
                &mut table,
                native,
                parent,
                &report,
                &mut OpenCells,
                0,
            );
            let born = owner.take_born();
            assert_eq!(born.len(), report.summon_proposals.len());
            for child in &born {
                assert_eq!(runtime.native_summon_role(child.child), Ok(Some(parent)));
            }
            owner.consume_report(
                &mut runtime,
                &mut table,
                native,
                parent,
                &report,
                &mut OpenCells,
                0,
            );
            assert!(owner.take_born().is_empty());
            return Ok(());
        }
        Err("the demon never summoned".into())
    })
}

/// No summons; a wall covers everybody who stands on row 100.
struct WallReader;
impl MonsterThinkReader for WallReader {
    async fn summon_facts(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ThinkOccurrence,
        _: Option<ExactActorRef>,
        _: Option<&[MovementLocalPosition]>,
    ) -> Option<super::super::profile_schedule::MonsterSummonFacts> {
        None
    }
    async fn clear_shot(
        &mut self,
        _: &ChannelRuntimeV1,
        _: MovementLocalPosition,
        to: MovementLocalPosition,
    ) -> Option<bool> {
        Some(to.y != 100)
    }
}

/// Crystal monster.cpp:796, 1249-1259: a ranged monster searches among the opponents within an
/// attack's range that it has a clear shot at; one without a target still takes who it sees.
#[test]
fn a_ranged_monster_prefers_an_opponent_it_can_shoot() -> Result<(), String> {
    use super::super::targeting::TargetCandidate;
    run(|native, mut runtime| {
        let key = "oteryn:creature.acolyte_of_darkness";
        let caster = actor(&mut runtime, key, at(100, 100))?;
        let profile = project_native(&runtime, native, &reference(native, key)?)
            .map_err(|error| format!("{error:?}"))?;
        assert!(profile.targeting().target_distance_tiles > 1);
        assert!(profile.targeting().change_target.is_some());
        let near = TargetCandidate {
            position: at(102, 100),
            ..adjacent_player(&mut runtime)?
        };
        let other = |runtime: &mut ChannelRuntimeV1, position| {
            Ok::<_, String>(TargetCandidate {
                actor: actor(runtime, "oteryn:creature.rat", position)?,
                position,
                ..near
            })
        };
        let open = other(&mut runtime, at(100, 104))?;
        let distant = other(&mut runtime, at(100, 110))?;
        let fresh = || CreatureAiState::new(caster, profile.clone(), at(100, 100));

        // A search passes over the nearer opponent behind the wall.
        let mut state = fresh();
        let report = catalog_think(&mut state, &runtime, &mut WallReader, &[near, open], 0)?;
        assert_eq!(report.target, Some(open.actor));

        // The timed change does not leave for him either.
        let mut changes = 0;
        for sequence in 1..200 {
            let report = catalog_think(
                &mut state,
                &runtime,
                &mut WallReader,
                &[near, open],
                sequence,
            )?;
            changes += u32::from(report.target_changed);
            assert_eq!(report.target, Some(open.actor));
        }
        assert!(changes > 0, "no timed change was drawn");

        // With nobody to shoot at, a creature without a target still takes the nearest,
        // and one with a target keeps it.
        let mut state = fresh();
        let report = catalog_think(&mut state, &runtime, &mut WallReader, &[distant], 0)?;
        assert_eq!(report.target, Some(distant.actor));
        for sequence in 1..200 {
            let report = catalog_think(
                &mut state,
                &runtime,
                &mut WallReader,
                &[near, distant],
                sequence,
            )?;
            assert_eq!(report.target, Some(distant.actor));
        }
        Ok(())
    })
}
