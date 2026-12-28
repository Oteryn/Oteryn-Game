//! Shadowthorn uses shared home credits and the save owner, not a personal quest track.
use super::engworldchg_journals_fixtures::kill_actor;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::local;
use super::shards_research_fixtures::{interact_from, quantity};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world_change::{counter::CounterKind, phase};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

#[test]
fn thornfire_homes_save_and_bog_water() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "thornfire_journey", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED thornfire_homes_save_and_bog_water duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let epoch = 1;
    let data = phase::membership().ok_or("Shadowthorn membership")?;
    let area: Vec<_> = data.stations.iter().map(|&((x, y, _), _)| (x, y)).collect();
    let world = super::qc_pinned_world::world_near(native, &area)?;
    let map = &world;
    let stations = |bog: bool| {
        data.stations
            .iter()
            .filter_map(move |&((x, y, z), appearance)| {
                if (appearance == phase::BOG) != bog {
                    return None;
                }
                let floor = -z;
                let ordinal = super::qc_pinned_world::ordinal(
                    map.base().tile(x, y, floor)?,
                    appearance,
                    None,
                )
                .ok()?;
                let approach = [x - 1, x + 1]
                    .into_iter()
                    .find(|&x| map.enterable(crate::map::overlay::TilePos { x, y, floor }))?;
                Some((
                    Position {
                        x: approach,
                        y,
                        floor,
                    },
                    Position { x, y, floor },
                    ordinal,
                ))
            })
    };
    let bog = stations(true).next().ok_or("published bog")?;
    let fires = stations(false);
    let craft: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/items/thornfire-craft.json"
    ))?;
    let origin = local(bog.0);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        // Spawn activation reserves half the slots for players (carrier.rs:1162).
        2 * (data.homes(phase::RESTORED).len() + 1),
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = epoch;
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    super::world_journey_day::publish(h, wid, epoch).await?;
    let day = h.root.world_changes(wid, epoch).await?.ok_or("day")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    owner
        .runtime
        .lock()
        .await
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;
    assert_eq!(day.thornfire_stage, phase::RESTORED);
    clear_homes(h, &owner, &admitted).await?;
    eprintln!("THORNFIRE homes={}", data.homes(phase::RESTORED).len());
    owner.reset_epoch += 1;
    super::world_journey_day::publish(h, wid, owner.reset_epoch).await?;
    let burning = h
        .root
        .world_changes(wid, owner.reset_epoch)
        .await?
        .ok_or("burning day")?;
    assert_eq!(burning.thornfire_stage, phase::BURNING);
    eprintln!("THORNFIRE burning");
    assert_eq!(counter(h).await?.counts, [0; 3]);

    // Purchased elsewhere. Crystal 201189f8 prepared_bucket.lua and content/craft/recipes.json.
    super::nihaka_fixtures::carried_prerequisites(
        &owner,
        &admitted,
        bog.0,
        &[11466, 2873, 12547, 12547],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[4, 6, 11, 14, 15, 18],
    )?;
    let refused = interact_from(&mut owner, &mut admitted, 2873, bog.0, bog.1, bog.2).await?;
    assert_eq!(refused, UseDisposition::NothingToUse);
    assert_eq!(quantity(h, &owner, 2873).await?, 1);
    let index = native.item_index().ok_or("item index")?;
    let reference = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("ingredient")
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(std::num::NonZeroU64::MIN)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (mut admitted, result, _) = super::item_craft_fixtures::exchange_carried(
        &owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference("oteryn:item.tibia.i11466")?),
        Some(reference("oteryn:item.tibia.i2873")?),
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed);
    for item in [11466, 2873] {
        assert_eq!(quantity(h, &owner, item).await?, 0);
    }
    let empty = u32::from(phase::EMPTY_BUCKET);
    let filled = u32::from(phase::FILLED_BUCKET);
    assert_eq!(quantity(h, &owner, empty).await?, 1);
    let mut attempts = 0;
    for (n, fire) in (1_u64..).zip(fires) {
        assert_eq!(
            interact_from(&mut owner, &mut admitted, empty, bog.0, bog.1, bog.2).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, &owner, filled).await?, 1);
        assert_eq!(quantity(h, &owner, empty).await?, 0);
        let lifetime:i64 = sqlx::query_scalar("SELECT duration_millis FROM game_spell_item_temporal_schedules WHERE definition_production_key=$1 AND EXISTS (SELECT 1 FROM game_item_instances i WHERE i.item_instance_id=game_spell_item_temporal_schedules.item_instance_id AND i.lifecycle=1)").bind(format!("oteryn:item.tibia.i{filled}")).fetch_one(&h.pool).await?;
        assert_eq!(craft["decay_ms"], lifetime);
        assert_eq!(
            interact_from(&mut owner, &mut admitted, filled, fire.0, fire.1, fire.2).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, &owner, empty).await?, 1);
        assert_eq!(quantity(h, &owner, filled).await?, 0);
        assert_eq!(counter(h).await?.counts, [0, n, 0]);
        let personal:i64=sqlx::query_scalar("SELECT progress FROM game_character_achievement_progress WHERE achievement_key='oteryn:achievement/firefighter'").fetch_one(&h.pool).await?;
        assert_eq!(personal, i64::try_from(n)?);
        eprintln!("THORNFIRE extinguished={n}");

        let wolf = {
            let rt = owner.runtime.lock().await;
            rt.visible_entities()
                .creatures
                .iter()
                .find(|c| rt.matches_live_creature_identity(c.actor, phase::WOLF.as_bytes()))
                .map(|c| c.actor)
        };
        if let Some(wolf) = wolf {
            tame(
                h,
                &mut owner,
                &mut admitted,
                bog.0,
                bog.1,
                wolf,
                attempts == 0,
            )
            .await?;
            attempts += 1;
            if attempts == 2 {
                break;
            }
        }
    }
    assert_eq!(
        attempts, 2,
        "a second genuine wolf must refuse the owned mount"
    );
    Ok(())
}

async fn clear_homes(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use oteryn_gameplay_entities::carrier::ActivationSpawnPoint;
    let homes = phase::membership().ok_or("homes")?.homes(phase::RESTORED);
    let cycles = counter(h).await?;
    assert_eq!(cycles.counts, [0; 3]);
    let cohorts: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/raids/world-change-spawns.json"
    ))?;
    let prefix = cohorts["thornfire_prefix"].as_str().ok_or("home prefix")?;
    let actors = {
        let mut runtime = owner.runtime.lock().await;
        let mut points = Vec::new();
        for &((x, y, z), ref creature, delay) in homes {
            let policy = runtime.companion_policy(creature).map_err(debug)?;
            let spawn = ActivationSpawnPoint::from((
                (i32::from(x), i32::from(y), i16::from(z)),
                delay,
                creature.clone(),
                u64::try_from(policy.maximum_health)?,
                policy.blocked_by_nearby_players,
            ));
            points.push((vec![spawn], 5_000));
        }
        runtime
            .begin_activation_spawn_sources(points)
            .map_err(debug)?;
        runtime.realize_activation_spawn_window(0).map_err(debug)?;
        let actors = runtime.spawn_point_creatures();
        for (point, _, _) in &actors {
            runtime
                .bind_world_spawn_source(
                    point.source,
                    &format!("{prefix}{}", point.source),
                    cycles.credit_generation,
                )
                .map_err(debug)?;
        }
        actors
    };
    assert_eq!(actors.len(), homes.len());
    let mut mask = 0;
    for (point, _, actor) in actors {
        kill_actor(
            owner,
            admitted,
            actor.ok_or("live elf")?,
            1000 + u64::from(point.source),
        )
        .await?;
        mask |= 1_u64 << point.source;
        let state = counter(h).await?;
        assert_eq!(state.stage, phase::RESTORED);
        assert_eq!(state.counts, [mask, 0, 0]);
    }
    Ok(())
}
async fn counter(h: &Harness) -> TestResult<oteryn_gameplay_world_change::counter::CounterState> {
    let sqlx::types::Json(state) =
        sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE change_key=$1")
            .bind(CounterKind::Thornfire.key())
            .fetch_one(&h.pool)
            .await?;
    Ok(state)
}

async fn tame(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    approach: Position,
    bog: Position,
    wolf: crate::foundation::ExactActorRef,
    first: bool,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::wire;
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
    let rule = crate::content::native_gameplay::mount_taming::rules()
        .iter()
        .find(|rule| rule.item_key == "oteryn:item.tibia.i12547")
        .ok_or("Diapason")?;
    let entity = {
        let mut rt = owner.runtime.lock().await;
        let before = rt.read_actor_position(wolf).map_err(debug)?;
        let pad = before.position();
        assert!(phase::WOLF_PADS.contains(&(
            u16::try_from(pad.x)?,
            u16::try_from(pad.y)?,
            i8::try_from(pad.floor)?
        )));
        // Prepare the end of the lure. Commit the final adjacent step and run its real tile callback.
        let edge = rt
            .borrow_movement_position()
            .commit_creature_relocation(wolf, before, local(approach))
            .map_err(debug)?;
        let moved = rt
            .borrow_movement_position()
            .commit_cardinal(edge, local(bog))
            .map_err(debug)?;
        crate::movement::monster_map::apply_committed_step_in(
            &mut rt,
            owner.movement_cells(),
            wolf,
            moved.position(),
        );
        assert!(!rt.contains_live_creature(wolf));
        let visible = rt.visible_entities();
        let crystal = visible
            .creatures
            .iter()
            .find(|c| rt.matches_live_creature_identity(c.actor, rule.creature_key.as_bytes()))
            .ok_or("transformed Crystal Wolf")?;
        let snapshot = rt.companion_snapshot(crystal.actor).map_err(debug)?;
        assert_eq!(snapshot.position, local(bog));
        assert_eq!(snapshot.health, snapshot.state.policy.maximum_health);
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: crystal.actor.placement_identity(),
            generation: crystal.generation,
        }
    };
    super::classic_quests_fixtures::travel(owner, admitted, approach).await?;
    let tool = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", &rule.item_key, "definition-r1"))
        .ok_or("Diapason definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(tool),
        use_with: Some(entity),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    crate::gameplay_transport::mount_taming::test_draw::set(0);
    let reply = wire(owner, admitted, command, COMMAND_TYPE_USE_INTENT, payload).await?;
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        if first {
            UseDisposition::Committed
        } else {
            UseDisposition::RequirementNotMet
        }
    );
    assert_eq!(quantity(h, owner, 12547).await?, 1);
    let grants: Vec<String> =
        sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlocks")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(grants, [rule.grant_key.as_str()]);
    let achievements:Vec<String>=sqlx::query_scalar("SELECT achievement_key FROM game_account_achievements WHERE achievement_key IN ('oteryn:achievement/natural_born_cowboy','oteryn:achievement/the_right_tone') ORDER BY achievement_key").fetch_all(&h.pool).await?;
    assert_eq!(
        achievements,
        [
            "oteryn:achievement/natural_born_cowboy",
            "oteryn:achievement/the_right_tone"
        ]
    );
    Ok(())
}
