//! The Zalamon trial through the production prison, NPC and World USE callers.

use super::fixture::{Harness, debug, id, run};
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
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::quest_log::{
    CAPABILITY_QUEST_LOG_V1, COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView,
    decode_quest_log, encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

const TRIAL: &str = "oteryn:quest-reward/l2-zalamon-accept";
const CHILDREN: &str = "oteryn:quest.children_of_the_revolution_quest";
const FRONTIER: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/";
const REVOLUTION: &str = "oteryn:quest-progress/quest/u8_54/children_of_the_revolution/";
const ZTISS: &str = "oteryn:npc.ztiss";
const ZALAMON: &str = "oteryn:npc.zalamon";

#[test]
fn children_of_the_revolution_earns_mission_eight_reports_map_and_investigates_temple() -> TestResult
{
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    assert!(!admin.is_empty(), "PostgreSQL admin route is empty");
    super::kill_reward_e2e_fixtures::scenario_thread::run("children-trial-prerequisite", || {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "children_trial", true, false).await?;
            let result = exercise_trial(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise_trial(h: &Harness) -> TestResult {
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&loaded)?;
    let quest_index = u32::try_from(
        journal
            .content
            .active()
            .quests()
            .iter()
            .position(|quest| quest.key == CHILDREN)
            .ok_or("Children quest journal identity")?,
    )?;
    assert!(
        catalogue.transition(TRIAL).is_some(),
        "embedded Zalamon trial"
    );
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
    let start = TilePos {
        x: 33353,
        y: 31410,
        floor: -8,
    };
    let world = super::questpc8_native_slice::world(
        active.native_gameplay().ok_or("native content")?,
        &[
            (33349, 31406, 33357, 31414, -8),
            (33163, 31227, 33174, 31252, -11),
            (33278, 31217, 33284, 31223, -7),
            (33174, 31190, 33180, 31196, -7),
        ],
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
                floor: 8,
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
        (i32::from(start.x), i32::from(start.y), 8),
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
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&bundle_room), Some(&bundle_room));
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
        [ZALAMON, ZTISS],
        [
            Position {
                x: 33354,
                y: 31410,
                floor: -8,
            },
            Position {
                x: 33170,
                y: 31231,
                floor: -11,
            },
        ],
    )
    .await?;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 11, 13, CAPABILITY_QUEST_LOG_V1],
    )?;

    prepare_inventory(&owner, &mut admitted, h).await?;
    deps.initialize(&owner).await;
    deps.bind_current_lease(&owner).await?;
    let before = quantity(h, 637).await?;
    let first = admitted.continuity.next_command_id;
    super::grizzly_npc_fixtures::wire::talk_refused(
        &mut owner,
        &mut admitted,
        zalamon,
        &[(first, "hi"), (first + 1, "mission")],
    )
    .await?;
    assert_eq!(quantity(h, 637).await?, before);
    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_tracks
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(CHILDREN)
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
    // The seeded rows carry revision 2, so the next commit must write a later one.
    sqlx::query(
        "UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
    )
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
    arrive(&owner, &admitted, at(33165, 31250, -11)).await?;
    use_object(&mut owner, &mut admitted, at(33165, 31249, -11), 1).await?;
    assert_eq!(progress(h, FRONTIER, "mission07/hidden_note").await?, 1);
    assert_eq!(quantity(h, 8747).await?, 1);
    assert_eq!(progress(h, FRONTIER, "mission08").await?, 1);

    arrive(&owner, &admitted, at(33169, 31249, -11)).await?;
    use_object(&mut owner, &mut admitted, at(33170, 31248, -11), 2).await?;
    assert_eq!(progress(h, FRONTIER, "questline").await?, 23);
    assert_eq!(quantity(h, 8747).await?, 1);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(Position {
            x: 33170,
            y: 31247,
            floor: -11
        }),
        "the secret door sends the character through to Ztiss",
    );

    arrive(&owner, &admitted, at(33170, 31230, -11)).await?;
    let ztiss_deal = oteryn_gameplay_quests::quest::reward_callbacks::load_for(catalogue)?
        .into_iter()
        .find(|callback| callback.key == "oteryn:quest-reward/new-frontier/offer-accepted")
        .ok_or("generated Ztiss reward input")?;
    let (disposition, _, _) = super::qengine_rewards_fixtures::wire_conversation(
        &mut owner,
        &mut admitted,
        ztiss,
        &ztiss_deal,
        false,
        vec!["hi", "guezt", "offer", "work", "yes", "yes"],
    )
    .await?;
    assert_eq!(disposition, NpcIntentDisposition::Ok);
    assert_eq!(progress(h, FRONTIER, "questline").await?, 24);
    assert_eq!(progress(h, FRONTIER, "mission08").await?, 2);
    assert_eq!(quantity(h, 8747).await?, 1);

    arrive(&owner, &admitted, at(33169, 31249, -11)).await?;
    use_object(&mut owner, &mut admitted, at(33170, 31248, -11), 2).await?;
    assert_eq!(progress(h, FRONTIER, "questline").await?, 24);
    assert_eq!(quantity(h, 8747).await?, 1);

    arrive(&owner, &admitted, start).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "mission", "yes", "yes"],
    )
    .await?;
    assert_eq!(progress(h, REVOLUTION, "mission00").await?, 1);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 1);
    assert_eq!(quantity(h, 637).await?, before);

    arrive(&owner, &admitted, at(33281, 31220, -7)).await?;
    use_object(&mut owner, &mut admitted, at(33281, 31219, -7), 1).await?;
    assert_eq!(progress(h, REVOLUTION, "mission00").await?, 1);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 2);
    assert_eq!(quantity(h, 637).await?, before + 1);

    arrive(&owner, &admitted, start).await?;
    talk(
        &mut owner,
        &mut admitted,
        zalamon,
        ["hi", "mission", "yes", "yes"],
    )
    .await?;
    assert_eq!(progress(h, REVOLUTION, "mission00").await?, 2);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 3);
    assert_eq!(quantity(h, 637).await?, before);

    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission", "yes"]).await?;
    assert_eq!(progress(h, REVOLUTION, "mission01").await?, 1);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 4);
    assert_eq!(quantity(h, 637).await?, before);

    arrive(&owner, &admitted, at(33176, 31193, -7)).await?;
    super::desert_earned_route_fixtures::step(
        &mut owner,
        &mut admitted,
        oteryn_protocol_oteryn::world_spatial::StepDirection::East,
    )
    .await?;
    assert_eq!(progress(h, REVOLUTION, "mission01").await?, 2);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 5);
    assert_eq!(quantity(h, 637).await?, before);

    arrive(&owner, &admitted, start).await?;
    talk(&mut owner, &mut admitted, zalamon, ["hi", "mission"]).await?;
    assert_eq!(progress(h, REVOLUTION, "mission01").await?, 3);
    assert_eq!(progress(h, REVOLUTION, "questline").await?, 6);
    assert_eq!(quantity(h, 637).await?, before);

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
    let target = super::questpc8_authored_programmes_fixtures::object_target(owner, at, ordinal)?;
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
