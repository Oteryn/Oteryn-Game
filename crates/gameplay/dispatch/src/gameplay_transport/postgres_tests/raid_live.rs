//! Real durable raid claim -> current Bundle/Item read -> live native actors.
//! Most scenarios use an open terrain fixture; the Hare uses pinned Kazordoon tiles.
//! Catalogue coordinates, counts,
//! delays, creatures and end policy are the unmodified source selection.
#[path = "raid_live/cake.rs"]
mod cake;
#[path = "raid_live/defence.rs"]
mod defence;
#[path = "raid_live/operator_trigger.rs"]
mod operator_trigger;
#[path = "raid_live/salgadora.rs"]
mod salgadora;

use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::raid_runner::{CommittedRaidAction, RaidCreatureIdentity};
use crate::durability::raid_schedule::RaidWrite;
use crate::foundation::{ChannelRuntimeV1, NodeId, ScopeOwnershipGeneration};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_content::content::ProductionKey;
use oteryn_gameplay_encounter_rules::raid::{
    CHECK_INTERVAL_MS, RaidCatalogue, RaidPosition, SelectedRaid,
};
use oteryn_gameplay_entities::carrier::RaidSpawnOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

const HALLOWEEN_HARE: &str = "oteryn:raid.kazordoon_raids.the_halloween_hare";

#[test]
fn w05d_hare_spawns_once_when_the_kazordoon_landmark_is_occupied() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_case_with_admin(admin, "w05d_hare_dispatch", HALLOWEEN_HARE, 1, false)
}

#[test]
fn q115_gaz_haragoth_raid_boss_death_records_world_epoch() -> TestResult {
    run_case(
        "q115_gaz_haragoth_opening",
        "raid:roshamuul.gaz_haragoth_opening",
        1,
        true,
    )
}

#[test]
fn world_src_postgres_flower_month_places_canonical_dryads_and_replays_once() -> TestResult {
    run_case(
        "world_src_flower_physical",
        "oteryn:raid.raid.dryad_invasion",
        25,
        false,
    )
}

#[test]
fn raids_global_postgres_badger_map_runtime_e2e() -> TestResult {
    run_case("raids_global_badger_e2e", "raid:badger", 100, false)
}

#[test]
fn salgadora_spawns_a_juggernaut_during_the_second_native_defence_wave() -> TestResult {
    run_case("salgadora_scheduled_defence", salgadora::KEY, 5, false)
}

#[test]
fn pocaro_accepts_a_nonlethal_hit_only_against_the_scheduled_juggernaut() -> TestResult {
    run_case("salgadora_native_hit", salgadora::KEY, 5, false)
}

#[test]
fn raid_query_observes_running_wave_before_same_instant_completion() -> TestResult {
    run_case("raid_running_projection", "raid:badger", 100, false)
}

#[test]
fn worldchg_postgres_stampede_map_runtime_e2e() -> TestResult {
    run_case("worldchg_stampede_map", "raid:porthope.stampede", 16, false)
}

#[test]
fn raids_global_postgres_sugar_mommy_map_runtime_boss_death_e2e() -> TestResult {
    run_case("raids_global_boss_e2e", "raid:candia.sugarmommy", 1, true)
}

#[test]
fn raids_global_postgres_dracola_death_before_later_wave_e2e() -> TestResult {
    run_case(
        "raids_global_dracola_before_wave_e2e",
        "raid:venore.dracola",
        1,
        true,
    )
}

#[test]
fn questpc7_hunting_for_tokens_exchanges_native_raid_loot() -> TestResult {
    run_case("questpc7_earned_token", "raid:svargrond.zushuka", 1, true)
}

#[test]
fn nbhold_raid_discovery_and_execution_survive_changing_publication_postgres() -> TestResult {
    run_case("nbhold_raid_publication", "raid:badger", 100, false)
}

fn run_case(name: &'static str, key: &'static str, expected: usize, boss: bool) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        eprintln!("RAIDS_GLOBAL POSTGRES_CASE_COMPLETED {name} route_less=true");
        return Ok(());
    };
    run_case_with_admin(admin, name, key, expected, boss)
}

fn run_case_with_admin(
    admin: String,
    name: &'static str,
    key: &'static str,
    expected: usize,
    boss: bool,
) -> TestResult {
    let stack = if key == salgadora::KEY { 256 } else { 64 } << 20;
    let result = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || {
            let run = || -> TestResult {
                crate::bestiary_postgres_harness::runtime()?.block_on(async {
                    let harness = if name == "questpc7_earned_token" {
                        Harness::create_quest_reward(admin, name, true).await?
                    } else {
                        Harness::create_with_admission_seed(admin, name, false, false).await?
                    };
                    let result = scenario(
                        &harness,
                        key,
                        expected,
                        boss,
                        name == "nbhold_raid_publication",
                        name == operator_trigger::CASE,
                        name == "salgadora_native_hit",
                        name == "raid_running_projection",
                    )
                    .await;
                    harness.root.close_test_pools().await;
                    let cleanup = harness.cleanup().await;
                    result?;
                    cleanup
                })
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "raid live case thread failed")?;
    result.map_err(Box::<dyn std::error::Error>::from)?;
    eprintln!("RAIDS_GLOBAL POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn seed(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    key: &ProductionKey,
    selected: &SelectedRaid,
    firing: [u8; 16],
    digest: [u8; 32],
    contention: bool,
) -> TestResult<i64> {
    seed_reset(harness, owner, digest).await?;
    if key.as_str() == "raid:roshamuul.gaz_haragoth_opening" {
        use crate::durability::raid_schedule::{RaidScheduleCandidate, RaidSchedulerCheck};
        let catalogue = RaidCatalogue::embedded().map_err(debug)?;
        let opening = catalogue.get(key).ok_or("Dreamcatcher Hill raid")?;
        let prison_key = ProductionKey::new("raid:roshamuul.gaz_haragoth").map_err(debug)?;
        let prison = catalogue.get(&prison_key).ok_or("prison raid")?;
        let mut request = RaidSchedulerCheck {
            world: owner.world_id,
            channel: owner.channel_id,
            generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
            reset_epoch: 1,
            now_ms: 0,
            bundle_digest: digest,
            candidates: vec![
                RaidScheduleCandidate {
                    key: key.clone(),
                    definition: selected.definition.clone(),
                    eligible: true,
                    calendar: None,
                    firing_id: firing,
                    global_margin_ms: 43_200_000,
                    lua: None,
                    calendar_window: None,
                    defeat_gate: opening.defeat_gate.clone(),
                },
                RaidScheduleCandidate {
                    key: prison_key,
                    definition: prison.select(digest, id(92)).map_err(debug)?.definition,
                    eligible: true,
                    calendar: None,
                    firing_id: id(92),
                    global_margin_ms: 43_200_000,
                    lua: None,
                    calendar_window: None,
                    defeat_gate: prison.defeat_gate.clone(),
                },
            ],
        };
        let check = |request| {
            harness.root.check_raid_schedules(owner.character, &harness.node, request)
        };
        assert!(check(request.clone()).await?.firings.is_empty());
        request.now_ms = oteryn_gameplay_encounter_rules::raid::CHECK_INTERVAL_MS;
        assert_eq!(check(request.clone()).await?.firings, [(firing, key.clone())]);
        assert!(check(request.clone()).await?.firings.is_empty());
        let prison_schedules: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_world_raid_schedules WHERE raid_key=$1",
        )
        .bind(request.candidates[1].key.as_str())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(prison_schedules, 0, "prison raid remains locked");
        return Ok(request.now_ms);
    }
    sqlx::query("INSERT INTO game_world_raid_schedules VALUES(encode($1,'hex')::uuid,$2,2,1,1,2,60000,0,NULL,false)")
        .bind(owner.world_id.as_bytes().as_slice()).bind(key.as_str()).execute(&harness.pool).await?;
    let raid_duration_ms = i64::from(
        selected
            .definition
            .waves
            .iter()
            .map(|wave| wave.delay_ms)
            .max()
            .ok_or("wave")?,
    ) + i64::from(selected.definition.despawn_after_ms.unwrap_or(0));
    let (fired_at_ms, claim_window_ms) = if contention {
        // The worker reads this clock. Give its holder retries time to claim
        // without changing the native wave delay or the probe deadline.
        let now = crate::world_clock::now_utc_ms().ok_or("raid worker clock")?;
        (i64::try_from(now)?, raid_duration_ms.max(CHECK_INTERVAL_MS))
    } else {
        (0, raid_duration_ms)
    };
    sqlx::query("INSERT INTO game_world_raid_firings VALUES(encode($1,'hex')::uuid,$2,1,encode($3,'hex')::uuid,1,$4,$5,$6,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(key.as_str())
        .bind(firing.as_slice())
        .bind(fired_at_ms)
        .bind(fired_at_ms + claim_window_ms)
        .bind(digest.as_slice())
        .execute(&harness.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_raid_targets VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1)")
        .bind(firing.as_slice()).bind(owner.channel_id.as_bytes().as_slice()).execute(&harness.pool).await?;
    Ok(0)
}

async fn seed_reset(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    digest: [u8; 32],
) -> TestResult {
    let content = owner.runtime.lock().await.content_pin().clone();
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,'raid-test-map',$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(digest.as_slice())
        .bind(content.server_artifact_digest().as_slice())
        .bind(content.client_artifact_digest().as_slice())
        .bind(content.frame_binding_digest().as_slice())
        .execute(&harness.pool)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(owner.world_id.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
    Ok(())
}

// One scenario driver; each flag selects one raid path the cases below prove.
#[allow(clippy::too_many_arguments)]
async fn scenario(
    harness: &Harness,
    key: &str,
    expected: usize,
    boss: bool,
    contention: bool,
    operator_trigger: bool,
    defence: bool,
    running_projection: bool,
) -> TestResult {
    let fresh = prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let digest = active.identity().server_artifact_digest();
    let firing = id(91);
    let key = ProductionKey::new(key).map_err(debug)?;
    let salgadora = key.as_str() == salgadora::KEY;
    let phased_boss = key.as_str() == "raid:venore.dracola";
    let gaz_opening = key.as_str() == "raid:roshamuul.gaz_haragoth_opening";
    let token_raid = key.as_str() == "raid:svargrond.zushuka";
    let hare = key.as_str() == HALLOWEEN_HARE;
    let flower = key.as_str() == "oteryn:raid.raid.dryad_invasion";
    let catalogue = RaidCatalogue::embedded().map_err(debug)?;
    let selected = catalogue
        .get(&key)
        .ok_or("catalogue raid")?
        .select(digest, firing)
        .map_err(debug)?;
    let mut area = if flower {
        *selected
            .areas
            .get(&selected.definition.waves[0].entries[0].area_anchor)
            .ok_or("Flower first source area")?
    } else {
        *selected.areas.values().next().ok_or("source area")?
    };
    assert_eq!(
        selected.areas.len(),
        if flower {
            4
        } else if salgadora {
            3
        } else if phased_boss {
            2
        } else {
            1
        }
    );
    for source_area in selected.areas.values().filter(|_| !flower) {
        assert_eq!(source_area.from.floor, area.from.floor);
        assert_eq!(source_area.to.floor, area.to.floor);
        area.from.x = area.from.x.min(source_area.from.x);
        area.from.y = area.from.y.min(source_area.from.y);
        area.to.x = area.to.x.max(source_area.to.x);
        area.to.y = area.to.y.max(source_area.to.y);
    }
    assert_eq!(area.from.floor, area.to.floor);
    if flower { assert_eq!(selected.definition.announcements.len(), 4); }
    else if salgadora {
        assert_eq!(selected.definition.announcements.len(), 1);
    }
    else if key.as_str() == "raid:porthope.stampede" {
        assert_eq!(selected.definition.announcements.len(), 1);
        assert_eq!(selected.definition.announcements[0].delay_ms, 1_000);
        assert_eq!(selected.definition.announcements[0].text,
            "Stampede! The Ape God has stirred up Tiquanda's elephants again!");
    } else if !hare {
        assert!(selected.definition.announcements.is_empty());
    }
    let margin = i32::from(token_raid || gaz_opening);
    let from = if salgadora {
        (34094, 32521)
    } else {
        (u16::try_from(area.from.x - margin)?, u16::try_from(area.from.y - margin)?)
    };
    let to = (u16::try_from(area.to.x + margin)?, u16::try_from(area.to.y + margin)?);
    let native_floor = i8::try_from(area.from.floor.checked_neg().ok_or("native floor")?)?;
    // The archived Kazordoon mapper coordinate is the centre of the authored
    // area and the exact tile the player occupies in this regression.
    let hare_landmark = (32624, 32018);
    let (world, entry) = if hare {
        let at = oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: hare_landmark.0,
            y: hare_landmark.1,
            floor: native_floor,
        };
        (super::qc_pinned_world::crop(native, at, &[at])?, hare_landmark)
    } else if salgadora {
        use oteryn_gameplay_quests::quest::world_callbacks::Position;
        let mut sites = vec![Position { x: to.0, y: to.1, floor: native_floor }];
        if defence {
            let crate::map::overlay::TilePos { x, y, floor } = defence::MAYOR_APPROACH;
            sites.push(Position { x, y, floor });
        }
        (super::qc_pinned_world::crop(
            native,
            Position { x: from.0, y: from.1, floor: native_floor },
            &sites,
        )?, from)
    } else {
        (crate::map::spell_tiles::tests::movement_arena::rectangle(from, to, native_floor), from)
    };
    deps.room = activated.qualified_room().clone();
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        cells.index()
    else {
        return Err("bundle collision index".into());
    };
    let bundle_digest = index.map().overlay.base().digest();
    let selected = catalogue
        .get(&key)
        .ok_or("catalogue raid")?
        .select(bundle_digest, firing)
        .map_err(debug)?;
    let first_area = selected
        .areas
        .get(&selected.definition.waves[0].entries[0].area_anchor)
        .ok_or("first source spawn area")?;
    let room = deps
        .room
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(deps.admitted.world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(entry.0),
                y: i32::from(entry.1),
                floor: area.from.floor,
            },
        )
        .ok_or("bundle combat view")?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        digest,
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (i32::from(entry.0), i32::from(entry.1), area.from.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        expected + 1 + usize::from(token_raid) + 2 * usize::from(defence),
        pin,
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let premium = defence.then(|| {
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        )
    });
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    if token_raid {
        super::questpc7_tokens_fixtures::prepare_earned_journey(&owner, harness).await?;
    }
    owner.reset_epoch = 1;
    if operator_trigger {
        return operator_trigger::commit_and_observe(
            harness, &owner, &key, &catalogue, &selected, firing, bundle_digest,
        ).await;
    }
    if salgadora {
        let mut admitted = deps.admitted;
        let mayor = if defence {
            owner.premium_coordinator = premium.as_ref();
            owner.admit_premium(id(40), admitted.game_session_id);
            assert!(owner.session_premium_gate(admitted.game_session_id).await.premium_current());
            let quests =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            // The defence ends with the live Quest Log, which has no source without its content.
            owner.quest_log_content = Some(
                crate::gameplay_transport::quest_log::QuestLogLines::new(
                    oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&quests)?
                        .content,
                )
                .ok_or("quest log content")?,
            );
            owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = super::FirstEntryOutcome::Positioned;
            defence::initialize_combat(&mut owner, &mut admitted, harness, &deps, fresh.operation())
                .await?;
            Some(defence::enlist(&mut owner, &admitted, harness).await?)
        } else {
            None
        };
        return salgadora::exercise(
            harness, &mut owner, &catalogue, bundle_digest, mayor.map(|mayor| (&mut admitted, mayor)),
        ).await;
    }
    let fired_at = seed(
        harness, &owner, &key, &selected, firing, bundle_digest, contention,
    )
    .await?;
    if hare {
        let occupied = crate::foundation::MovementLocalPosition {
            x: i32::from(hare_landmark.0),
            y: i32::from(hare_landmark.1),
            floor: area.from.floor,
        };
        {
            let runtime = deps.runtime.lock().await;
            assert_eq!(runtime.read_actor_position(deps.actor).map_err(debug)?.position(), occupied);
            assert!(!runtime.native_summon_cell_free(occupied));
        }
        let session = deps.admitted.game_session_id;
        let messages = &owner.states.server_messages;
        assert!(messages.join(session, 1));
        let mut progress = crate::gameplay_transport::raid_live::RaidEffectProgress::default();
        owner
            .drive_raid_firing(firing, &key, &catalogue, bundle_digest, 0, &mut progress)
            .await
            .map_err(|_| "Hare effects at the save tick")?;
        assert_eq!(
            messages.take(session, 1),
            Some(oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                "Beware, beware the halloween hare.".into(),
            )),
        );
        let mut retry = crate::gameplay_transport::raid_live::RaidEffectProgress::default();
        owner
            .drive_raid_firing(firing, &key, &catalogue, bundle_digest, 60_000, &mut retry)
            .await
            .map_err(|_| "Hare effects on replay")?;
        assert_eq!(messages.take(session, 1), None);
        let runtime = deps.runtime.lock().await;
        let actors = runtime.raid_creatures(firing).map_err(debug)?;
        let [status] = actors.as_slice() else {
            return Err("expected exactly one Hare spawn".into());
        };
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            return Err("Hare placement refused".into());
        };
        assert!(status.alive);
        let at = runtime.read_actor_position(actor).map_err(debug)?.position();
        assert_ne!(at, occupied);
        assert!(first_area.contains(RaidPosition { x: at.x, y: at.y, floor: at.floor }));
        assert_eq!(
            runtime.companion_snapshot(actor).map_err(debug)?.state.policy.definition_key,
            selected.definition.waves[0].entries[0].creature.as_str(),
        );
        drop(runtime);
        let placed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_world_raid_creature_placements WHERE placed",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(placed, 1);
        return Ok(());
    }
    if running_projection {
        use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
        use oteryn_protocol_oteryn::raid_schedule::decode_raid_schedule_state;
        use std::time::Duration;

        assert!(selected.definition.despawn_after_ms.is_none());
        assert_eq!(selected.definition.waves.len(), 1);
        let wave = &selected.definition.waves[0];
        let creature_count: u32 = wave
            .entries
            .iter()
            .map(|entry| u32::from(entry.count))
            .sum();
        // Both actions are due at the single wave's deadline. Capture the two
        // input times while paused and resume before issuing any SQL passes.
        tokio::time::pause();
        let clock = tokio::time::Instant::now();
        tokio::time::advance(Duration::from_millis(u64::from(wave.delay_ms))).await;
        let due = i64::try_from(clock.elapsed().as_millis()).map(|due| fired_at + due);
        tokio::time::advance(Duration::from_millis(100)).await;
        let next = i64::try_from(clock.elapsed().as_millis()).map(|next| fired_at + next);
        tokio::time::resume();
        let fence = super::fixture::fence(1)?.item_fence();
        let query = async |command_id| -> TestResult<_> {
            let bytes = owner
                .raid_schedule(UseCommand {
                    game_session_id: deps.admitted.game_session_id,
                    command_id,
                    item_fence: Some(fence),
                })
                .await
                .ok_or("raid query unavailable")?
                .map_err(|_| "raid query refused")?;
            decode_raid_schedule_state(&bytes).map_err(|error| format!("{error:?}").into())
        };

        let mut progress = crate::gameplay_transport::raid_live::RaidEffectProgress::default();
        // The first poll claims the run. The claim window closes at the wave's own deadline.
        owner
            .drive_raid_firing(firing, &key, &catalogue, bundle_digest, fired_at, &mut progress)
            .await
            .map_err(|_| "claim the Badger raid")?;
        owner
            .drive_raid_firing(firing, &key, &catalogue, bundle_digest, due?, &mut progress)
            .await
            .map_err(|_| "drive the due Badger wave")?;
        let running = query(1).await?;
        assert!(
            running.running,
            "the first pass must publish the running wave"
        );
        assert_eq!(running.raid_key, key.as_str());
        assert_eq!(running.committed_steps, 1);
        assert_eq!(running.active_creatures, creature_count);

        owner
            .drive_raid_firing(firing, &key, &catalogue, bundle_digest, next?, &mut progress)
            .await
            .map_err(|_| "drive the due Badger completion")?;
        let completed = query(2).await?;
        assert!(!completed.running);
        assert_eq!(completed.raid_key, running.raid_key);
        assert_eq!(completed.committed_steps, running.committed_steps + 1);
        assert_eq!(completed.active_creatures, running.active_creatures);
        return Ok(());
    }
    if contention {
        use crate::durability::{DB_PASS_DEADLINE, DurabilityRoot, ROOT_RECOVERY_WINDOW};
        use std::time::Duration;
        use tokio::time::{Instant, sleep_until, timeout_at};

        harness.root.await_ready().await?;
        let foreground = harness.root.foreground_demand()?;
        let shutdown = oteryn_foundation::CancellationToken::new();
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        let probe = async {
            // Publication, wave commit, and placement acknowledgement can take
            // separate fairness turns. Only durable progress renews the deadline.
            let progress_budget = ROOT_RECOVERY_WINDOW * 2 + DB_PASS_DEADLINE;
            let mut deadline = Instant::now() + progress_budget;
            let mut present = false;
            let mut observed = None;
            let mut publication_changed = false;
            let mut progress = (false, false, false);
            loop {
                let (publication, wave_state): (Option<i64>, Option<i16>) = timeout_at(
                    deadline,
                    sqlx::query_as(
                        "SELECT (SELECT max(observed_at_ms) FROM game_world_raid_activity),
                                (SELECT state FROM game_world_raid_effects
                                 WHERE firing_id=encode($1,'hex')::uuid
                                   AND channel_id=encode($2,'hex')::uuid AND wave=0
                                 ORDER BY step_ordinal LIMIT 1)",
                    )
                    .bind(firing.as_slice())
                    .bind(owner.channel_id.as_bytes().as_slice())
                    .fetch_one(&harness.pool),
                )
                .await
                .map_err(|_| {
                    let (published, changed, wave_committed) = progress;
                    format!(
                        "raid stalled under foreground demand (published={published}, publication changed={changed}, wave committed={wave_committed})"
                    )
                })??;
                if let Some(publication) = publication
                    && observed != Some(publication)
                {
                    // Change the source after each successful publication.
                    publication_changed = observed.replace(publication).is_some();
                    if present {
                        owner
                            .states
                            .gameplay_idle_presence
                            .forget(admitted.game_session_id);
                    } else {
                        owner.states.gameplay_idle_presence.observe(admitted);
                    }
                    present = !present;
                }
                if wave_state == Some(3) {
                    return Err("raid wave was discarded under foreground demand".into());
                }
                if publication_changed && wave_state == Some(2) {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                let next_progress = (
                    observed.is_some(),
                    publication_changed,
                    progress.2 || wave_state.is_some(),
                );
                if next_progress != progress {
                    progress = next_progress;
                    deadline = Instant::now() + progress_budget;
                }
                sleep_until((Instant::now() + Duration::from_millis(50)).min(deadline)).await;
            }
        };
        let result = crate::gameplay_transport::first(probe, async {
            DurabilityRoot::with_background_holder(owner.run_raid_effects(&shutdown)).await;
        })
        .await;
        result.ok_or("raid owner stopped before execution")??;
        assert!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_world_raid_creature_placements
                 WHERE firing_id=encode($1,'hex')::uuid
                   AND channel_id=encode($2,'hex')::uuid AND placed",
            )
            .bind(firing.as_slice())
            .bind(owner.channel_id.as_bytes().as_slice())
            .fetch_one(&harness.pool)
            .await?
                > 0
        );
        drop(foreground);
        return Ok(());
    }
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let now = fired_at + i64::from(selected.definition.waves.first().ok_or("wave")?.delay_ms);
    if token_raid || key.as_str() == "raid:badger" {
        // These persistent raids have a single wave due at the claim cutoff.
        assert!(
            harness
                .root
                .advance_raid_run(
                    &harness.node,
                    firing,
                    owner.channel_id,
                    generation,
                    selected.definition.clone(),
                    0,
                )
                .await?
                .is_none()
        );
    }
    if key.as_str() == "raid:porthope.stampede" {
        let announcement = harness.root.advance_raid_run(
            &harness.node, firing, owner.channel_id, generation, selected.definition.clone(), 1_000,
        ).await?.ok_or("Stampede announcement")?;
        assert!(matches!(announcement.action, CommittedRaidAction::Announcement { .. }));
        harness.root.acknowledge_raid_effect(&harness.node, announcement.identity, vec![], 1_000).await?;
    }
    let mut wave = harness.root.advance_raid_run(
        &harness.node, firing, owner.channel_id, generation, selected.definition.clone(), now,
    ).await?.ok_or("committed wave")?;
    if flower {
        assert!(matches!(
            wave.action,
            CommittedRaidAction::Announcement { .. }
        ));
        assert_eq!(
            harness
                .root
                .acknowledge_raid_effect(&harness.node, wave.identity, Vec::new(), now)
                .await?,
            RaidWrite::Applied
        );
        wave = harness
            .root
            .advance_raid_run(
                &harness.node,
                firing,
                owner.channel_id,
                generation,
                selected.definition.clone(),
                now,
            )
            .await?
            .ok_or("Flower first committed wave")?;
    }
    let outcomes = owner
        .apply_raid_wave(&wave, &selected, bundle_digest)
        .await
        .map_err(|_| "physical raid wave")?
        .ok_or("physical raid wave parked")?;
    assert_eq!(outcomes.len(), expected);
    assert!(outcomes.iter().all(|outcome| outcome.placed));
    assert_eq!(
        owner
            .apply_raid_wave(&wave, &selected, bundle_digest)
            .await
            .map_err(|_| "physical raid replay")?
            .ok_or("physical raid replay parked")?,
        outcomes
    );
    let statuses = {
        let runtime = deps.runtime.lock().await;
        let statuses = runtime.raid_creatures(firing).map_err(debug)?;
        assert_eq!(statuses.len(), expected);
        let mut occupied = std::collections::BTreeSet::new();
        for status in &statuses {
            assert!(status.alive);
            assert_eq!(status.boss, boss);
            let RaidSpawnOutcome::Placed(actor) = status.outcome else {
                return Err("missing actor".into());
            };
            let at = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            assert!(first_area.contains(RaidPosition {
                x: at.x,
                y: at.y,
                floor: at.floor
            }));
            assert!(occupied.insert((at.x, at.y, at.floor)));
            let snapshot = runtime.companion_snapshot(actor).map_err(debug)?;
            assert!(snapshot.maximum_health > 0);
            assert_eq!(
                snapshot.state.policy.definition_key,
                selected.definition.waves[0].entries[0].creature.as_str()
            );
        }
        statuses
    };
    if token_raid {
        assert_eq!(
            harness.root.acknowledge_raid_effect(&harness.node, wave.identity, outcomes, now).await?,
            RaidWrite::Applied,
        );
        let RaidSpawnOutcome::Placed(zushuka) = statuses[0].outcome else {
            return Err("source Zushuka actor".into());
        };
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        return super::questpc7_tokens_fixtures::earned_journey(
            &mut owner, &mut admitted, harness, zushuka,
        ).await;
    }
    if flower {
        assert_eq!(
            selected.definition.waves[0].entries[0].creature.as_str(),
            "oteryn:creature.dryad"
        );
        assert_eq!(
            harness
                .root
                .acknowledge_raid_effect(&harness.node, wave.identity, outcomes, now)
                .await?,
            RaidWrite::Applied
        );
        assert!(
            harness
                .root
                .advance_raid_run(
                    &harness.node,
                    firing,
                    owner.channel_id,
                    generation,
                    selected.definition.clone(),
                    now + 899_999
                )
                .await?
                .is_none()
        );
        let placed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_world_raid_creature_placements WHERE placed",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(placed, 25, "replay keeps exactly one native wave");
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .raid_creatures(firing)
                .map_err(debug)?
                .iter()
                .filter(|status| status.alive)
                .count(),
            25
        );
        eprintln!("WORLD_SRC POSTGRES_CASE_COMPLETED Flower physical native25 replay25");
        return Ok(());
    }
    if !boss {
        assert_eq!(
            harness
                .root
                .acknowledge_raid_effect(&harness.node, wave.identity, outcomes, now)
                .await?,
            RaidWrite::Applied
        );
        let end = harness
            .root
            .advance_raid_run(
                &harness.node,
                firing,
                owner.channel_id,
                generation,
                selected.definition.clone(),
                now,
            )
            .await?
            .ok_or("persistent schedule end")?;
        assert_eq!(end.action, CommittedRaidAction::Complete { cleanup: false });
        let mut runtime = deps.runtime.lock().await;
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        runtime
            .finish_raid_run(stamp, firing, false)
            .map_err(debug)?;
        assert_eq!(
            runtime
                .raid_creatures(firing)
                .map_err(debug)?
                .iter()
                .filter(|status| status.alive)
                .count(),
            expected
        );
        drop(runtime);
        harness
            .root
            .acknowledge_raid_effect(&harness.node, end.identity, Vec::new(), now)
            .await?;
    } else if phased_boss {
        assert_eq!(
            harness
                .root
                .acknowledge_raid_effect(&harness.node, wave.identity, outcomes, now)
                .await?,
            RaidWrite::Applied
        );
    }
    let credited = if key.as_str() == "raid:porthope.stampede" {
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        assert!(
            owner.progression_binding(admitted.game_session_id).is_some(),
            "the credited raider has a bound progression profile"
        );
        let fence = owner
            .current_quest_fence(deps.admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("Stampede reward fence")?;
        let character =
            crate::foundation::CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                fence.game_session_id,
                crate::foundation::CharacterLease::new(character, fence.character_lease_generation)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        deps.initialize(&owner).await;
        let frame_binding = deps.runtime.lock().await.content_pin().frame_binding_digest();
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(owner.channel_id.as_bytes().as_slice())
            .execute(&harness.pool)
            .await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(owner.channel_id.as_bytes().as_slice())
            .bind(digest.as_slice())
            .bind(active.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice())
            .execute(&harness.pool)
            .await?;
        let queue = owner.states.attack.lock().await.kills().clone();
        Some((fence, character, queue))
    } else {
        None
    };
    // The existing test-only damage writer commits through real HP/actor state;
    // no fabricated database death or administrative despawn substitutes for it.
    let mut deaths = Vec::with_capacity(statuses.len());
    for (index, status) in statuses.iter().enumerate() {
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            return Err("placed actor".into());
        };
        let mut runtime = deps.runtime.lock().await;
        let health = runtime
            .companion_snapshot(actor)
            .map_err(debug)?
            .maximum_health;
        if let Some((fence, character, queue)) = credited.as_ref().filter(|_| index < 6) {
            use crate::gameplay_transport::kill_reward::{
                DrainOutcome, KillSink, record_creature_kill,
            };
            let command = crate::foundation::CommandRef::new(
                fence.game_session_id,
                crate::foundation::CommandId::new(100 + u64::try_from(index)?).map_err(debug)?,
            );
            let observed = owner.owner_now();
            let at = observed.get() / 1000;
            runtime
                .borrow_exact_actor_commit_at(at)
                .commit_damage_for_bound_attacker(
                    actor,
                    deps.actor,
                    command,
                    0,
                    crate::foundation::OwnerDamageCommand {
                        target: b"oteryn:creature.terrified_elephant",
                        occurrence: b"stampede",
                        binding: b"stampede-credit",
                        damage: health,
                    },
                )
                .map_err(debug)?;
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: None,
                    activity: &[],
                    queue,
                    rewards: native.reward_table(),
                    charms: None,
                },
                actor,
                crate::combat::CapturedRewardPrincipal {
                    character: *character,
                    lease_generation: fence.character_lease_generation,
                    session: fence.game_session_id,
                    actor: deps.actor,
                },
                at,
                Some(observed),
            );
            assert!(queue.has_session(fence.game_session_id));
            assert!(!runtime.contains_live_creature(actor));
            drop(runtime);
            assert_eq!(
                owner.drain_kill_rewards(fence.game_session_id).await,
                DrainOutcome::Drained
            );
            let (kills, awards): (i64, i64) = sqlx::query_as(
                "SELECT progress.kill_count,
                        (SELECT count(*) FROM game_account_achievements
                         WHERE account_id=root.account_id
                           AND achievement_key='oteryn:achievement/trail_of_the_ape_god')
                 FROM game_character_roots root
                 JOIN game_character_bestiary_progress progress USING (character_id)
                 WHERE root.character_id=encode($1,'hex')::uuid
                   AND progress.race_key='oteryn:creature.terrified_elephant'",
            )
            .bind(character.as_bytes().as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(kills, i64::try_from(index)? + 1);
            assert_eq!(awards, i64::from(index >= 4));
        } else {
            // The carrier rejects an unsequenced occurrence containing a NUL byte.
            let occurrence = format!(
                "raid-live-death:{}:{}:{}",
                status.identity.wave, status.identity.entry, status.identity.index
            );
            runtime
                .commit_monster_lab_damage(actor, occurrence.as_bytes(), health)
                .map_err(debug)?;
            assert!(!runtime.contains_live_creature(actor));
        }
        deaths.push(RaidCreatureIdentity {
            wave: status.identity.wave,
            entry: status.identity.entry,
            index: status.identity.index,
        });
    }
    if boss {
        // Sugar dies before its wave ACK; Dracola dies after ACK, while a
        // delayed poll makes the later sourced Lich wave already due. Both
        // must end through the actual driver before any further new spawn.
        let drive_at = if phased_boss {
            i64::from(
                selected
                    .definition
                    .waves
                    .last()
                    .ok_or("last wave")?
                    .delay_ms,
            ) + 1
        } else {
            now + 1
        };
        let mut progress = crate::gameplay_transport::raid_live::RaidEffectProgress::default();
        owner
            .drive_raid_firing(
                firing,
                &key,
                &catalogue,
                bundle_digest,
                drive_at,
                &mut progress,
            )
            .await
            .map_err(|_| "raid effect driver after uncertain wave ACK")?;
        if phased_boss {
            let later: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_world_raid_effects WHERE action_kind=2 AND wave>0",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(later, 0, "boss death precedes every newly due later wave");
            let mut retry = crate::gameplay_transport::raid_live::RaidEffectProgress::default();
            owner
                .drive_raid_firing(
                    firing,
                    &key,
                    &catalogue,
                    bundle_digest,
                    drive_at + 1,
                    &mut retry,
                )
                .await
                .map_err(|_| "raid effect driver after settled boss end")?;
        }
        let placed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_world_raid_creature_placements WHERE placed",
        )
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(placed, 1);
        let cleaned: i64 = sqlx::query_scalar("SELECT count(*) FROM game_world_raid_effects WHERE action_kind=3 AND cleanup AND state=2")
            .fetch_one(&harness.pool).await?;
        assert_eq!(cleaned, 1);
    } else {
        assert_eq!(
            harness
                .root
                .record_raid_creature_deaths(&harness.node, wave.identity, deaths)
                .await?,
            RaidWrite::Applied
        );
    }
    assert!(
        harness
            .root
            .due_raid_firings(owner.channel_id)
            .await?
            .is_empty()
    );
    if gaz_opening {
        let proof: (String, Vec<u8>) = sqlx::query_as(
            "SELECT reset_epoch::text,uuid_send(firing_id) FROM game_world_raid_first_defeats
             WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2",
        )
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(key.as_str())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(proof, ("1".to_owned(), firing.to_vec()));
    }
    let result = harness.root.query_raid_schedule(owner.channel_id).await?;
    assert!(!result.running);
    assert_eq!(result.active_creatures, 0);
    let pending: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_world_raid_effects WHERE state=1")
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(pending, 0);
    Ok(())
}
