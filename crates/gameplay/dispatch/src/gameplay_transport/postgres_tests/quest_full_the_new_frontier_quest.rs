//! Two independent slices. The settlement fixture prepares level 300, Premium,
//! starter gear, distant travel and two polishers. The prison fixture starts a
//! fresh Premium character at the first tome because the Curos trial is unavailable.
use super::fixture::{Harness, debug, id, run};
use super::questpc8_authored_programmes_fixtures::object_target;
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;
use std::time::Instant;

const NAME: &str = "frontier_prison";
#[test]
fn settlement_and_prison_slices() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    assert!(!admin.is_empty(), "PostgreSQL admin route is empty");
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            use super::new_frontier_journey_fixtures as settlement;
            super::quest_world_callbacks_fixtures::scenario(
                settlement::NAME,
                settlement::start(),
                false,
            )?;
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn exercise(h: &Harness) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load_for(catalogue)?;

    let dialogue = |name: &str| {
        rewards
            .iter()
            .find(|c| c.key == format!("oteryn:quest-reward/new-frontier/{name}"))
            .ok_or("missing Frontier dialogue")
    };
    let ztiss_deal = dialogue("offer-accepted")?;
    let permission = dialogue("arena-permission")?;
    let prefix = permission.storage[0]
        .track
        .strip_suffix("questline")
        .ok_or("questline")?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active content")?;
    let callbacks = world_callbacks::load()?;
    let site = |name: &str| -> TestResult<TilePos> {
        let pos = callbacks
            .iter()
            .find(|c| c.key == format!("oteryn:quest-callback/{name}"))
            .and_then(|c| c.selector.position)
            .ok_or_else(|| format!("missing {name}"))?;
        Ok(at(pos.x, pos.y, pos.floor))
    };
    let first_tome = site("l2-tome-frontier-1")?;
    let second_tome = site("l2-tome-frontier-2")?;
    let note = site("new-frontier-prison-hidden-note")?;
    let door = site("new-frontier-prison-secret-door")?;

    let exit = site("new-frontier-prison-exit")?;
    let destination = callbacks
        .iter()
        .find(|c| c.key.ends_with("/new-frontier-prison-exit"))
        .and_then(|c| c.teleport)
        .ok_or("escape destination")?;
    let npc = |key: &str| -> TestResult<Position> {
        let placement = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
        let cell = &placement["cell"];
        let part = |name: &str| cell[name].as_i64().ok_or("published coordinate");
        Ok(Position {
            x: u16::try_from(part("x")?)?,
            y: u16::try_from(part("y")?)?,
            floor: i8::try_from(-part("floor")?)?,
        })
    };

    let prison = npc(&ztiss_deal.npc)?;
    let arena = npc(&permission.npc)?;
    let prisoner = at(prison.x, prison.y - 1, prison.floor);
    let competitor = at(arena.x, arena.y + 1, arena.floor);
    let start = at(first_tome.x - 1, first_tome.y, first_tome.floor);
    let landing = at(destination.x, destination.y, destination.floor);
    let patches = [
        first_tome,
        note,
        prisoner,
        competitor,
        door,
        exit,
        landing,
        second_tome,
    ]
    .map(|p| (p.x - 1, p.y - 1, p.x + 1, p.y + 1, p.floor));
    let world = super::questpc8_native_slice::world_with_production_items(
        active.native_gameplay().ok_or("native content")?,
        &patches,
        &[],
        start,
    )?;
    let room = pin.qualified_room().clone();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let map = world.map_revision_digest();
    let bundle_room = room
        .bundle_view(
            cells.clone(),
            frame,
            map,
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: i16::from(-start.floor),
            },
        )
        .ok_or("qualified Frontier room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        frame,
        map,
        (
            i32::from(start.x),
            i32::from(start.y),
            i16::from(-start.floor),
        ),
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        3,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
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
    owner.active_generation = Some(active);
    owner.quest_catalogue = Some(Arc::new(catalogue.clone()));
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
            .ok_or("quest journal bounds")?,
    );
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&bundle_room));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    // The live loop refuses a session without a positioned first entry.
    admitted.first_entry = super::FirstEntryOutcome::Positioned;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    let [chrak, ztiss] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [permission.npc.as_str(), ztiss_deal.npc.as_str()],
        [arena, prison],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 12, 13, 15, 18, CAPABILITY_QUEST_LOG_V1],
    )?;

    prepare_inventory(&owner, &mut admitted, h).await?;
    deps.initialize(&owner).await;
    deps.bind_current_lease(&owner).await?;

    assert_eq!(progress(h, prefix, "questline").await?, 0);
    assert_eq!(quantity(h, 10217).await?, 0);
    use_object(&mut owner, &mut admitted, first_tome, 1).await?;
    assert_eq!(quantity(h, 10217).await?, 1);
    arrive(&owner, &admitted, south(note)).await?;
    let target = object_target(&owner, note, 1)?;
    use_object(&mut owner, &mut admitted, note, 1).await?;
    let command = admitted.continuity.next_command_id;
    assert_ne!(
        super::desert_earned_route_fixtures::use_id(&mut owner, &mut admitted, command, &target)
            .await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(h, prefix, "mission07/hidden_note").await?, 1);
    assert_eq!(quantity(h, 8747).await?, 1);
    assert_eq!(progress(h, prefix, "mission08").await?, 0);

    arrive(&owner, &admitted, at(door.x - 1, door.y + 1, door.floor)).await?;
    use_object(&mut owner, &mut admitted, door, 2).await?;
    assert_eq!(progress(h, prefix, "questline").await?, 23);
    assert_eq!(quantity(h, 8747).await?, 1);
    arrive(&owner, &admitted, prisoner).await?;
    let (disposition, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        &mut owner,
        &mut admitted,
        ztiss,
        ztiss_deal,
        false,
        vec!["hi", "guezt", "offer", "work", "yes", "yes"],
    )
    .await?;
    assert_eq!(disposition, NpcIntentDisposition::Ok);
    assert_eq!(progress(h, prefix, "questline").await?, 24);
    assert_eq!(progress(h, prefix, "mission08").await?, 2);
    assert_eq!(quantity(h, 8747).await?, 1);

    arrive(&owner, &admitted, south(exit)).await?;
    let command = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::step(
        &mut owner,
        &mut admitted,
        command,
        StepDirection::North,
    )
    .await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("player")?)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(destination)
    );
    assert_eq!(progress(h, prefix, "questline").await?, 24);
    arrive(&owner, &admitted, south(second_tome)).await?;
    use_object(&mut owner, &mut admitted, second_tome, 2).await?;
    assert_eq!(quantity(h, 10217).await?, 2);
    arrive(&owner, &admitted, competitor).await?;
    let (disposition, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        &mut owner,
        &mut admitted,
        chrak,
        permission,
        false,
        vec!["hi", "battle", "yes"],
    )
    .await?;
    assert_eq!(disposition, NpcIntentDisposition::Ok);
    assert_eq!(progress(h, prefix, "questline").await?, 25);
    assert_eq!(progress(h, prefix, "mission09/arena_door").await?, 1);
    assert_eq!(progress(h, prefix, "mission09_1").await?, 1);
    Ok(())
}
async fn prepare_inventory(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native content")?;
    let server = native.source_digest();
    let (client, frame) = {
        let runtime = owner.runtime.lock().await;
        (
            runtime.content_pin().client_artifact_digest(),
            runtime.content_pin().frame_binding_digest(),
        )
    };
    sqlx::query(
        "INSERT INTO game_control_scope_grants
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "SELECT game_content_record_activation(encode($1,'hex')::uuid,
         encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)",
    )
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .bind(server.as_slice())
    .bind(client.as_slice())
    .bind(frame.as_slice())
    .execute(&h.pool)
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "character fence")?
        .ok_or("current session")?
        .item_fence();
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            owner.character,
            owner.holder,
            &fence,
            server,
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let template = crate::durability::starter_grant::StarterTemplate {
        definition: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..crate::durability::starter_grant::StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            owner.character,
            owner.holder,
            &fence,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    admitted.item_fence = Some(fence);
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        owner,
        admitted.game_session_id,
    )
    .await?;
    owner.admit_progression_session(admitted).await;
    Ok(())
}

const fn at(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

async fn use_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: TilePos,
    ordinal: u8,
) -> TestResult {
    let target = object_target(owner, at, ordinal)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        super::desert_earned_route_fixtures::use_id(owner, admitted, command, &target).await?,
        UseDisposition::Committed,
        "{at:?}"
    );
    Ok(())
}

async fn progress(h: &Harness, prefix: &str, track: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),0)",
    )
    .bind(id(41).as_slice())
    .bind(format!("{prefix}{track}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn quantity(h: &Harness, item: u32) -> TestResult<i64> {
    super::questpc7_outfit_items_fixtures::quantity(h, item).await
}

fn south(p: TilePos) -> TilePos {
    at(p.x, p.y + 1, p.floor)
}
