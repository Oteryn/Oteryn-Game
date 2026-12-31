//! Bigfoot's Burden through the Gnomebase recruitment examinations.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::local;
use super::questpc8_authored_programmes_fixtures::step;
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{sync::Arc, time::Instant};

#[test]
fn bigfoot_recruitment_from_xelvar() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "bigfoot-recruitment",
        256 << 20,
        move || {
            super::fixture::run(async |_| {
                let h =
                    Harness::create_with_admission_seed(admin, "bigfoot_recruitment", false, false)
                        .await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED bigfoot_recruitment_from_xelvar duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn tile(Position { x, y, floor }: Position) -> TilePos {
    TilePos { x, y, floor }
}

fn placement(npc: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(npc)?.ok_or("npc placement")?;
    let mut pos: Position = serde_json::from_value(row["cell"].clone())?;
    pos.floor = -pos.floor;
    Ok(pos)
}

async fn track(h: &Harness, key: &str) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(id(41).as_slice()).bind(key).fetch_optional(&h.pool).await?)
}

async fn carried(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.definition_production_key=$2")
        .bind(id(41).as_slice()).bind(item).fetch_one(&h.pool).await?)
}

// Some Gnomebase contacts and crystals have solid scenery on their south side.
fn approach(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    target: Position,
) -> TestResult<(TilePos, StepDirection)> {
    use StepDirection::*;
    for direction in [
        North, East, South, West, NorthEast, NorthWest, SouthEast, SouthWest,
    ] {
        let (dx, dy) = direction.delta();
        let from = Position {
            x: u16::try_from(i32::from(target.x) - dx)?,
            y: u16::try_from(i32::from(target.y) - dy)?,
            ..target
        };
        if super::classic_quest_native_fixtures::walkable(owner, from) {
            return Ok((tile(from), direction));
        }
    }
    Err(format!("no walkable approach to {target:?}").into())
}

async fn journey(h: &Harness) -> TestResult {
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = world_callbacks::load_for(lowered.catalogue())?;
    let callback = |suffix: &str| {
        callbacks
            .iter()
            .find(|c| c.key.ends_with(suffix))
            .ok_or("Bigfoot callback")
    };
    let gate = callback("/bigfoot-burden/gnomebase-04")?;
    let entry = gate.selector.native.as_ref().ok_or("gate")?.position;
    let landing = gate.teleport.ok_or("GCTS")?;
    let line = &gate.storage[0].track;
    let crystal = &gate.item_on_target.as_ref().ok_or("gate cost")?.item;
    let start = Position {
        x: entry.x - 1,
        ..entry
    };
    let rules = oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&gate.quest)
        .ok_or("Bigfoot NPC rules")?;
    let npc = |part: &str| {
        rules
            .document
            .rules
            .iter()
            .find(|rule| rule.key.contains(part))
            .map(|rule| rule.npc.as_str())
            .ok_or("NPC rule")
    };
    let keys = [
        npc("/xelvar/")?,
        npc("/gnomerik/")?,
        npc("/gnomespector/")?,
        npc("/gnomaticus/")?,
        npc("/gnomewart/")?,
        npc("/gnomelvis/")?,
        npc("/doctor_gnomedix/")?,
    ];
    let positions = [
        placement(keys[0])?,
        placement(keys[1])?,
        placement(keys[2])?,
        placement(keys[3])?,
        placement(keys[4])?,
        placement(keys[5])?,
        placement(keys[6])?,
    ];
    let fresh = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native item provider")?;
    let world = super::source_world_crop::compiled_step_passage(
        [tile(start), tile(entry), tile(landing)],
        native,
    )?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        16,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, local(start))
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;

    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.item_fence = Some(fence.item_fence());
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
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_premium(id(40), admitted.game_session_id);
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    let available = [1, 2, 3, 4, 6, 11, 12, 13, 15, 16, 18];
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &available)
            .ok_or("journey capabilities")?;
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    let [xelvar, gnomerik, spector, gunner, wart, elvis, doctor] =
        install_positions(&owner, &admitted, keys, positions).await?;
    // Only wire commands advance session continuity. NPC talk calls the owner directly.
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(start)
    );
    assert_eq!(track(h, line).await?, None);
    assert_eq!(carried(h, crystal).await?, 0);
    arrive(&owner, &admitted, approach(&owner, positions[0])?.0).await?;
    talk(&mut owner, &admitted, xelvar, 101, "hi").await?;
    let joined = talk(&mut owner, &admitted, xelvar, 102, "join").await?;
    assert!(
        joined
            .iter()
            .any(|line| line.contains("four gnomish teleport crystals"))
    );
    assert_eq!(track(h, line).await?, Some(1));
    assert_eq!(carried(h, crystal).await?, 4);
    let repeat = talk(&mut owner, &admitted, xelvar, 103, "join").await?;
    assert_eq!(repeat, ["You already talked with me."]);
    assert_eq!(track(h, line).await?, Some(1));
    assert_eq!(carried(h, crystal).await?, 4);
    arrive(&owner, &admitted, tile(start)).await?;
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(start)
    );
    assert_eq!(carried(h, crystal).await?, 4);
    assert_eq!(track(h, line).await?, Some(1));
    super::questpc6_fibula_route_fixtures::level(
        &owner,
        &mut admitted,
        gate.minimum_level.ok_or("GCTS level")?,
    )
    .await?;
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        local(landing)
    );
    assert_eq!(carried(h, crystal).await?, 3);
    assert_eq!(track(h, line).await?, Some(1));
    arrive(&owner, &admitted, approach(&owner, positions[1])?.0).await?;
    talk(&mut owner, &admitted, gnomerik, 106, "hi").await?;
    assert_eq!(track(h, line).await?, Some(3));
    talk(&mut owner, &admitted, gnomerik, 107, "recruitment").await?;
    talk(&mut owner, &admitted, gnomerik, 108, "yes").await?;
    assert_eq!(track(h, line).await?, Some(5));
    // Perfect answers in Fandom's A Test In Gnomology.
    let score = "oteryn:quest-progress/quest/u9_60/bigfoots_burden/test";
    let mut points = 0;
    let mut command = 109;
    for answer in [
        "a", "c", "b", "d", "d", "d", "b", "d", "a", "a", "c", "c", "d", "a", "a", "d",
    ] {
        let question = talk(&mut owner, &admitted, gnomerik, command, "test").await?;
        assert!(!question.is_empty(), "question at {command}");
        let reply = talk(&mut owner, &admitted, gnomerik, command + 1, answer).await?;
        points += 7;
        assert_eq!(
            track(h, score).await?,
            Some(points),
            "question {question:?}, answer {answer}, reply {reply:?}"
        );
        command += 2;
    }
    let result = talk(&mut owner, &admitted, gnomerik, command, "result").await?;
    assert!(
        result.iter().any(|s| s.contains("112 of 112")),
        "{result:?}"
    );
    assert_eq!(track(h, line).await?, Some(6));
    arrive(&owner, &admitted, approach(&owner, positions[2])?.0).await?;
    talk(&mut owner, &admitted, spector, command + 1, "hi").await?;
    talk(&mut owner, &admitted, spector, command + 2, "recruit").await?;
    assert_eq!(track(h, line).await?, Some(8));
    let ray = callback("/bigfoot-burden/x-ray-18")?
        .selector
        .position
        .ok_or("g-ray")?;
    arrive(
        &owner,
        &admitted,
        tile(Position {
            y: ray.y - 1,
            ..ray
        }),
    )
    .await?;
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, StepDirection::South).await?;
    assert_eq!(track(h, line).await?, Some(10));
    let ear = callback("/bigfoot-burden/ear-exam-start")?;
    let platform = ear.selector.position.ok_or("ear platform")?;
    let (from, direction) = approach(&owner, platform)?;
    arrive(&owner, &admitted, from).await?;
    let greeting = talk(&mut owner, &admitted, doctor, command + 4, "hi").await?;
    assert!(
        greeting
            .iter()
            .any(|s| s.contains("Stand still on the examination platform"))
    );
    command += 1;
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, direction).await?;
    let message = &ear.storage[1].track;
    assert_eq!(track(h, message).await?, Some(2));
    // Leaving the platform forfeits the delayed credits. Start a fresh exam.
    arrive(&owner, &admitted, from).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(28))
        .ok_or("ear clock")?;
    owner.burn_fuses().await;
    assert_eq!(track(h, message).await?, Some(2));
    assert_eq!(track(h, line).await?, Some(10));
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, direction).await?;
    // movements_task_ear.lua advances once every four seconds while stationary.
    for index in 2..=8 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(4))
            .ok_or("ear clock")?;
        owner.burn_fuses().await;
        assert_eq!(track(h, message).await?, Some(index + 1));
        // Replaying the same timer pass cannot pay this or the next credit.
        owner.burn_fuses().await;
        assert_eq!(track(h, message).await?, Some(index + 1));
    }
    assert_eq!(track(h, line).await?, Some(11));

    arrive(&owner, &admitted, approach(&owner, positions[3])?.0).await?;
    talk(&mut owner, &admitted, gunner, command + 5, "hi").await?;
    talk(&mut owner, &admitted, gunner, command + 6, "shooting").await?;
    assert_eq!(track(h, line).await?, Some(13));
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    let cannon = callback("/bigfoot/cannon-1-hit-1")?;
    let gun = cannon.selector.native.as_ref().ok_or("cannon")?;
    let hit = cannon.effects.target_hit.ok_or("target")?;
    let lane = callbacks
        .iter()
        .find(|c| {
            c.quest == gate.quest
                && c.effects
                    .target_range
                    .is_some_and(|r| r.position == hit.position)
        })
        .ok_or("shooting lane")?;
    let stand = lane.selector.position.ok_or("platform")?;
    let (from, direction) = approach(&owner, stand)?;
    arrive(&owner, &admitted, from).await?;
    let wire_id = admitted.continuity.next_command_id;
    step(&mut owner, &mut admitted, wire_id, direction).await?;
    command += 8;
    for hits in 1..=5 {
        let mut raised = false;
        for _ in 0..64 {
            let range = lane.effects.target_range.ok_or("lane timer")?;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(range.every_seconds.into()))
                .ok_or("range clock")?;
            let map = owner.bundle_map().ok_or("map")?;
            let runtime = owner.runtime.lock().await;
            owner.turn_target_lanes(map, &runtime);
            if map
                .facts
                .movement_item_entries()
                .into_iter()
                .any(|(at, e)| at == tile(hit.position) && e.facts.appearance_id == hit.appearance)
            {
                raised = true;
                break;
            }
        }
        assert!(raised, "no dummy appeared");
        let target = object_target(&owner, tile(gun.position), gun.ordinal)?;
        let wire_id = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(&mut owner, &mut admitted, wire_id, &target).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, &cannon.storage[1].track).await?, Some(hits));
        command += 1;
    }
    assert_eq!(track(h, line).await?, Some(14));
    arrive(&owner, &admitted, approach(&owner, positions[3])?.0).await?;
    talk(&mut owner, &admitted, gunner, command, "hi").await?;
    talk(&mut owner, &admitted, gunner, command + 1, "report").await?;
    assert_eq!(track(h, line).await?, Some(15));
    arrive(&owner, &admitted, approach(&owner, positions[4])?.0).await?;
    talk(&mut owner, &admitted, wart, command + 2, "hi").await?;
    talk(&mut owner, &admitted, wart, command + 3, "endurance").await?;
    assert_eq!(track(h, line).await?, Some(17));
    command += 4;
    for name in [
        "/bigfoot-burden/endurance-entry",
        "/bigfoot-burden/endurance-finish",
    ] {
        let portal = callback(name)?;
        let pos = portal
            .selector
            .native
            .as_ref()
            .ok_or("endurance tile")?
            .position;
        let (from, direction) = approach(&owner, pos)?;
        arrive(&owner, &admitted, from).await?;
        let wire_id = admitted.continuity.next_command_id;
        step(&mut owner, &mut admitted, wire_id, direction).await?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            local(portal.teleport.ok_or("endurance destination")?)
        );
        command += 1;
    }
    assert_eq!(track(h, line).await?, Some(18));
    arrive(&owner, &admitted, approach(&owner, positions[4])?.0).await?;
    talk(&mut owner, &admitted, wart, command, "hi").await?;
    talk(&mut owner, &admitted, wart, command + 1, "endurance").await?;
    assert_eq!(track(h, line).await?, Some(19));
    arrive(&owner, &admitted, approach(&owner, positions[5])?.0).await?;
    talk(&mut owner, &admitted, elvis, command + 2, "hi").await?;
    talk(&mut owner, &admitted, elvis, command + 3, "musical").await?;
    assert_eq!(track(h, line).await?, Some(21));
    command += 4;
    for note in 1..=7 {
        let first = callback(&format!("/bigfoot/melody-1-tone-{note}"))?;
        let tone = track(h, &first.storage[1].track)
            .await?
            .ok_or("drawn tone")?;
        let row = callback(&format!("/bigfoot/melody-{tone}-tone-{note}"))?;
        let stone = row.selector.native.as_ref().ok_or("melody crystal")?;
        arrive(&owner, &admitted, approach(&owner, stone.position)?.0).await?;
        let target = object_target(&owner, tile(stone.position), stone.ordinal)?;
        let wire_id = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(&mut owner, &mut admitted, wire_id, &target).await?,
            UseDisposition::Committed
        );
        assert_eq!(track(h, &first.storage[2].track).await?, Some(note + 1));
        command += 1;
    }
    assert_eq!(track(h, line).await?, Some(22));
    arrive(&owner, &admitted, approach(&owner, positions[5])?.0).await?;
    talk(&mut owner, &admitted, elvis, command, "hi").await?;
    talk(&mut owner, &admitted, elvis, command + 1, "musical").await?;
    assert_eq!(track(h, line).await?, Some(25));
    Ok(())
}
