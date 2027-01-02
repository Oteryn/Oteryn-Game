//! Follow the committed Rookgaard axe placement through Al Dee's exchange and fresh admission.
use super::fixture::{Harness, debug, id, run};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
    UseCommand,
};
use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::item_view::{ItemKey, ItemViewContinuity, SessionItemView};
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::gameplay_transport::world_map::SessionMapView;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
    encode_item_move_intent_for,
};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Ok as TalkAccepted;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, South};
use std::{sync::Arc, time::Duration};

const QUEST: &str = "oteryn:quest.pick_quest";
const TRACK: &str = "oteryn:quest-progress/authored/pick-quest/stage";
const CLAIM: &str = "oteryn:quest-reward/pick-quest/exchange";
const NPC: &str = "oteryn:npc.al_dee";
const AXE: &str = "oteryn:item.tibia.i3462";
const PICK: &str = "oteryn:item.tibia.i3456";
// Crystal B3 axe at ordinal 2, and the committed Al Dee placement in Rookgaard.
const START: TilePos = TilePos {
    x: 32026,
    y: 32229,
    floor: -11,
};
const SOURCE: TilePos = TilePos {
    x: 32027,
    y: 32230,
    floor: -11,
};
const CONTACT: Position = Position {
    x: 32063,
    y: 32179,
    floor: -7,
};

#[test]
fn pick_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run("pick-quest", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "pick_quest_journey", false, false)
                .await?;
            eprintln!("POSTGRES_DATABASE_READY pick_quest_full_journey");
            let result = play(&h).await;
            h.cleanup().await?;
            result
        })
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED pick_quest_full_journey success={}",
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene};
    let world = native_scene(
        native,
        vec![
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z11-x125-y125.b3"
                )),
                region: (11, 125, 125),
                bounds: (32025, 32228, 32029, 32232),
                start: (START.x, START.y),
                expected: vec![ExpectedTile {
                    position: (SOURCE.x, SOURCE.y),
                    ids: vec![355, 2492, 3462],
                    counted_entry: None,
                }],
            },
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z07-x125-y125.b3"
                )),
                region: (7, 125, 125),
                bounds: (32060, 32178, 32064, 32181),
                start: (CONTACT.x, CONTACT.y),
                expected: vec![],
            },
        ],
        &[],
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);

    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&lowered)?.content;
    let index = log
        .active()
        .quests()
        .iter()
        .position(|quest| quest.key == QUEST);
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("journal bounds")?);
    owner.test_step_wait_receipts = Some(true);

    let mut a = deps.admitted;
    a.runtime_actor = Some(deps.actor);
    a.first_entry = FirstEntryOutcome::Positioned;
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 16, 18])
            .ok_or("Pick Quest capabilities")?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(a.game_session_id)
        .await?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            a.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    a.item_fence = Some(fence.item_fence());
    let source = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            source.operation(),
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
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &template,
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut a).await;
    owner.admit_quest_session(&a).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        a.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    assert_eq!(durable(h).await?, (None, false, 0, 0, 0));

    step(&mut owner, &mut a, South).await?;
    assert_eq!(
        durable(h).await?,
        (Some(1), false, 0, 0, 0),
        "stepping into the axe alcove opens Pick Quest"
    );
    let index = u32::try_from(index.ok_or("Pick Quest journal index")?)?;
    journal(
        &owner,
        &mut a,
        index,
        false,
        "Find the Small Axe in the Rookgaard caves.",
    )
    .await?;
    pickup(&owner, &a).await?;
    assert_eq!(durable(h).await?, (Some(2), false, 1, 0, 0));
    journal(
        &owner,
        &mut a,
        index,
        false,
        "Take the Small Axe to Al Dee and ask for a pick.",
    )
    .await?;

    // Use the real source tiles at both ends of the underground-to-town trip.
    // The fixture positions the actor near Al Dee, then approaches through normal STEP dispatch.
    owner
        .runtime
        .lock()
        .await
        .place_admitted_respawn(
            deps.actor,
            a.game_session_id,
            Some(MovementLocalPosition {
                x: 32060,
                y: 32179,
                floor: 7,
            }),
            |_| true,
        )
        .map_err(debug)?;
    step(&mut owner, &mut a, East).await?;
    let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let matching: Vec<_> = placements["records"]
        .as_array()
        .ok_or("committed NPC placements")?
        .iter()
        .map(|record| &record["declaration"])
        .filter(|placement| placement["npc"] == NPC)
        .map(|placement| &placement["cell"])
        .collect();
    assert_eq!(
        matching,
        [&serde_json::json!({
            "x": CONTACT.x, "y": CONTACT.y, "floor": -CONTACT.floor
        })]
    );
    let [npc] =
        super::classic_quests_fixtures::install_positions(&owner, &a, [NPC], [CONTACT]).await?;
    for (command, word) in [(100, "hi"), (101, "pick"), (102, "no"), (103, "small axe")] {
        super::classic_quests_fixtures::talk_expecting(
            &mut owner,
            &a,
            npc,
            command,
            word,
            TalkAccepted,
        )
        .await?;
    }
    assert_eq!(durable(h).await?, (Some(2), false, 1, 0, 0));
    super::classic_quests_fixtures::talk_expecting(&mut owner, &a, npc, 104, "yes", TalkAccepted)
        .await?;
    assert_eq!(durable(h).await?, (Some(3), true, 0, 1, 1));
    journal(
        &owner,
        &mut a,
        index,
        true,
        "Al Dee traded your Small Axe for a pick.",
    )
    .await?;

    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("clock")?;
    assert_eq!(
        owner.logout_session(a).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, a.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let next = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor fence")?;
    assert_eq!(
        next.character_lease_generation,
        fence.character_lease_generation + 1
    );
    let position = owner.read_admission_position(next).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, next));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(next.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: a.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..a
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_quest_session(&successor).await;
    deps.initialize_player(&owner, actor, session).await;
    owner
        .states
        .chat
        .admit(session, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    journal(
        &owner,
        &mut successor,
        index,
        true,
        "Al Dee traded your Small Axe for a pick.",
    )
    .await?;
    assert_eq!(durable(h).await?, (Some(3), true, 0, 1, 1));
    for (command, word, expected) in [
        (100, "hi", TalkAccepted),
        (101, "small axe", TalkAccepted),
        (102, "yes", TalkAccepted),
    ] {
        super::classic_quests_fixtures::talk_expecting(
            &mut owner, &successor, npc, command, word, expected,
        )
        .await?;
    }
    assert_eq!(durable(h).await?, (Some(3), true, 0, 1, 1));
    Ok(())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    direction: oteryn_protocol_oteryn::world_spatial::StepDirection,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result_paced,
        encode_step_intent,
    };
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    let id = a.continuity.next_command_id;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        a,
        id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_paced(&reply, true).map_err(debug)?,
        StepDisposition::Moved
    );
    Ok(())
}

async fn pickup(owner: &ComposedFreshAdmission<'_, '_, '_>, a: &AdmittedSession) -> TestResult {
    let actor = a.runtime_actor.ok_or("actor")?;
    let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    items
        .snapshot(
            owner
                .observe_character_inventory(actor, a.game_session_id)
                .await
                .ok_or("inventory")?,
            None,
        )
        .map_err(debug)?;
    owner
        .observe_world_map(actor, &mut SessionMapView::default(), &mut items)
        .await
        .ok_or("source map view")?
        .map_err(debug)?;
    let map = owner.bundle_map().ok_or("native map")?;
    let handle = items
        .table()
        .handle(&ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: crate::map::view::placement_key(SOURCE, 2).ok_or("axe placement")?,
            reset_epoch: owner.reset_epoch,
        })
        .ok_or("source Small Axe handle")?;
    let selection = ItemMoveSelection {
        equip_drop: false,
        container_tree: false,
        world_interaction: true,
        manual_sort: false,
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: handle,
            destination: ItemMoveDestination::MainBackpack,
        },
        selection,
    )
    .map_err(debug)?;
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("pickup fence")?;
    let command = UseCommand {
        game_session_id: a.game_session_id,
        command_id: 50,
        item_fence: Some(fence.item_fence()),
    };
    let result = item_move(
        owner, actor, command, &payload, selection, false, &mut items,
    )
    .await;
    assert!(
        matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "{result:?}"
    );
    Ok(())
}

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    index: u32,
    done: bool,
    text: &str,
) -> TestResult {
    let payload =
        encode_quest_log_query(&QuestLogQuery::Quest { quest_index: index }).map_err(debug)?;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
        encode_client_command,
    };
    let command = encode_client_command(
        a.continuity.connection_generation,
        &ClientCommandValue {
            command_id: a.continuity.next_command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use tokio::io::AsyncWriteExt;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let initial = *a;
    let serving = async {
        let end = serve_admitted(&mut server, initial, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let receiving = async {
        write_frame(&mut client, &command).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG
                    && let Some(QuestLogView::Line(line)) =
                        decode_quest_log(delta.payload).map_err(debug)?.view
                {
                    client.shutdown().await?;
                    return Ok::<_, Box<dyn std::error::Error>>(line);
                }
            }
        }
    };
    let (end, line) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, receiving),
    )
    .await?;
    let line = line?;
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("Pick Quest journal transport ended with {end:?}").into());
    };
    *a = next;
    assert_eq!(
        (line.quest_index, line.completed, line.missions.len()),
        (index, done, 1)
    );
    assert_eq!(
        (line.missions[0].text.as_str(), line.missions[0].done),
        (text, done)
    );
    Ok(())
}

async fn durable(h: &Harness) -> TestResult<(Option<i64>, bool, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2),
          EXISTS(SELECT 1 FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$3 AND completed_character_revision IS NOT NULL),
          (SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($4,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$5),
          (SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($4,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$6),
          (SELECT count(*) FROM game_quest_reward_sources s JOIN game_reward_claims c ON c.character_id=s.character_id AND c.claimed_transaction_id=s.mint_transaction_id WHERE s.character_id=encode($1,'hex')::uuid AND s.transition_key=$7)"
    ).bind(id(41).as_slice()).bind(TRACK).bind(QUEST).bind(id(42).as_slice()).bind(AXE).bind(PICK).bind(CLAIM).fetch_one(&h.pool).await?)
}
