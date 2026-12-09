use super::super::fixture::{Harness, debug, id};
use super::super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::super::{Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{ExactActorRef, GameSessionId, MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::boss_encounter as wire;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn w01c_replacement_player_does_not_inherit_a_retained_monster_callback() -> TestResult {
    run_case(
        "w01c_replacement_player_does_not_inherit_a_retained_monster_callback",
        AttackInterruption::TargetReplaced,
    )
}

#[test]
fn w01c_despawned_monster_cannot_finish_its_telegraphed_attack() -> TestResult {
    run_case(
        "w01c_despawned_monster_cannot_finish_its_telegraphed_attack",
        AttackInterruption::SourceDespawned,
    )
}

#[test]
fn w01c_aborted_map_transaction_retries_the_same_callback_without_early_cues() -> TestResult {
    run_case(
        "w01c_aborted_map_transaction_retries_the_same_callback_without_early_cues",
        AttackInterruption::MapTransactionAborted,
    )
}

#[test]
fn w01c_purple_native_cadence_preserves_the_donor_attack_slots_and_delayed_heal() -> TestResult {
    run_case(
        "w01c_purple_native_cadence_preserves_the_donor_attack_slots_and_delayed_heal",
        AttackInterruption::DonorCadence,
    )
}

enum AttackInterruption {
    TargetReplaced,
    SourceDespawned,
    MapTransactionAborted,
    DonorCadence,
}

fn run_case(name: &'static str, interruption: AttackInterruption) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        reset();
        let source_room = PinnedActivitySourceRoom::GoshnarsMegalomania;
        let origin = MovementLocalPosition {
            x: 33676,
            y: 31634,
            floor: 14,
        };
        let entry_key = "oteryn:boss.goshnar_s_megalomania";
        let boss_key = "oteryn:creature.goshnar_s_megalomania_purple";
        let scene = SourceScene::new(source_room, origin)?;
        let deps: Dependencies = scene.dependencies()?;
        let h = Harness::create_with_admission_seed(admin, "w01c_retained_attack", false, false)
            .await?;
        // Imported prior quest access is a historical fixture fact, following
        // srx3_taints. New admission/callback writes keep all normal guards.
        let mut historical = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *historical)
            .await?;
        sqlx::query("INSERT INTO game_character_soul_war(character_id,teleport_access,defeated_bosses,first_taint_at,megalomania_completed,final_reward_claimed) VALUES(encode($1,'hex')::uuid,true,$2,CASE WHEN $2=0 THEN NULL ELSE floor(extract(epoch FROM clock_timestamp()))::bigint END,false,false)")
                .bind(id(41).as_slice()).bind(31_i16).execute(&mut *historical).await?;
        historical.commit().await?;
        let evidence = super::super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        // Historical carried units only; every tested use goes through the
        // actual fenced Item/Quest owner after fresh admission.
        super::super::item_look_fixtures::seed_main_backpack(
            &h,
            &[
                ("oteryn:item.tibia.i33891", 1),
                ("oteryn:item.tibia.i33891", 1),
            ],
        )
        .await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        install_scene(&mut owner, &scene, source_room)?;
        super::super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
        let mut admitted = deps.admitted;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                4,
                6,
                7,
                10,
                11,
                15,
                18,
                23,
                92,
                wire::CAPABILITY_BOSS_ENCOUNTER_V1,
            ],
        )
        .ok_or("actual native boss capabilities")?;
        prepare_player(&h, &owner, &mut admitted, 1999).await?;
        let instance =
            super::super::activity_runtime_fixtures::allocate_ready_instance(&h, 216).await?;

        let mut frames = Vec::new();
        let (_, reply, barrier) = super::super::boss_activity_fixtures::exchange_capture(
            &owner,
            &mut admitted,
            entry_key,
            true,
            &mut frames,
        )
        .await?;
        assert!(
            matches!(reply, wire::BossActivityReply::Accepted { .. }),
            "actual Megalomania source entry: {reply:?}"
        );
        assert!(barrier.is_some());
        let fence = admitted.item_fence.ok_or("actual Instance fence")?;
        assert_eq!(fence.runtime_scope, instance);
        assert!(matches!(instance, RuntimeScopeRefV1::Instance { .. }));
        let registered = owner
            .activity_runtimes
            .get(instance, fence.scope_ownership_generation.get())
            .ok_or("actual source owner")?;
        let view = owner.runtime_view(&registered);
        let boss = {
            let runtime = view.runtime.lock().await;
            runtime
                .visible_entities()
                .creatures
                .into_iter()
                .find(|c| runtime.matches_live_creature_identity(c.actor, boss_key.as_bytes()))
                .ok_or("actual source boss actor")?
                .actor
        };

        let player = admitted.runtime_actor.ok_or("admitted player")?;
        let session = admitted.game_session_id;
        let due = await_telegraph(&view, player, session, boss).await?;
        let result = match interruption {
            AttackInterruption::TargetReplaced => stale_target(&view, player, session, due).await,
            AttackInterruption::SourceDespawned => {
                despawned_source(&view, player, session, boss, due).await
            }
            AttackInterruption::MapTransactionAborted => {
                retry_after_sql_abort(&view, player, session, due).await
            }
            AttackInterruption::DonorCadence => donor_cadence(&view, player, session, due).await,
        };
        drop(view);
        drop(owner);
        drop(authority);
        drop(seal);
        let cleanup = h.cleanup().await;
        result?;
        cleanup?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn stale_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    due: u64,
) -> TestResult {
    let before = cues(owner)?;
    let replacement_session = GameSessionId::decode(&id(51)).map_err(debug)?;
    let replacement = {
        let mut runtime = owner.runtime.lock().await;
        let at = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        runtime
            .remove_terminal_session(session, player)
            .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(replacement_session)
            .map_err(debug)?;
        let replacement = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(replacement, at)
            .map_err(debug)?;
        assert_ne!(replacement, player);
        assert!(runtime.player_control_facts(player, session).is_err());
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                replacement,
                replacement_session,
                crate::gameplay_transport::actor_spell::tests::FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(due - 1),
            )
            .ok_or("replacement Player state")?;
        replacement
    };
    let expected = health(owner, replacement, replacement_session).await?;
    assert_eq!(
        drain_due(owner, due, MapTransaction::Available).await?,
        None
    );
    assert_eq!(
        cues(owner)?,
        before,
        "a callback with a stale target never starts its area"
    );
    assert_eq!(
        health(owner, replacement, replacement_session).await?,
        expected
    );
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .source_attack_schedule_for_test()
            .is_empty()
    );
    Ok(())
}

async fn despawned_source(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    boss: ExactActorRef,
    due: u64,
) -> TestResult {
    let cues_before = cues(owner)?;
    let health_before = health(owner, player, session).await?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime.remove_encounter_actor(boss).map_err(debug)?;
        assert!(
            !runtime
                .source_registered_creature_census()
                .map_err(debug)?
                .iter()
                .any(|(actor, _)| *actor == boss)
        );
    }
    assert_eq!(
        drain_due(owner, due, MapTransaction::Available).await?,
        None
    );
    assert_eq!(
        cues(owner)?,
        cues_before,
        "a despawned source never starts its area"
    );
    assert_eq!(health(owner, player, session).await?, health_before);
    assert!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .source_attack_schedule_for_test()
            .is_empty()
    );
    Ok(())
}

async fn retry_after_sql_abort(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    due: u64,
) -> TestResult {
    // The fixture wounds the player through the health owner to make the
    // delayed source's positive HP operation observable on retry.
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let wound = states
            .apply_creature_damage_native(
                &runtime,
                player,
                session,
                4_000,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(due - 1),
            )
            .ok_or("apply fixture wound")?;
        assert_eq!(wound.damage.applied, 4_000);
    }
    let before = health(owner, player, session).await?;
    let cues_before = cues(owner)?;
    let schedule = owner
        .states
        .spell_states
        .lock()
        .await
        .soul_war_callbacks
        .source_attack_schedule_for_test();
    assert_eq!(
        drain_due(owner, due, MapTransaction::Aborted).await?,
        Some(due)
    );
    assert_eq!(health(owner, player, session).await?, before);
    assert_eq!(
        cues(owner)?,
        cues_before,
        "failed preparation cannot emit any area cues"
    );
    assert_eq!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .source_attack_schedule_for_test(),
        schedule
    );

    assert_eq!(
        drain_due(owner, due, MapTransaction::Available).await?,
        None
    );
    let after = health(owner, player, session).await?;
    let healed = owner
        .states
        .spell_states
        .lock()
        .await
        .source_heal_receipt_for_test(player, session)
        .ok_or("retried source heal receipt")?;
    assert!(healed.0.starts_with(&format!("{}:tile:", schedule[0].1)));
    assert_eq!(healed.2.health_before, before.0);
    assert_eq!(healed.2.health_after, after.0);
    assert_eq!(healed.2.vitals_revision, after.1);
    // Crystal 201189f8, data-global/scripts/quests/soul_war/spell-fire_beam_megalomania.lua:21-29.
    assert!((2300..=3000).contains(&(after.0 - before.0)));
    let cues_after = cues(owner)?;
    let area_cues = &cues_after[cues_before.len()..];
    assert!(!area_cues.is_empty());
    // The rows of the Crystal donor mask are traversed in order.
    assert!(
        area_cues
            .windows(2)
            .all(|pair| { (pair[0].1.y, pair[0].1.x) < (pair[1].1.y, pair[1].1.x) }),
        "area cues retain their tile order and appear once per cell"
    );
    assert!(cues_after[cues_before.len()..].iter().all(|cue| cue.2 == 7));
    assert_eq!(
        drain_due(owner, due, MapTransaction::Available).await?,
        None
    );
    assert_eq!(health(owner, player, session).await?, after);
    assert_eq!(cues(owner)?, cues_after);
    Ok(())
}

async fn donor_cadence(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    due: u64,
) -> TestResult {
    use crate::content::{ProjectV2AbilityArea, ProjectV2AuthoringProfileData};

    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("active native attack content")?;
    let record = native
        .creature_profiles()
        .records
        .iter()
        .find(|record| record.profile.target.key == "oteryn:creature.goshnar_s_megalomania_purple")
        .ok_or("actual Purple creature definition")?;
    let ProjectV2AuthoringProfileData::Behavior(legacy) =
        &record.behavior.as_ref().ok_or("legacy attack list")?.data
    else {
        return Err("expected creature behavior".into());
    };
    let restored = native
        .soul_war_source_attacks(&record.profile.target)
        .ok_or("restored source attack")?;
    let attacks = &restored.behavior().attacks;
    let callback_key = "oteryn:ability.srx3.soul-war.goshnar_s_megalomania_purple";

    // Crystal 201189f8, data-global/monster/quests/soul_war/goshnar's_megalomania_purple.lua:63-73.
    let intervals: Vec<_> = attacks
        .iter()
        .map(|row| (row.interval_ms, row.chance_ppm))
        .collect();
    assert_eq!(
        intervals,
        [
            (2_000, 1_000_000),
            (2_000, 300_000),
            (2_000, 300_000),
            (2_000, 300_000),
            (2_000, 300_000),
            (2_000, 300_000),
            (35_000, 1_000_000),
            (7_000, 500_000),
            (30_000, 1_000_000),
        ]
    );
    assert_eq!(attacks[7].ability.key, callback_key);
    assert!(attacks[..7].iter().chain(&attacks[8..]).eq(&legacy.attacks));
    let schedule = owner
        .states
        .spell_states
        .lock()
        .await
        .soul_war_callbacks
        .source_attack_schedule_for_test();
    assert!(
        schedule[0].1.ends_with(":attack:7"),
        "runtime accepted the restored slot at its donor index"
    );

    let native_spells = record
        .attack_definitions
        .as_ref()
        .ok_or("native spell definitions")?;
    let melee = crate::creature_auto_attack::MeleeSource::from_native(
        &record.profile.target,
        0,
        &native_spells.records,
        &native_spells.profiles,
        native.source_digest(),
    )
    .map_err(debug)?;
    assert_eq!((melee.minimum, melee.maximum), (800, 2_500));
    for (index, minimum, maximum, area, targeted) in [
        (
            1,
            1550,
            2620,
            ProjectV2AbilityArea::Beam {
                length_tiles: 8,
                spread_tiles: 0,
            },
            false,
        ),
        (
            2,
            1550,
            2620,
            ProjectV2AbilityArea::Beam {
                length_tiles: 8,
                spread_tiles: 0,
            },
            false,
        ),
        (
            3,
            1050,
            2020,
            ProjectV2AbilityArea::Beam {
                length_tiles: 8,
                spread_tiles: 3,
            },
            false,
        ),
        (
            4,
            1050,
            2020,
            ProjectV2AbilityArea::Beam {
                length_tiles: 8,
                spread_tiles: 3,
            },
            false,
        ),
        (
            5,
            950,
            1400,
            ProjectV2AbilityArea::Circle { radius_tiles: 3 },
            true,
        ),
    ] {
        let spell = crate::creature_damage_spell::SpellSource::from_native(
            &record.profile.target,
            index,
            &native_spells.records,
            &native_spells.profiles,
            native.source_digest(),
        )
        .map_err(debug)?;
        assert_eq!(spell.ability, attacks[index].ability);
        assert_eq!((spell.minimum, spell.maximum), (minimum, maximum));
        assert_eq!(spell.element.as_deref(), Some("death"));
        assert_eq!(spell.area, Some(area));
        assert_eq!(spell.needs_target, targeted);
    }
    let before = health(owner, player, session).await?;
    let old_cues = cues(owner)?;
    let next = drain_due(owner, due - 1, MapTransaction::Available).await?;
    assert_eq!(next, Some(due));
    assert_eq!(health(owner, player, session).await?, before);
    assert_eq!(cues(owner)?, old_cues);
    retry_after_sql_abort(owner, player, session, due).await
}

async fn await_telegraph(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: GameSessionId,
    boss: ExactActorRef,
) -> TestResult<u64> {
    let start = owner.owner_now().get();
    for tick in 0..=350 {
        let now = start + tick * 1_000_000;
        owner.root.await_ready().await?;
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let max = states
                .get(&runtime, player, session)
                .ok_or("current Player")?
                .character_facts()
                .max_health;
            states
                .apply_health_gain(&runtime, player, session, u64::from(max))
                .ok_or("restore fixture Player health")?;
        }
        let previous = cues(owner)?.last().map_or(0, |cue| cue.0);
        owner
            .drain_monster_melee_at(SemanticTimeMicros::from_micros(now))
            .await;
        let schedule = owner
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .source_attack_schedule_for_test();
        if let [(issuer, _, observed_at, due)] = schedule.as_slice() {
            assert_eq!(*issuer, boss);
            // Crystal 201189f8, goshnar's_megalomania_purple.lua:71.
            assert_eq!((*observed_at, *due), (now, now + 7_000_000));
            assert_eq!(
                cues(owner)?
                    .iter()
                    .filter(|(sequence, _, effect)| *sequence > previous && *effect == 13)
                    .count(),
                1
            );
            return Ok(*due);
        }
        assert!(schedule.is_empty());
    }
    Err("native Purple attack failed to schedule a callback".into())
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(u32, u64)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let current = states
        .get(&runtime, actor, session)
        .ok_or("current Player vitals")?;
    Ok((current.vitals().health, current.revision()))
}

fn cues(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<Vec<(u64, crate::map::overlay::TilePos, u16)>> {
    let room = owner
        .effective_rooms()
        .gate_monster_ai()
        .ok_or("actual source room")?;
    let map = crate::gameplay_transport::soul_war_scene::source_map(room)
        .ok_or("actual source effect owner")?;
    Ok(map.facts.movement_effects_since(0))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MapTransaction {
    Available,
    Aborted,
}

async fn drain_due(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    now: u64,
    transaction: MapTransaction,
) -> TestResult<Option<u64>> {
    owner.root.await_ready().await?;
    use crate::durability::DurabilityError;
    use crate::durability::spell_item_transaction::{
        assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
    };
    use crate::movement::monster_map::CurrentMonsterMap;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("actual source timer lane")?;
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let room = owner
        .effective_rooms()
        .gate_monster_ai()
        .ok_or("actual source timer room")?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("actual source definitions")?;
    let pass = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let mut context = (owner, &mut *runtime, &mut *states, &permit, room, native);
    pass.run_with_context(&mut context, move |holder, deadline, context| {
        Box::pin(async move {
            let (owner, runtime, states, permit, room, native) = context;
            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
            let binding = runtime.binding();
            let authority = assert_spell_item_scope_in_transaction(
                &mut tx,
                permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(|_| DurabilityError::Unavailable)?;
            let objects = owner.door.lock().await;
            let next = {
                let mut map =
                    CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                if transaction == MapTransaction::Aborted {
                    let failure = sqlx::query("SELECT 1/0")
                        .execute(&mut **map.transaction_for_test()).await;
                    assert!(matches!(failure, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("22012")));
                }
                let result = crate::gameplay_transport::soul_war_callbacks::drive_attack_due_through(
                    runtime, states, room, native, &mut map, now, now,
                ).await;
                if transaction == MapTransaction::Aborted {
                    assert!(result.is_err(), "the actual due callback refuses an aborted PostgreSQL transaction");
                    states.soul_war_callbacks.next_attack_due()
                } else {
                    result.map_err(|_| DurabilityError::Unavailable)?
                }
            };
            tx.rollback().await?;
            Ok(next)
        })
    })
    .await
    .map_err(debug)
    .map_err(Into::into)
}
