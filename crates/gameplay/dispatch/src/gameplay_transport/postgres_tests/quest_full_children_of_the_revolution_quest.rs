//! Earn the Frontier prerequisite and play through Zalamon's last accessible report.
//! Only Premium, ordinary equipment, a sword and travel between sites are prepared.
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
use oteryn_gameplay_quests::quest::world_callbacks::{self, Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView,
    decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;
use std::time::Instant;

const TRIAL: &str = "oteryn:quest-reward/l2-zalamon-accept";
const FRONTIER: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/";
const REVOLUTION: &str = "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/";
const SWORD: &str = "oteryn:item.tibia.i3264";
const NAME: &str = "children_revolution";

#[test]
fn children_through_waystones() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    assert!(!admin.is_empty(), "PostgreSQL admin route is empty");
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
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
    let trial = rewards
        .iter()
        .find(|c| c.key == TRIAL)
        .ok_or("Zalamon trial")?;
    let ztiss_deal = rewards
        .iter()
        .find(|c| c.key == "oteryn:quest-reward/new-frontier/offer-accepted")
        .ok_or("Ztiss deal")?;
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    let quest_index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == trial.quest)
            .ok_or("Children quest journal identity")?,
    )?;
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
    let note = site("new-frontier-prison-hidden-note")?;
    let door = site("new-frontier-prison-secret-door")?;
    let map_site = site("children-tactical-map")?;
    let temple = site("children-temple")?;
    let tome = site("l2-tome-children-1")?;
    let poison = site("children-poison-chest")?;
    let symbols = site("children-waystones-symbols")?;
    let lever = site("qn1-children-lever-0/ordinary")?;
    let shelf = super::quest_catalogue_chests_fixtures::cases_including(|key| {
        key.ends_with("children_of_the_revolution.flask_of_extra_greasy_oil")
    })?
    .into_iter()
    .find(|row| {
        row.claim
            .ends_with("children_of_the_revolution.flask_of_extra_greasy_oil")
    })
    .ok_or("oil shelf")?
    .position;
    let shelf = at(shelf.0, shelf.1, shelf.2);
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
    let home = npc(&trial.npc)?;
    let prison = npc(&ztiss_deal.npc)?;
    let start = at(home.x - 1, home.y, home.floor);
    let prisoner = at(prison.x, prison.y - 1, prison.floor);
    // Action selectors have no position in JSON. Use the actual tagged B3 tiles
    // (8009, 8010, 8011, 8012) and let dispatch match their native stacks.
    let food = at(33229, 31157, -7);
    let weapons = at(33228, 31151, -8);
    let barracks = at(33257, 31174, -7);
    let water = at(33291, 31126, -5);
    let mut patches = [
        start, prisoner, note, map_site, temple, food, weapons, barracks, tome, poison, water,
        shelf,
    ]
    .map(|p| (p.x - 2, p.y - 2, p.x + 2, p.y + 2, p.floor))
    .to_vec();
    patches.push((door.x - 1, door.y - 1, door.x + 1, door.y + 1, door.floor));
    patches.push((
        lever.x - 1,
        lever.y - 1,
        symbols.x + 1,
        lever.y + 5,
        lever.floor,
    ));
    let world = super::questpc8_native_slice::world_with_production_items(
        active.native_gameplay().ok_or("native content")?,
        &patches,
        &[3145, 9126, 9933, 9934, 9937, 9938],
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
        .ok_or("qualified Zalamon room")?;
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
    let [zalamon, ztiss] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [trial.npc.as_str(), ztiss_deal.npc.as_str()],
        [home, prison],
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
    assert_eq!(quantity(h, 637).await?, 0);
    let first = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        &mut owner,
        &mut admitted,
        zalamon,
        &[(first, "hi"), (first + 1, "mission")],
    )
    .await?;
    assert_eq!(quantity(h, 637).await?, 0);
    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(&trial.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        rows, 0,
        "refusing the trial leaves all six missions unopened"
    );
    // The prison is a fixture arrival with the stages its trap writes. The note, secret door and
    // Ztiss deal each go through their production map or NPC command and write their own state.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // A quest row names a committed revision; the fresh root starts below the first one.
    sqlx::query("UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1")
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    for (suffix, value) in [("questline", 22_i64), ("mission08", 1)] {
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,GREATEST(character_revision,2) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice())
            .bind(format!("{FRONTIER}{suffix}"))
            .bind("oteryn:quest.the_new_frontier_quest")
            .bind(value)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    arrive(&owner, &admitted, south(note)).await?;
    use_object(&mut owner, &mut admitted, note, 1).await?;
    assert_eq!(progress(h, FRONTIER, "mission07/hidden_note").await?, 1);
    assert_eq!(quantity(h, 8747).await?, 1);
    assert_eq!(progress(h, FRONTIER, "mission08").await?, 1);

    arrive(&owner, &admitted, at(door.x - 1, door.y + 1, door.floor)).await?;
    use_object(&mut owner, &mut admitted, door, 2).await?;
    assert_eq!(progress(h, FRONTIER, "questline").await?, 23);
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
    assert_eq!(progress(h, FRONTIER, "questline").await?, 24);
    assert_eq!(progress(h, FRONTIER, "mission08").await?, 2);
    assert_eq!(quantity(h, 8747).await?, 1);

    arrive(&owner, &admitted, start).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "mission", "yes", "yes"],
    )
    .await?;
    stage(h, 1, "mission00", 1).await?;
    assert_eq!(quantity(h, 637).await?, 0);

    arrive(&owner, &admitted, south(map_site)).await?;
    use_object(&mut owner, &mut admitted, map_site, 1).await?;
    stage(h, 2, "mission00", 1).await?;
    assert_eq!(quantity(h, 637).await?, 1);

    arrive(&owner, &admitted, start).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "mission", "yes", "yes"],
    )
    .await?;
    stage(h, 3, "mission00", 2).await?;
    assert_eq!(quantity(h, 637).await?, 0);

    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission", "yes"]).await?;
    stage(h, 4, "mission01", 1).await?;
    assert_eq!(quantity(h, 637).await?, 0);

    enter(&mut owner, &mut admitted, temple, StepDirection::East).await?;
    stage(h, 5, "mission01", 2).await?;
    assert_eq!(quantity(h, 637).await?, 0);

    arrive(&owner, &admitted, start).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission"]).await?;
    stage(h, 6, "mission01", 3).await?;
    assert_eq!(quantity(h, 637).await?, 0);

    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission", "yes"]).await?;
    stage(h, 7, "mission02", 1).await?;
    enter(&mut owner, &mut admitted, food, StepDirection::South).await?;
    stage(h, 7, "mission02", 2).await?;
    assert_eq!(progress(h, REVOLUTION, "spy_building_01").await?, 1);

    // The weapons trigger is under the wooden bars. Missed swings commit too.
    let stand = at(weapons.x, weapons.y - 1, weapons.floor);
    arrive(&owner, &admitted, stand).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("session")?
        .item_fence();
    super::quest_world_callbacks_fixtures::input_item(
        &owner,
        fence,
        &Offering {
            position: Position {
                x: stand.x,
                y: stand.y,
                floor: stand.floor,
            },
            item: SWORD.into(),
            count: 1,
        },
        1,
        true,
    )
    .await?;
    let bars = object_target(&owner, weapons, 2)?;
    for _ in 0..80 {
        use_with(&mut owner, &mut admitted, SWORD, weapons, 2).await?;
        if object_target(&owner, weapons, 2)?.expected_revision != bars.expected_revision {
            break;
        }
    }
    assert_ne!(
        object_target(&owner, weapons, 2)?.expected_revision,
        bars.expected_revision
    );
    super::desert_earned_route_fixtures::step(&mut owner, &mut admitted, StepDirection::South)
        .await?;
    stage(h, 7, "mission02", 3).await?;
    assert_eq!(progress(h, REVOLUTION, "spy_building_02").await?, 1);
    enter(&mut owner, &mut admitted, barracks, StepDirection::South).await?;
    stage(h, 7, "mission02", 4).await?;
    assert_eq!(progress(h, REVOLUTION, "spy_building_03").await?, 1);

    // The tile south of this chest is solid wall 10148; the floor to its west is open.
    arrive(&owner, &admitted, at(tome.x - 1, tome.y, tome.floor)).await?;
    assert_eq!(quantity(h, 10217).await?, 0);
    use_object(&mut owner, &mut admitted, tome, 1).await?;
    assert_eq!(quantity(h, 10217).await?, 1);
    let replay = object_target(&owner, tome, 1)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        super::desert_earned_route_fixtures::use_id(&mut owner, &mut admitted, command, &replay)
            .await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, 10217).await?, 1);
    arrive(&owner, &admitted, start).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission"]).await?;
    stage(h, 8, "mission02", 5).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "mission", "yes", "yes"],
    )
    .await?;
    stage(h, 9, "mission03", 1).await?;
    arrive(&owner, &admitted, south(poison)).await?;
    use_object(&mut owner, &mut admitted, poison, 1).await?;
    stage(h, 10, "mission03", 1).await?;
    assert_eq!(quantity(h, 10183).await?, 1);
    arrive(&owner, &admitted, south(water)).await?;
    use_with(
        &mut owner,
        &mut admitted,
        "oteryn:item.tibia.i10183",
        water,
        1,
    )
    .await?;
    stage(h, 11, "mission03", 2).await?;
    assert_eq!(quantity(h, 10183).await?, 0);
    arrive(&owner, &admitted, start).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission"]).await?;
    stage(h, 12, "mission03", 3).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission", "yes"]).await?;
    stage(h, 13, "mission04", 1).await?;
    enter(&mut owner, &mut admitted, symbols, StepDirection::South).await?;
    stage(h, 13, "mission04", 2).await?;
    assert_eq!(progress(h, REVOLUTION, "strange_symbols").await?, 1);
    arrive(&owner, &admitted, start).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "strange symbols", "yes"],
    )
    .await?;
    stage(h, 13, "mission04", 3).await?;
    assert_eq!(progress(h, REVOLUTION, "strange_symbols").await?, 2);
    arrive(&owner, &admitted, south(shelf)).await?;
    use_object(&mut owner, &mut admitted, shelf, 2).await?;
    assert_eq!(quantity(h, 10189).await?, 1);
    // Switches three and five toggle cells 3+4 and 1+3, leaving 1+4 changed.
    let third = site("qn1-children-lever-2/ordinary")?;
    let fifth = site("qn1-children-lever-4/ordinary")?;
    arrive(&owner, &admitted, at(third.x + 1, third.y, third.floor)).await?;
    use_with(
        &mut owner,
        &mut admitted,
        "oteryn:item.tibia.i10189",
        third,
        1,
    )
    .await?;
    assert_eq!(quantity(h, 10189).await?, 0);
    stage(h, 14, "mission04", 4).await?;
    use_object(&mut owner, &mut admitted, third, 1).await?;
    stage(h, 14, "mission04", 4).await?;
    super::desert_earned_route_fixtures::step(&mut owner, &mut admitted, StepDirection::South)
        .await?;
    use_object(&mut owner, &mut admitted, fifth, 1).await?;
    stage(h, 17, "mission04", 5).await?;
    arrive(&owner, &admitted, start).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission", "yes"]).await?;
    stage(h, 18, "mission04", 6).await?;
    assert_eq!(quantity(h, 10217).await?, 2);
    // No live topic 13. A fresh mission request cannot repeat the Tome
    // or unlock the Great Gate while Phantom Army is held.
    let first = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        &mut owner,
        &mut admitted,
        zalamon,
        &[(first, "hi"), (first + 1, "mission")],
    )
    .await?;
    stage(h, 18, "mission04", 6).await?;
    assert_eq!(quantity(h, 10217).await?, 2);
    assert_eq!(quantity(h, 10199).await?, 0);
    assert_eq!(progress(h, REVOLUTION, "teleport_access").await?, 0);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let command = admitted.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        &owner,
        &mut admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let journal = decode_quest_log(&reply).map_err(debug)?;
    assert!(matches!(journal.view, Some(QuestLogView::List(ref entries))
        if entries.iter().any(|row| row.quest_index == quest_index && !row.completed)));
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

async fn talk<const N: usize>(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    words: [&str; N],
) -> TestResult {
    let first = admitted.continuity.next_command_id;
    let commands = words
        .into_iter()
        .enumerate()
        .map(|(offset, word)| Ok((first + u64::try_from(offset)?, word)))
        .collect::<TestResult<Vec<_>>>()?;
    super::grizzly_npc_fixtures::wire::talk(owner, admitted, npc, &commands).await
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

async fn stage(h: &Harness, line: i64, mission: &str, value: i64) -> TestResult {
    assert_eq!(
        progress(h, REVOLUTION, "questline").await?,
        line,
        "{mission}"
    );
    assert_eq!(
        progress(h, REVOLUTION, mission).await?,
        value,
        "{mission} at {line}"
    );
    Ok(())
}

fn south(p: TilePos) -> TilePos {
    at(p.x, p.y + 1, p.floor)
}

async fn enter(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    p: TilePos,
    direction: StepDirection,
) -> TestResult {
    let stand = match direction {
        StepDirection::East => at(p.x - 1, p.y, p.floor),
        StepDirection::South => at(p.x, p.y - 1, p.floor),
        _ => return Err("unexpected approach".into()),
    };
    arrive(owner, admitted, stand).await?;
    super::desert_earned_route_fixtures::step(owner, admitted, direction).await
}

async fn use_with(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
    pos: TilePos,
    ordinal: u8,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let reference = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
        .ok_or("tool")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(object_target(owner, pos, ordinal)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let (next, result, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed, "{item} on {pos:?}");
    Ok(())
}
