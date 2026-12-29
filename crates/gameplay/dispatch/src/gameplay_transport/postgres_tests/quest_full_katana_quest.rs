//! Fandom Katana Quest/Spoiler, from the grave through the escape teleport.
//! Only the starting position, backpack, shovel and rope are prepared.
use super::{
    Dependencies, TestResult,
    annihilator_route_fixtures::{step, use_target},
    explorer_brooch_journey_fixtures::{assert_at, rewards, step_expect},
    fixture::{Harness, debug},
    katana_quest_journey_fixtures::{relog, tile, walk},
    l6_world_pickups_fixtures::{ExpectedTeleport, NativeCrop, native_scene_with_appearances},
    quest_world_callbacks_fixtures::callback,
    reward_journey_fixtures::object,
    tibia_tales_fixtures::use_tool_at,
};
use crate::durability::{
    fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef,
    starter_grant::StarterTemplate,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Position};
use oteryn_protocol_oteryn::world_spatial::StepDisposition;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::StepDirection::{East, West},
};
use std::{sync::Arc, time::Instant};

const NAME: &str = "katana_grave_to_escape";

#[test]
fn katana_grave_to_escape() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    use super::kill_reward_e2e_fixtures::scenario_thread::{run_async, with_fixture};
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        eprintln!("POSTGRES_CASE_STARTED {NAME}");
        with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

async fn play(h: &Harness) -> TestResult {
    let entry = callback("m01b/katana/s1/id4603")?;
    let lever = callback("katana-hidden-lever")?;
    assert_eq!(entry.quest, lever.quest);
    let approach = entry.selector.position.ok_or("key approach")?;
    let handle = lever.selector.position.ok_or("lever")?;
    let door = lever
        .effects
        .scene
        .as_ref()
        .ok_or("door scene")?
        .open
        .first()
        .ok_or("reward door")?
        .position;
    // B3 region (125,125), pile 593, rope spot 386 and action 4603.
    let grave = pos(32151, 32150, -7);
    let rope = pos(32160, 32150, -9);
    let gate = pos(32179, 32149, -10);
    let start = tile(grave.x - 1, grave.y, grave.floor);
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    macro_rules! floor_crop {
        ($z:literal, $bounds:expr) => {
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z",
                    $z,
                    "-x125-y125.b3"
                )),
                region: ($z.parse()?, 125, 125),
                bounds: $bounds,
                start: (start.x, start.y),
                expected: Vec::new(),
            }
        };
    }
    let escape = ExpectedTeleport {
        position: (32171, 32149, 11),
        ordinal: 1,
        destination: (32180, 32148, 11),
    };
    let world = native_scene_with_appearances(
        native,
        vec![
            floor_crop!("07", (32149, 32149, 32153, 32152)),
            floor_crop!("08", (32137, 32146, 32167, 32163)),
            floor_crop!("09", (32141, 32128, 32187, 32164)),
            floor_crop!("10", (32170, 32143, 32187, 32154)),
            floor_crop!("11", (32169, 32143, 32187, 32154)),
        ],
        &[escape],
        &[594, 2773, 5108],
    )?;
    let shovel = "oteryn:item.tibia.i3457";
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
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
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        2,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let fresh = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    let session = admitted.game_session_id;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("fresh character fence")?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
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
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;
    for (index, item) in [shovel, "oteryn:item.tibia.i3003"].iter().enumerate() {
        super::quest_world_callbacks_fixtures::input_item(
            &owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: oteryn_gameplay_quests::quest::world_callbacks::Position {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                item: (*item).to_owned(),
                count: 1,
            },
            90_000 + u64::try_from(index)?,
            true,
        )
        .await?;
    }

    // Crystal 201189f8 data-global/startup/tables/chest.lua:475-482,1850-1864.
    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|_| true,
    )?;
    let corpse = |key: &str| -> TestResult<&_> {
        let claim = claims
            .served
            .iter()
            .find(|c| c.key.as_str() == key)
            .ok_or("corpse")?;
        let [placement] = claim.placements.as_slice() else {
            return Err("expected one corpse".into());
        };
        Ok(placement)
    };
    let key = "oteryn:reward-claim.quest.key.id4603";
    let helmet = "oteryn:reward-claim.kv.katanacorpse1";
    let sword = "oteryn:reward-claim.kv.katanacorpse2";
    let progress = async |entered: bool, expected: &[&str]| -> TestResult {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        for track in &entry.storage {
            assert_eq!(
                state.tracks().get(&track.track).copied(),
                entered.then_some(1)
            );
        }
        assert_eq!(
            state
                .states()
                .get(&entry.quest)
                .is_some_and(|s| s.completed),
            expected.len() == 3
        );
        let actual:Vec<String>=sqlx::query_scalar("SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 4")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(actual, expected);
        Ok(())
    };
    progress(false, &[]).await?;
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, grave, 0, 3457).await?,
        UseDisposition::Committed
    );
    step(&mut owner, &mut admitted, East).await?;
    assert_at(&owner, &admitted, tile(grave.x, grave.y, -8)).await?;
    walk(&mut owner, &mut admitted, tile(32146, 32158, -9)).await?;
    walk(&mut owner, &mut admitted, tile(rope.x, rope.y, rope.floor)).await?;
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, rope, 0, 3003).await?,
        UseDisposition::Committed
    );
    assert_at(&owner, &admitted, tile(rope.x, rope.y + 1, -8)).await?;
    // Drop through the other hole and cross the poison fields.
    walk(&mut owner, &mut admitted, tile(32163, 32151, -9)).await?;
    walk(
        &mut owner,
        &mut admitted,
        tile(approach.x, approach.y, approach.floor),
    )
    .await?;
    progress(true, &[]).await?;
    let cache =
        super::katana_quest_journey_fixtures::target(&world, corpse(key)?.bundle_placement_key);
    assert_eq!(
        use_target(&mut owner, &mut admitted, &cache).await?,
        UseDisposition::Committed
    );
    progress(true, &[key]).await?;
    let before_gate = tile(gate.x - 1, gate.y, gate.floor);
    walk(&mut owner, &mut admitted, before_gate).await?;
    step_expect(&mut owner, &mut admitted, East, StepDisposition::Blocked).await?;
    assert_at(&owner, &admitted, before_gate).await?;
    progress(true, &[key]).await?;
    assert_eq!(
        use_tool_at(&mut owner, &mut admitted, gate, 1, 2969).await?,
        UseDisposition::Committed
    );
    step(&mut owner, &mut admitted, East).await?;
    walk(
        &mut owner,
        &mut admitted,
        tile(handle.x, handle.y + 1, handle.floor),
    )
    .await?;
    let target = object(
        &world,
        tile(handle.x, handle.y, handle.floor),
        lever.selector.appearance.ok_or("lever appearance")?,
        lever.selector.unique,
    )?;
    let doorway = tile(door.x, door.y, door.floor);
    assert!(!world.enterable(doorway));
    assert_eq!(
        use_target(&mut owner, &mut admitted, &target).await?,
        UseDisposition::Committed
    );
    assert!(world.enterable(doorway));
    walk(
        &mut owner,
        &mut admitted,
        tile(door.x + 1, door.y, door.floor),
    )
    .await?;
    step(&mut owner, &mut admitted, West).await?;
    progress(true, &[key]).await?;
    for (name, expected) in [
        (helmet, &[helmet, key][..]),
        (sword, &[helmet, sword, key][..]),
    ] {
        let body = corpse(name)?;
        walk(
            &mut owner,
            &mut admitted,
            tile(body.cell.x, body.cell.y - 1, body.cell.floor),
        )
        .await?;
        let target =
            super::katana_quest_journey_fixtures::target(&world, body.bundle_placement_key);
        assert_eq!(
            use_target(&mut owner, &mut admitted, &target).await?,
            UseDisposition::Committed
        );
        progress(true, expected).await?;
    }
    let items = rewards(h, &admitted).await?;
    let actual: Vec<_> = items
        .iter()
        .map(|(claim, item, n, k, _)| (claim.as_str(), item.as_str(), *n, *k))
        .collect();
    assert_eq!(
        actual,
        [
            (helmet, "oteryn:item.tibia.i3367", 1, None),
            (sword, "oteryn:item.tibia.i3300", 1, None),
            (key, "oteryn:item.tibia.i2969", 1, Some(4603))
        ]
    );
    relog(h, &mut owner, &mut admitted).await?;
    assert_eq!(rewards(h, &admitted).await?, items);
    let replay =
        super::katana_quest_journey_fixtures::target(&world, corpse(sword)?.bundle_placement_key);
    assert_eq!(
        use_target(&mut owner, &mut admitted, &replay).await?,
        UseDisposition::NothingToUse
    );
    progress(true, &[helmet, sword, key]).await?;
    assert_eq!(rewards(h, &admitted).await?, items);
    walk(
        &mut owner,
        &mut admitted,
        tile(escape.position.0 + 1, escape.position.1, door.floor),
    )
    .await?;
    step(&mut owner, &mut admitted, West).await?;
    assert_at(
        &owner,
        &admitted,
        tile(escape.destination.0, escape.destination.1, door.floor),
    )
    .await?;
    Ok(())
}
