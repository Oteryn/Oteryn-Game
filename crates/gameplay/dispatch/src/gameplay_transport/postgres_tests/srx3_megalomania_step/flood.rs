use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::srx3_native_source_cast_fixtures::{
    NativeOwnerClock, drain_ready_monster_melee_at, next_native_melee_deadline,
    settle_monster_melee_at_until,
};
use super::*;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::soul_war_scene::current_ground;
use oteryn_protocol_oteryn::boss_encounter as wire;

#[test]
fn srx3_megalomania_flood_remains_postgres() -> TestResult {
    flood_case(false)
}

#[test]
fn srx3_megalomania_flood_does_not_strand_victory_postgres() -> TestResult {
    flood_case(true)
}

fn flood_case(kill_during_ack: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    scenario_thread::run("srx3-megalomania-flood", move || {
        run(async |admin| {
            reset();
            let role = PinnedActivitySourceRoom::GoshnarsMegalomania;
            let scene = SourceScene::new(
                role,
                MovementLocalPosition {
                    x: 33676,
                    y: 31634,
                    floor: 14,
                },
            )?;
            let deps = scene.dependencies()?;
            let h =
                Harness::create_with_admission_seed(admin, "srx3_megalomania_flood", false, false)
                    .await?;
            // Import the same prerequisite progress as the existing native entry case.
            let mut historical = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *historical)
                .await?;
            sqlx::query("INSERT INTO game_character_soul_war(character_id,teleport_access,defeated_bosses,first_taint_at,megalomania_completed,final_reward_claimed) VALUES(encode($1,'hex')::uuid,true,31,extract(epoch from clock_timestamp())::bigint,false,false)")
                .bind(id(41).as_slice()).execute(&mut *historical).await?;
            historical.commit().await?;
            let evidence = super::super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, role)?;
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
            .ok_or("actual boss capabilities")?;
            prepare_player(&h, &owner, &mut admitted, 1999).await?;
            let instance =
                super::super::activity_runtime_fixtures::allocate_ready_instance(&h, 218).await?;
            let (_, reply, barrier) = super::super::boss_activity_fixtures::exchange_capture(
                &owner,
                &mut admitted,
                "oteryn:boss.goshnar_s_megalomania",
                true,
                &mut Vec::new(),
            )
            .await?;
            assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
            assert!(barrier.is_some());
            let fence = admitted.item_fence.ok_or("actual Instance fence")?;
            assert_eq!(fence.runtime_scope, instance);
            let registered = owner
                .activity_runtimes
                .get(instance, fence.scope_ownership_generation.get())
                .ok_or("actual Megalomania owner")?;
            let mut view = owner.runtime_view(&registered);
            let player = admitted.runtime_actor.ok_or("actual Player")?;
            let off_axis = MovementLocalPosition {
                x: 33706,
                y: 31640,
                floor: 14,
            };
            let route = {
                let runtime = view.runtime.lock().await;
                let start = runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position();
                let occupied = runtime
                    .visible_entities()
                    .creatures
                    .into_iter()
                    .map(|creature| {
                        runtime
                            .read_actor_position(creature.actor)
                            .map(|p| p.position())
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(debug)?;
                super::super::srx3_primal_terminal::source_route(
                    view.effective_movement_cells(),
                    start,
                    off_axis,
                    &occupied,
                    false,
                )?
            };
            assert!(!route.is_empty(), "the native entry lands on the beam axis");
            for direction in route {
                paced(&mut view, &admitted, direction).await?;
            }
            assert_eq!(
                view.runtime
                    .lock()
                    .await
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position(),
                off_axis
            );
            super::super::srx3_activity_source_fixture::drive_native_cycle(&view).await?;
            let target = {
                let runtime = view.runtime.lock().await;
                let player = admitted.runtime_actor.ok_or("actual Player")?;
                let at = runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position();
                [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .into_iter()
                    .find_map(|(dx, dy)| {
                        let cell = MovementLocalPosition {
                            x: at.x + dx,
                            y: at.y + dy,
                            ..at
                        };
                        (free_tile(&view, &runtime, cell)
                            && (33701..=33719).contains(&cell.x)
                            && (31626..=31642).contains(&cell.y))
                        .then_some(cell)
                    })
                    .ok_or("actual grounded arena tile beside the Player")?
            };
            let boss = if kill_during_ack {
                // These casts precede the remains casts on the same Player command stream.
                for ordinal in 66097..66101 {
                    actual_corpse(
                        &view,
                        &admitted,
                        target,
                        "oteryn:creature.aspect_of_power",
                        ordinal,
                    )
                    .await?;
                }
                let runtime = view.runtime.lock().await;
                Some(
                    runtime
                        .current_live_creature_census()
                        .map_err(debug)?
                        .into_iter()
                        .find(|actor| {
                            runtime.matches_live_creature_identity(
                                *actor,
                                b"oteryn:creature.goshnar_s_megalomania_green",
                            )
                        })
                        .ok_or("four native Aspect deaths must open Green")?,
                )
            } else {
                None
            };
            for ordinal in [66101, 66102] {
                actual_corpse(
                    &view,
                    &admitted,
                    target,
                    "oteryn:creature.necromantic_focus",
                    ordinal,
                )
                .await?;
            }
            actual_corpse(
                &view,
                &admitted,
                target,
                "oteryn:creature.weeping_soul",
                66103,
            )
            .await?;
            let initial = original_tile(&view, &admitted, target).await?;
            let mut remains = initial
                .items()
                .iter()
                .filter(|item| item.definition.production_key == "oteryn:item.tibia.i33984");
            let mut remains_by_ordinal = [
                remains.next().ok_or("first original remains")?,
                remains.next().ok_or("second original remains")?,
            ];
            assert!(remains.next().is_none());
            // Use the physical stack ordinal read from Ground custody, regardless
            // of how the Player tile view happens to order its display items.
            remains_by_ordinal.sort_by_key(|item| item.top_down_ordinal);
            let [lower, higher] = remains_by_ordinal;
            assert!(higher.top_down_ordinal > lower.top_down_ordinal);
            let removed = higher.item_instance_id;
            let other = lower.item_instance_id;
            let weeping = initial
                .items()
                .iter()
                .find(|item| item.definition.production_key == "oteryn:item.tibia.i33876")
                .ok_or("original unrelated corpse")?
                .item_instance_id;
            view.states
                .spell_states
                .lock()
                .await
                .soul_war_callbacks
                .interrupt_flood_ack = true;
            let clock = NativeOwnerClock::new(&view);
            let mut now = view.owner_now().get();
            clock.set(now);
            let end = now.checked_add(40_000_000).ok_or("first Flood window")?;
            let committed = loop {
                now = next_native_melee_deadline(&view).await?.max(now);
                if now > end {
                    break false;
                }
                clock.set(now);
                {
                    let runtime = view.runtime.lock().await;
                    let mut states = view.states.spell_states.lock().await;
                    let state = states
                        .get(&runtime, player, admitted.game_session_id)
                        .ok_or("current Flood fixture Player")?;
                    assert!(
                        state.vitals().health > 0,
                        "Player died before Flood at {now}"
                    );
                    let maximum = state.character_facts().max_health;
                    // Keep the participant alive through the real health owner, as in
                    // the Purple attack-cadence fixture. Each native hit still lands.
                    states
                        .apply_health_gain(
                            &runtime,
                            player,
                            admitted.game_session_id,
                            u64::from(maximum),
                        )
                        .ok_or("current Flood fixture health credit")?;
                }
                match settle_monster_melee_at_until(&view, now, async || {
                    !view
                        .states
                        .spell_states
                        .lock()
                        .await
                        .soul_war_callbacks
                        .interrupt_flood_ack
                })
                .await
                {
                    Ok(true) => break true,
                    Ok(false) => {}
                    Err(error) => {
                        return Err(format!(
                            "native Flood work at {now}: {error}; {}",
                            flood_diagnostics(&view, player, admitted.game_session_id).await
                        )
                        .into());
                    }
                }
            };
            assert!(
                committed,
                "actual native Think cadence committed the first Flood within its first window: {}",
                flood_diagnostics(&view, player, admitted.game_session_id).await
            );
            let occurrence = {
                let states = view.states.spell_states.lock().await;
                let progress = states
                    .soul_war_callbacks
                    .flood_progress_for_test()
                    .ok_or("actual Megalomania callback owner")?;
                assert_eq!(
                    progress.intervals, 39,
                    "the Flood interval waits for publication"
                );
                assert_eq!(progress.revert_ms, None);
                let last = progress.last.ok_or("last published native callback")?;
                let (occurrence, stage) = progress.pending.ok_or("retained Flood occurrence")?;
                assert_eq!(stage, "awaiting_commit");
                assert_eq!(occurrence.actor, last.actor);
                assert!(occurrence.sequence > last.sequence);
                let profile = states
                    .native_profile_pass
                    .snapshot_for_test()
                    .ok_or("original reserved native profile")?;
                assert_eq!(
                    profile.observed_at_us, now,
                    "Flood retained its original deadline"
                );
                occurrence
            };
            {
                let runtime = view.runtime.lock().await;
                let states = view.states.spell_states.lock().await;
                let player = states
                    .get(&runtime, player, admitted.game_session_id)
                    .ok_or("current Player at the committed Flood threshold")?;
                assert!(player.vitals().health > 0, "Player survived the 40th Think");
            }
            let has_white_floor =
                |view: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>| {
                    let rooms = view.effective_rooms();
                    rooms.gate_monster_ai().is_some_and(|room| {
                        (33701..=33719).any(|x| {
                            (31626..=31642).any(|y| {
                                current_ground(room, MovementLocalPosition { x, y, floor: 14 })
                                    .is_some_and(|ground| ground.appearance_id == 409)
                            })
                        })
                    })
                };
            assert!(
                !has_white_floor(&view),
                "white ground waits for the physical ACK"
            );
            if let Some(boss) = boss {
                let now = queue_actual_lethal(&view, &admitted, boss, 66114).await?;
                assert_eq!(
                    view.runtime
                        .lock()
                        .await
                        .next_source_creature_death()
                        .map_err(debug)?
                        .ok_or("lethal Green hit must queue its copied death")?
                        .actor(),
                    boss,
                );
                super::super::srx3_native_source_cast_fixtures::drain_source_death(
                    &view, boss, now,
                )
                .await?;
                assert_eq!(
                    view.drain_kill_rewards(admitted.game_session_id).await,
                    crate::gameplay_transport::kill_reward::DrainOutcome::Drained,
                );
                assert!(
                    !has_white_floor(&view),
                    "the dead boss cannot publish its retained Flood"
                );
                let settled = sqlx::query_as::<_, (bool, i64)>(
                    "SELECT megalomania_completed,
                        (SELECT count(*) FROM game_character_soul_war_reward_entitlements e
                         WHERE e.character_id=s.character_id)
                     FROM game_character_soul_war s WHERE s.character_id=encode($1,'hex')::uuid",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(settled, (true, 1));
                eprintln!("SRX3_MEGALOMANIA_FLOOD_VICTORY_POSTGRES_CASE_EXECUTED");
                return Ok(());
            }
            drain_ready_monster_melee_at(&view, now).await?;
            assert!(
                has_white_floor(&view),
                "the acknowledged occurrence must publish white ground in the same scheduler wake"
            );
            let progress = view
                .states
                .spell_states
                .lock()
                .await
                .soul_war_callbacks
                .flood_progress_for_test()
                .ok_or("published Flood")?;
            assert_eq!(progress.intervals, 40);
            assert_eq!(progress.last, Some(occurrence));
            assert!(progress.pending.is_none());
            assert_eq!(progress.revert_ms, Some(now / 1_000 + 8_000));
            let after = original_tile(&view, &admitted, target).await?;
            assert!(
                !after
                    .items()
                    .iter()
                    .any(|item| item.item_instance_id == removed)
            );
            assert!(
                after
                    .items()
                    .iter()
                    .any(|item| item.item_instance_id == other)
            );
            assert!(
                after
                    .items()
                    .iter()
                    .any(|item| item.item_instance_id == weeping)
            );
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_spell_item_receipts WHERE cause_kind=2 AND spell_production_key='oteryn:encounter.goshnars_megalomania' AND operation_count=1").fetch_one(&h.pool).await?, 1);
            eprintln!("SRX3_MEGALOMANIA_FLOOD_POSTGRES_CASE_EXECUTED");
            Ok(())
        })
    })
}

async fn flood_diagnostics(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> String {
    let runtime = view.runtime.lock().await;
    let states = view.states.spell_states.lock().await;
    let player = states
        .get(&runtime, player, session)
        .map(|state| state.vitals());
    let flood = states.soul_war_callbacks.flood_progress_for_test();
    let profile = states
        .native_profile_pass
        .snapshot_for_test()
        .map(|pending| {
            (
                pending.observed_at_us,
                pending.completed_physical,
                pending.proposals.len(),
            )
        });
    format!("boss Flood={flood:?}, retained profile={profile:?}, Player vitals={player:?}")
}
