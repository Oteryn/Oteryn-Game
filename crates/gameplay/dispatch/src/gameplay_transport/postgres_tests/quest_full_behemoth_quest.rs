//! One character, one command stream. Prepare a backpack, level and Premium,
//! and relocate between distant native map crops. All progress is earned.
use super::{
    Dependencies, TestResult,
    annihilator_route_fixtures::use_target,
    desert_earned_route_fixtures::step,
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug, id, run},
    l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances},
    prepare_current_session,
    quest_world_callbacks_fixtures::{callback, local},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    connection::FirstEntryOutcome, item_ref_admission::NativeItemWeights,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    world_object::{UseDisposition, WorldObjectTarget},
    world_spatial::StepDirection,
};
use std::time::Instant;

#[test]
fn behemoth_quest_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "behemoth",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED behemoth_quest_journey duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        Harness::create_with_admission_seed(admin, "behemoth_journey", true, false)
            .await?
            .run_clean(play)
            .await
    })
}

async fn play(h: &Harness) -> TestResult {
    let entry = callback("m01b/behemoth/s1/entry")?;
    let lever = callback("behemoth")?;
    assert_eq!(entry.quest, lever.quest);
    assert_eq!(entry.storage.len(), 2);
    let minimum = entry.minimum_level.ok_or("entry level")?;
    assert!(entry.requires_live_premium());
    let trigger = entry.selector.position.ok_or("entry position")?;
    let start = Position {
        x: trigger.x + 1,
        ..trigger
    };
    // UID-only lever and expertise door have their coordinates in B3.
    let outer = Position {
        x: 33302,
        y: 31691,
        floor: -11,
    };
    let switch = Position {
        x: 33290,
        y: 31715,
        floor: -12,
    };
    let door = Position {
        x: 33297,
        y: 31670,
        floor: -14,
    };
    let attrs = super::classic_quest_source_fixtures::committed_attrs;
    assert_eq!(
        attrs(
            (switch.x, switch.y, switch.floor),
            lever.selector.appearance.ok_or("lever")?
        )?
        .unique,
        lever.selector.unique
    );
    assert_eq!(
        attrs((door.x, door.y, door.floor), 1648)?.action,
        Some(u16::try_from(1000 + minimum)?)
    );
    let is_reward = |key: &str| key.starts_with("oteryn:reward-claim.kv.behemothquest");
    let mut chests = super::quest_catalogue_chests_fixtures::cases_including(is_reward)?;
    chests.retain(|c| is_reward(&c.claim));
    chests.sort_by_key(|c| c.position);
    assert_eq!(chests.len(), 4);
    let first = chests[0].position;
    let last = chests[3].position;
    let wall = lever.passages.first().ok_or("passages")?.position;
    assert_eq!(lever.passages.len(), 5);
    let crop = |bytes, region, bounds| NativeCrop {
        bytes,
        region,
        bounds,
        start: (outer.x - 1, outer.y),
        expected: vec![],
    };
    let crops = vec![
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z11-x130-y123.b3"),
            (11, 130, 123),
            (outer.x - 1, outer.y, outer.x + 2, outer.y + 2),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z12-x129-y123.b3"),
            (12, 129, 123),
            (trigger.x, trigger.y, start.x + 1, start.y + 1),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z12-x130-y123.b3"),
            (12, 130, 123),
            (switch.x, switch.y, switch.x + 2, switch.y + 2),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z15-x130-y123.b3"),
            (15, 130, 123),
            (wall.x, wall.y, wall.x + 5, wall.y + 1),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z14-x130-y123.b3"),
            (14, 130, 123),
            (door.x, door.y - 1, door.x + 1, door.y + 2),
        ),
        crop(
            include_bytes!("../../../../../../content/world/placements/region-z13-x130-y123.b3"),
            (13, 130, 123),
            (first.0, first.1, last.0 + 1, last.1 + 2),
        ),
    ];
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let world =
        native_scene_with_appearances(native, crops, &[], &lever.lever.ok_or("lever states")?)?;
    let at = local(Position {
        x: outer.x - 1,
        ..outer
    });
    let frame_binding = world.frame_binding_digest(deps.admitted.world_id);
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame_binding,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
            )
            .ok_or("qualified claim-set Bundle room")?,
    );
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame_binding,
        world.map_revision_digest(),
        (at.x, at.y, at.floor),
    );
    let world_id = deps.admitted.world_id;
    let channel_id = deps.admitted.channel_id;
    let game_session_id = deps.admitted.game_session_id;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(actor, at)
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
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
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(super::quest_container_chests_fixtures::embedded_catalogue()?);
    admitted.runtime_actor = Some(actor);
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        game_session_id,
    )
    .await?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    deps.bind_lease(fence).await?;
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, minimum).await?;

    let target = |x, y, floor| -> TestResult<_> {
        let key = oteryn_world_bundle::bundle::placement_key(floor, x, y, 1).ok_or("placement")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        Ok(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })
    };
    let tile = |p: Position| TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    // Crystal door_level.lua:26-32. Both gates carry level action 1030; each
    // opens from its west side and moves the visitor onto the threshold.
    for y in [outer.y, outer.y + 1] {
        let gate = Position { y, ..outer };
        relocate(
            &owner,
            &admitted,
            Position {
                x: gate.x - 1,
                ..gate
            },
        )
        .await?;
        assert!(!world.enterable(tile(gate)));
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target(gate.x, y, gate.floor)?).await?,
            UseDisposition::Committed
        );
        assert!(world.enterable(tile(gate)));
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(gate)
        );
    }
    relocate(&owner, &admitted, start).await?;
    for premium_active in [false, true] {
        if premium_active {
            step(&mut owner, &mut admitted, StepDirection::East).await?;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), game_session_id);
        }
        step(&mut owner, &mut admitted, StepDirection::West).await?;
        for track in &entry.storage {
            let value = super::m39_bone_journey_fixtures::stage(h, &track.track).await?;
            assert_eq!(value, premium_active.then_some(1), "{}", track.track);
        }
    }
    relocate(
        &owner,
        &admitted,
        Position {
            x: switch.x + 1,
            y: switch.y + 1,
            ..switch
        },
    )
    .await?;
    for rock in &lever.passages {
        assert!(!world.enterable(tile(rock.position)));
    }
    assert_eq!(
        use_target(
            &mut owner,
            &mut admitted,
            &target(switch.x, switch.y, switch.floor)?
        )
        .await?,
        UseDisposition::Committed
    );
    for rock in &lever.passages {
        assert!(world.enterable(tile(rock.position)));
    }
    relocate(
        &owner,
        &admitted,
        Position {
            y: door.y + 1,
            ..door
        },
    )
    .await?;
    assert!(!world.enterable(tile(door)));
    assert_eq!(
        use_target(
            &mut owner,
            &mut admitted,
            &target(door.x, door.y, door.floor)?
        )
        .await?,
        UseDisposition::Committed
    );
    assert!(world.enterable(tile(door)));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(door)
    );
    step(&mut owner, &mut admitted, StepDirection::North).await?;

    relocate(
        &owner,
        &admitted,
        Position {
            x: first.0,
            y: first.1 + 1,
            floor: first.2,
        },
    )
    .await?;
    let mut previous = first.0;
    for (index, chest) in chests.iter().enumerate() {
        let (x, y, floor) = chest.position;
        for _ in previous..x {
            step(&mut owner, &mut admitted, StepDirection::East).await?;
        }
        previous = x;
        let chest_target = target(x, y, floor)?;
        assert_eq!(
            use_target(&mut owner, &mut admitted, &chest_target).await?,
            UseDisposition::Committed,
            "{}",
            chest.claim
        );
        assert_eq!(
            use_target(&mut owner, &mut admitted, &chest_target).await?,
            UseDisposition::NothingToUse
        );
        let snapshot = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(
            snapshot
                .states()
                .get(&entry.quest)
                .ok_or("quest")?
                .completed,
            index + 1 == chests.len()
        );
        let bag = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await
            .map_err(debug)?
            .ok_or("backpack")?;
        assert_eq!(bag.entries.len(), index + 1);
        // The backpack lists the newest item first.
        let item = &bag.entries[0].item;
        assert_eq!(item.definition.production_key, chest.root);
        assert_eq!(item.quantity, chest.quantity);
        let children: Vec<(String, i64, i32)> = sqlx::query_as(
                "SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0)
                 FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id)
                 LEFT JOIN game_item_keys k USING(item_instance_id)
                 WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal",
            )
                .bind(item.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(children, chest.contents);
    }
    Ok(())
}
