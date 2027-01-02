//! Overhunting slice. Alexena advertises the change but has no phase reply.
//! Benevola owns the personal daily run and separate one-wolf contributions.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::durability::world_event::changes::counters::{
    CounterKind, Credit, CreditEvent, CreditOutcome,
    benevola::{NPC, WOLF},
    bindings,
};
use crate::foundation::{
    ChannelContentPin, MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable,
    NpcPlacements,
};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::npc_command::NpcTalkOutcome;
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::capture_pickup::{OVERHUNTING as RULE, OVERHUNTING_TRAP};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;
use std::time::{Duration, Instant};

const GUIDE: &str = "oteryn:npc.guide_alexena";
// Native B3 placement asserted against the source palette in capture_bundle.
const TRAP: (u16, u16) = (32599, 31748);
const WOLF_EPOCH: u64 = 2;
const CHANGE: CounterKind = CounterKind::Overhunting;

#[test]
fn guide_traps_and_benevola_daily_report() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        RULE.source,
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        RULE.quest,
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(key: &str) -> TestResult<NpcPlacements> {
    let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
    let cell = &row["cell"];
    Ok(NpcPlacements {
        key: key.into(),
        placements: vec![NpcPlacement {
            x: serde_json::from_value(cell["x"].clone())?,
            y: serde_json::from_value(cell["y"].clone())?,
            floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
            direction: MovementFacing::South,
        }],
    })
}

fn approach(row: &NpcPlacements) -> MovementLocalPosition {
    let at = row.placements[0];
    MovementLocalPosition {
        x: i32::from(at.x) - 1,
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

fn check_daily_route() -> TestResult {
    let definitions: serde_json::Value = serde_json::from_slice(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/definitions/quests-00100-00199.json"
    )))?;
    let row = definitions["records"]
        .as_array()
        .ok_or("quest records")?
        .iter()
        .find(|r| r["definition"]["identity"]["key"] == RULE.quest)
        .ok_or("Overhunting definition")?;
    let recipe = &row["definition"]["oteryn_recipe"]["payload"]["recipe"];
    let [start, _, capture, report] = recipe["stages"]
        .as_array()
        .ok_or("daily stages")?
        .as_slice()
    else {
        return Err("expected four Overhunting stages".into());
    };
    for (stage, kind) in [(start, "talk"), (report, "complete")] {
        assert_eq!(stage["kind"], kind);
        let [target] = stage["targets"].as_array().ok_or("NPC targets")?.as_slice() else {
            return Err("expected one mission NPC".into());
        };
        assert_eq!(
            format!(
                "oteryn:npc.{}",
                target.as_str().ok_or("NPC name")?.to_ascii_lowercase()
            ),
            NPC
        );
        assert!(
            stage["objective"]
                .as_str()
                .ok_or("objective")?
                .contains("mission")
        );
    }
    assert_eq!(capture["count"], RULE.target);
    Ok(())
}

fn scenario() -> TestResult {
    check_daily_route()?;
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "overhunting_daily", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("native generation")?;

        let native = active.native_gameplay().ok_or("native gameplay")?;
        let guide = placement(GUIDE)?;
        let benevola = placement(NPC)?;
        let start = approach(&guide);
        let report = approach(&benevola);
        let bundle = capture_bundle(native)?;
        let base = pin.qualified_room();
        let cells = bundle
            .movement_cells(base.movement_cells())
            .map_err(debug)?;
        let room = base
            .bundle_view(
                cells,
                pin.frame_binding().digest(),
                bundle.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("trap room")?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            bundle.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let deps = Dependencies::with_content_and_capacity(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            4,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = deps.room.movement_cells().into();
        owner.active_generation = Some(active);
        owner.reset_epoch = WOLF_EPOCH;
        owner.quest_catalogue = Some(Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let model = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?
        .service_model_for_project()
        .map_err(debug)?;
        let book = NpcTalkBook::from_model(&model);
        assert!(book.get(GUIDE).is_some() && book.get(NPC).is_some());
        owner.states.chat.install_npc_talk(Arc::new(book));
        let session = deps.admitted.game_session_id;
        owner
            .states
            .chat
            .admit(session, "Nature helper", owner.owner_now());
        owner.states.chat.set_npc_service(session);
        deps.initialize(&owner).await;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "gameplay fence")?
            .ok_or("gameplay fence")?;

        super::bind_admitted_lease(&deps.runtime, deps.actor, fence.item_fence()).await?;
        let (guide, npc) = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![benevola, guide],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?;
            let entity = |key: &str| {
                runtime
                    .visible_entities()
                    .npcs
                    .iter()
                    .find(|n| runtime.npc_key(n.actor) == Some(key))
                    .map(|n| EntityRef {
                        identity: n.actor.placement_identity(),
                        generation: n.generation,
                    })
                    .ok_or("published NPC")
            };
            (entity(GUIDE)?, entity(NPC)?)
        };
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let epoch = WOLF_EPOCH - 1;
        let uuid = sqlx::types::Uuid::from_bytes(*world.as_bytes());
        for epoch in [epoch, epoch + 1] {
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES($1,$2::text::numeric,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,to_timestamp(0),'1970-01')")
                .bind(uuid).bind(epoch.to_string()).bind([7u8;32].as_slice()).execute(&h.pool).await?;
        }
        sqlx::query("INSERT INTO game_world_reset_active VALUES($1,$2::text::numeric)")
            .bind(uuid)
            .bind(epoch.to_string())
            .execute(&h.pool)
            .await?;

        // Prepare the prior community hunt via the World owner. Only the clock and
        // activation are fixture SQL. No quest state, items or counters are granted.
        let day = h
            .root
            .world_changes(world, epoch)
            .await?
            .ok_or("deer day")?;
        assert_eq!(day.counter_stages[CHANGE.index()], 1);
        let trap = MovementLocalPosition {
            x: TRAP.0.into(),
            y: TRAP.1.into(),
            floor: report.floor,
        };
        let at = (trap.x, trap.y, trap.floor);
        let rules = bindings()?;
        assert_eq!(
            rules.spawn_projection(RULE.creature, at, day.counter_stages),
            Some(None)
        );
        let deer = "oteryn:creature.white_deer";
        assert_eq!(rules.credits(deer, at), [(CHANGE, Credit::Kill(0))]);
        assert_eq!(
            rules.credits(RULE.creature, at),
            [(CHANGE, Credit::Kill(1))]
        );
        let now: i64 = sqlx::query_scalar(
            "SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint",
        )
        .fetch_one(&h.pool)
        .await?;
        for kill in 0..rules.parameters.deer_kills {
            let mut occurrence = world.as_bytes().to_vec();
            occurrence.extend_from_slice(deps.admitted.channel_id.as_bytes());
            occurrence.extend_from_slice(&fence.scope_ownership_generation.get().to_be_bytes());
            occurrence.extend_from_slice(&kill.to_be_bytes());
            occurrence.extend_from_slice(&1u32.to_be_bytes());
            let event = CreditEvent {
                source_kind: 1,
                occurrence,
                credits: rules.credits(deer, at),
                counter_generations: day.counter_generations,
                occurred_at_ms: u64::try_from(now)?,
                character: Some(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                ),
            };
            assert!(
                matches!(
                    h.root
                        .credit_world_change_event(
                            &authority,
                            &h.node,
                            fence.runtime_scope,
                            fence.scope_ownership_generation,
                            epoch,
                            event
                        )
                        .await?,
                    CreditOutcome::Applied { .. }
                ),
                "deer credit {kill}"
            );
        }
        sqlx::query(
            "UPDATE game_world_reset_active SET reset_epoch=$2::text::numeric WHERE world_id=$1",
        )
        .bind(uuid)
        .bind(WOLF_EPOCH.to_string())
        .execute(&h.pool)
        .await?;
        let day = h
            .root
            .world_changes(world, owner.reset_epoch)
            .await?
            .ok_or("wolf day")?;
        assert_eq!(day.counter_stages[CHANGE.index()], 2);
        assert_eq!(
            rules.spawn_projection(RULE.creature, at, day.counter_stages),
            Some(Some(RULE.creature))
        );
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        let command = |command_id| UseCommand {
            game_session_id: session,
            command_id,
            item_fence: Some(fence.item_fence()),
        };
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        let lines: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/npcs/quests-dialogue.json"
        ))?;
        let say = async |owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
                         npc_actor,
                         id,
                         text: &str|
               -> TestResult<NpcTalkOutcome> {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(Duration::from_secs(2))
                .ok_or("talk clock")?;
            let reply = owner
                .npc_talk(
                    deps.actor,
                    command(id),
                    NpcTalkIntent {
                        npc_actor,
                        text: text.into(),
                    },
                )
                .await;
            assert!(!reply.unknown, "{text}");
            Ok(reply)
        };
        assert_eq!(
            say(&mut owner, guide, 1, "hi").await?.disposition,
            NpcIntentDisposition::Ok
        );
        let keywords = say(&mut owner, guide, 2, "change").await?;
        assert!(
            keywords
                .conversation
                .ok_or("Guide topics")?
                .lines
                .iter()
                .any(|s| s.contains("Overhunting"))
        );
        let status = say(&mut owner, guide, 3, RULE.source).await?;
        eprintln!(
            "Guide overhunting: {:?} {:?}",
            status.disposition, status.conversation
        );
        assert_eq!(status.disposition, NpcIntentDisposition::Ok);
        // This is the missing introduction. An accepted intent alone is not an answer.
        assert!(
            status.conversation.is_none(),
            "re-audit guide phase dialogue"
        );
        assert!(!status.inventory_changed);
        say(&mut owner, guide, 4, "bye").await?;
        super::autowalk_fixtures::place(&owner, admitted, report).await?;
        assert_eq!(
            say(&mut owner, npc, 5, "hi").await?.disposition,
            NpcIntentDisposition::Ok
        );
        let check = |reply: NpcTalkOutcome, key: &str| -> TestResult {
            assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
            assert_eq!(reply.inventory_changed, key == "benevola_thanks");
            assert_eq!(
                reply.conversation.ok_or("Benevola reply")?.lines,
                [lines[key].as_str().ok_or("line")?]
            );
            Ok(())
        };
        check(
            say(&mut owner, npc, 6, "mission").await?,
            "benevola_mission",
        )?;
        check(say(&mut owner, npc, 7, "yes").await?, "benevola_empty")?;
        progress(&h, 0, false, 0).await?;
        say(&mut owner, npc, 8, "bye").await?;
        super::autowalk_fixtures::place(
            &owner,
            admitted,
            MovementLocalPosition {
                x: trap.x + 1,
                ..trap
            },
        )
        .await?;
        for count in 1..=RULE.target {
            capture(
                &owner,
                &deps,
                &h,
                trap,
                u16::try_from(count)?,
                command(100 + u64::try_from(count)?),
            )
            .await?;
            progress(&h, count, false, 0).await?;
        }
        super::autowalk_fixtures::place(&owner, admitted, report).await?;
        assert_eq!(
            say(&mut owner, npc, 200, "hi").await?.disposition,
            NpcIntentDisposition::Ok
        );
        check(
            say(&mut owner, npc, 201, "mission").await?,
            "benevola_completed",
        )?;
        progress(&h, RULE.target, true, 0).await?;
        check(say(&mut owner, npc, 202, "yes").await?, "benevola_thanks")?;
        progress(&h, RULE.target, true, 1).await?;
        // A fresh mission command cannot complete again even with wolves left.
        check(
            say(&mut owner, npc, 203, "mission").await?,
            "benevola_captured",
        )?;
        progress(&h, RULE.target, true, 1).await?;
        for returned in 2..=RULE.target {
            let id = 204 + 2 * u64::try_from(returned)?;
            if returned > 2 {
                check(say(&mut owner, npc, id, "trap").await?, "benevola_captured")?;
            }
            check(
                say(&mut owner, npc, id + 1, "yes").await?,
                "benevola_thanks",
            )?;
            progress(&h, RULE.target, true, returned).await?;
        }
        check(
            say(&mut owner, npc, 300, "trap").await?,
            "benevola_captured",
        )?;
        check(say(&mut owner, npc, 301, "yes").await?, "benevola_empty")?;
        progress(&h, RULE.target, true, RULE.target).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

fn capture_bundle(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTile, NativeCrop, native_scene_with_appearances,
    };

    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x127-y124.b3"
            )),
            region: (7, 127, 124),
            bounds: (TRAP.0 - 1, TRAP.1, TRAP.0 + 2, TRAP.1 + 1),
            start: (TRAP.0 + 1, TRAP.1),
            expected: vec![ExpectedTile {
                position: TRAP,
                ids: vec![4515, u32::from(OVERHUNTING_TRAP)],
                counted_entry: None,
            }],
        }],
        &[],
        &[RULE.appearance],
    )
}

async fn capture(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    h: &Harness,
    trap: MovementLocalPosition,
    source: u16,
    command: UseCommand,
) -> TestResult {
    use crate::gameplay_transport::{
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    use crate::map::view::{EntrySource, MapFacts};
    use crate::movement::{CardinalStep, monster_map::CurrentMonsterMap};
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    {
        let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
        let mut tx = h.pool.begin().await?;
        let binding = deps.runtime.lock().await.binding();
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
                &mut tx,
                &permit,
                owner.root,
                owner.character,
                owner.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .map_err(debug)?;
        let objects = deps.door.lock().await;
        let mut runtime = deps.runtime.lock().await;
        let pin = runtime.content_pin().clone();
        let wolf = runtime
            .realize_native_qualification_spawn_for_source(
                source,
                pin,
                RULE.creature,
                MovementLocalPosition {
                    x: trap.x - 1,
                    ..trap
                },
            )
            .map_err(debug)?
            .actor;
        let mut map =
            CurrentMonsterMap::new(&mut tx, &authority, &runtime, &deps.room, &objects, native);
        assert_eq!(map.read(&runtime, trap).await, Some(true));
        let before = runtime.read_actor_position(wolf).map_err(debug)?;
        let after = map
            .view()
            .step(
                &mut runtime,
                deps.room.movement_cells(),
                wolf,
                before,
                CardinalStep::East,
            )
            .map_err(debug)?;
        assert_eq!(after.position(), trap);
        assert!(!runtime.contains_live_creature(wolf));
    }
    let map = owner.bundle_map().ok_or("trap region")?;
    let tile = crate::map::overlay::TilePos {
        x: trap.x.try_into()?,
        y: trap.y.try_into()?,
        floor: (-trap.floor).try_into()?,
    };
    let key = map
        .facts
        .movement_items(tile)
        .iter()
        .find_map(|entry| match entry.source {
            EntrySource::Added(id) if entry.facts.appearance_id == RULE.appearance => {
                Some(id.get())
            }
            _ => None,
        })
        .ok_or("captured wolf")?;
    let request = LoopMove {
        item: ItemKey::MapAdded(key),
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    assert_eq!(
        owner.move_loop_item(deps.actor, command, request).await,
        LoopMoveResult::Committed
    );
    assert!(map.facts.captured_movement_item(key).is_none());
    Ok(())
}

async fn progress(h: &Harness, count: i64, reported: bool, returned: i64) -> TestResult {
    let tracks: (i64, i64, i64) = sqlx::query_as(
        "SELECT max(value) FILTER (WHERE track_key=$1),max(value) FILTER (WHERE track_key=$2),
        max(value) FILTER (WHERE track_key=$3) FROM game_character_quest_tracks
        WHERE character_id=encode($4,'hex')::uuid AND quest_key=$5",
    )
    .bind(RULE.day)
    .bind(RULE.count)
    .bind(RULE.reported)
    .bind(id(41).as_slice())
    .bind(RULE.quest)
    .fetch_one(&h.pool)
    .await?;
    // The personal day encodes reset_epoch + 1 (zero means never accepted).
    assert_eq!(
        tracks,
        (i64::try_from(WOLF_EPOCH)? + 1, count, i64::from(reported))
    );
    let receipts:(i64,i64,bool)=sqlx::query_as(
        "SELECT count(*),count(*) FILTER (WHERE completes),bool_and(experience_before=experience_after)
        FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
        .bind(id(41).as_slice()).bind(RULE.quest).fetch_one(&h.pool).await?;
    assert_eq!(
        receipts,
        (1 + count + i64::from(reported), i64::from(reported), true)
    );
    let wolves:i64=sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key=$1 AND e.character_id=encode($2,'hex')::uuid").bind(WOLF).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    let recovery: i64 = sqlx::query_scalar(
        "SELECT (state->'counts'->>1)::bigint FROM game_world_change_counters WHERE change_key=$1",
    )
    .bind(CHANGE.key())
    .fetch_one(&h.pool)
    .await?;
    let goals: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/world-changes/counter-goals.json"
    ))?;
    assert_eq!(
        (wolves, recovery),
        (
            count - returned,
            returned * goals["trapped_weight"].as_i64().ok_or("weight")?
        )
    );
    Ok(())
}
