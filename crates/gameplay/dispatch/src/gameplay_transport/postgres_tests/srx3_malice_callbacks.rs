//! Actual pinned Malice entry and native scheduler; no invented boss/catalogue.
use super::fixture::{Harness, debug, id, run};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{MovementLocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use oteryn_protocol_oteryn::boss_encounter as wire;

#[test]
fn srx3_malice_actual_source_entry_cage_and_retained_buff_postgres() -> TestResult {
    malice_swing(false)
}

#[test]
fn srx3_malice_swing_reports_both_recoil_elements_after_gift_of_life_postgres() -> TestResult {
    malice_swing(true)
}

fn malice_swing(gift: bool) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("srx3-malice-native", move || {
        run(async move |admin| {
            reset();
            // Crystal201189f lib/quests/soul_war.lua:332-354: literal first
            // waiting tile and its real source map; no seeded catalogue recipe.
            let scene = SourceScene::new(
                PinnedActivitySourceRoom::GoshnarsMalice,
                MovementLocalPosition {
                    x: 33679,
                    y: 31599,
                    floor: 14,
                },
            )?;
            let deps: Dependencies = scene.dependencies()?;
            let h = Harness::create_with_admission_seed(admin, "srx3_malice_native", false, false)
                .await?;
            // Imported prior quest access is a historical fixture fact, following
            // srx3_taints. New admission/callback writes keep all normal guards.
            let mut historical = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *historical)
                .await?;
            sqlx::query("INSERT INTO game_character_soul_war(character_id,teleport_access,defeated_bosses,first_taint_at,megalomania_completed,final_reward_claimed) VALUES(encode($1,'hex')::uuid,true,0,NULL,false,false)")
                .bind(id(41).as_slice()).execute(&mut *historical).await?;
            historical.commit().await?;
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, PinnedActivitySourceRoom::GoshnarsMalice)?;
            super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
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
            let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 214).await?;
            let mut frames = Vec::new();
            let (_, reply, barrier) = super::boss_activity_fixtures::exchange_capture(
                &owner,
                &mut admitted,
                "oteryn:creature.goshnar_s_malice",
                true,
                &mut frames,
            )
            .await?;
            assert!(
                matches!(reply, wire::BossActivityReply::Accepted { .. }),
                "actual Malice source entry: {reply:?}"
            );
            assert!(barrier.is_some());
            let fence = admitted.item_fence.ok_or("actual Instance fence")?;
            assert_eq!(fence.runtime_scope, instance);
            assert!(matches!(instance, RuntimeScopeRefV1::Instance { .. }));
            let registered = owner
                .activity_runtimes
                .get(instance, fence.scope_ownership_generation.get())
                .ok_or("actual source owner")?;
            owner.runtime_view(&registered).drain_monster_melee().await;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(23))
                .ok_or("owner clock")?;
            let view = owner.runtime_view(&registered);
            view.drain_monster_melee().await;
            let runtime = view.runtime.lock().await;
            let creatures = runtime.visible_entities().creatures;
            let count = |key: &[u8]| {
                creatures
                    .iter()
                    .filter(|c| runtime.matches_live_creature_identity(c.actor, key))
                    .count()
            };
            assert_eq!(count(b"oteryn:creature.goshnar_s_malice"), 1);
            assert_eq!(
                count(b"oteryn:creature.soul_cage"),
                1,
                "source onUseExtra installs the real 23-second Cage timer"
            );
            let boss = creatures
                .iter()
                .find(|c| {
                    runtime.matches_live_creature_identity(
                        c.actor,
                        b"oteryn:creature.goshnar_s_malice",
                    )
                })
                .ok_or("source Malice")?
                .actor;
            assert_eq!(
                runtime.soul_war_reflection(boss, "death").map_err(debug)?,
                0
            );
            assert!(
                creatures
                    .iter()
                    .all(|c| c.actor.runtime_scope() == instance)
            );
            drop(runtime);
            drop(view);
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(40))
                .ok_or("owner clock")?;
            let view = owner.runtime_view(&registered);
            view.drain_monster_melee().await;
            let runtime = view.runtime.lock().await;
            assert!(
                !runtime.visible_entities().creatures.iter().any(|c| runtime
                    .matches_live_creature_identity(c.actor, b"oteryn:creature.soul_cage")),
                "source 40-second removal consumes the surviving Cage"
            );
            assert_eq!(
                runtime.soul_war_reflection(boss, "death").map_err(debug)?,
                10,
                "surviving Cage buffs the actual current Malice exactly once"
            );
            let maximum = runtime
                .companion_snapshot(boss)
                .map_err(debug)?
                .maximum_health;
            drop(runtime);
            view.drain_monster_melee().await;
            let runtime = view.runtime.lock().await;
            assert_eq!(
                runtime.soul_war_reflection(boss, "death").map_err(debug)?,
                10
            );
            assert_eq!(
                runtime
                    .companion_snapshot(boss)
                    .map_err(debug)?
                    .maximum_health,
                maximum
            );
            drop(runtime);

            let (actor, target) = {
                let mut runtime = view.runtime.lock().await;
                let actor = admitted.runtime_actor.ok_or("Instance player")?;
                let origin = runtime.read_actor_position(actor).map_err(debug)?.position();
                let adjacent = [(1, 0), (0, 1), (-1, 0), (0, -1)]
                    .into_iter()
                    .map(|(dx, dy)| MovementLocalPosition {
                        x: origin.x + dx,
                        y: origin.y + dy,
                        floor: origin.floor,
                    })
                    .find(|at| {
                        let cells = view.effective_movement_cells();
                        cells.index().lookup(cells.scope(), crate::content::LogicalCell {
                            x: at.x, y: at.y, z: i32::from(at.floor),
                        }) == Ok(crate::content::CollisionClass::Walkable)
                            && runtime.native_summon_cell_free(*at)
                    })
                    .ok_or("walkable cell adjacent to the player")?;
                let before = runtime.read_actor_position(boss).map_err(debug)?;
                runtime.borrow_movement_position().commit_creature_relocation(boss, before, adjacent)
                    .map_err(debug)?;
                (actor, oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                    identity: boss.placement_identity(),
                    generation: boss.actor_local_generation(),
                })
            };
            let session = admitted.game_session_id;
            assert_eq!(
                view.select_attack_target(actor, session, 947, Some(target)).await,
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
            view.refresh_attack_weapon(actor, session).await;
            let (health_before, boss_before) = {
                let runtime = view.runtime.lock().await;
                let boss_before = runtime.companion_snapshot(boss).map_err(debug)?.health;
                let mut states = view.states.spell_states.lock().await;
                states.open_analyser_for_test(actor, session);
                let state = states.get_mut(&runtime, actor, session).ok_or("Instance player vitals")?;
                state.install_equipped_offence(
                    oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                        elemental_conversion: Some((crate::content::ProjectV2RangedElement::Fire, 50)),
                        ..Default::default()
                    },
                );
                // At level 2,000 Malice's buffed defense and armor can leave less than
                // 100 post-block damage. Drive the recoil cap deterministically.
                state.facts.level = 8_000;
                state.facts.max_health = 1_000;
                if gift {
                    state.apply_owner_promotion_transition(true, true, Some(u64::MAX))
                        .map_err(debug)?;
                    let mut effects = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
                    effects.revelation_stages.insert("gift_of_life".into(), 1);
                    state.install_wheel_effects(effects);
                    state.restore_wheel_gift(0, 0);
                }
                state.restore_saved_vitals(if gift { 10 } else { 1_000 }, state.facts.max_mana);
                (state.vitals().health, boss_before)
            };
            view.drain_auto_attacks().await;
            let runtime = view.runtime.lock().await;
            let post_block = boss_before - runtime.companion_snapshot(boss).map_err(debug)?.health;
            assert!(post_block >= 200, "Malice swing must reach both recoil caps, landed {post_block}");
            let states = view.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("Instance player vitals")?;
            assert_eq!(state.wheel_gift_activation().is_some(), gift);
            let healed = if gift { 200 } else { 0 };
            assert_eq!(
                state.vitals().health,
                health_before + healed - 20, "buffed Malice reflects both components of the committed swing"
            );
            use oteryn_protocol_oteryn::analyser::{AnalyserFact, decode_analyser_facts};
            use oteryn_protocol_oteryn::damage_element::DamageElement;
            let update = states.analyser_update_for_test(actor, session).ok_or("swing analyser update")?;
            let recoil: Vec<_> = decode_analyser_facts(&update)
                .map_err(debug)?
                .into_iter()
                .filter_map(|fact| match fact {
                    AnalyserFact::DamageInput { value, element, .. } => Some((element, value.get())),
                    _ => None,
                })
                .collect();
            assert_eq!(
                recoil,
                [(DamageElement::Physical, 10), (DamageElement::Fire, 10)]
            );
            drop(states);
            drop(runtime);
            drop(view);
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })?;
    eprintln!(
        "SRX3_MALICE_NATIVE_POSTGRES_CASE_EXECUTED duration={:?}",
        started.elapsed()
    );
    Ok(())
}

#[path = "srx3_malice_callbacks/heal.rs"]
mod heal;
