//! Follow Crystal's pick entrance and the shipped Thais sewer geometry.
use std::{sync::Arc, time::Duration};

use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::input_item;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::{QuestLogContent, loader::load_embedded_quest_log},
    world_callbacks::{Offering, Position},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
    encode_client_command,
    logout::LogoutResult,
    quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    },
    world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
        encode_item_use_intent,
    },
    world_spatial::StepDirection::{East, North, South},
};

const QUEST: &str = "oteryn:quest.battle_axe_quest";
const CLAIM: &str = "oteryn:reward-claim.kv.battleaxe";
const TRACK: &str = "oteryn:quest-progress/kv/battleaxe/claimed";
const PICK: &str = "oteryn:item.tibia.i3456";
// Crystal's TilePickAction[101], data-global/startup/tables/tile_pick.lua.
const HOLE: TilePos = TilePos {
    x: 32302,
    y: 32257,
    floor: -8,
};
const START: TilePos = TilePos { y: 32255, ..HOLE };

#[test]
fn battle_axe_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |_| {
        let h =
            Harness::create_with_admission_seed(admin, "battle_axe_journey", false, false).await?;
        let result = journey(&h).await;
        h.cleanup().await?;
        result?;
        eprintln!("POSTGRES_CASE_COMPLETED battle_axe_full_journey");
        Ok(())
    })
}

async fn journey(h: &Harness) -> TestResult {
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&source)?.content;
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compiled_regions(
        TilePos {
            x: 32300,
            y: 32253,
            floor: -9,
        },
        TilePos {
            x: 32308,
            y: 32260,
            floor: -8,
        },
        START,
        native,
    )?;
    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|_| true,
    )?;
    let claim = claims
        .served
        .iter()
        .find(|claim| claim.key.as_str() == CLAIM)
        .ok_or("shipped Battle Axe pile of bones")?;
    let [placement] = claim.placements.as_slice() else {
        return Err("expected exactly one Battle Axe placement".into());
    };
    let [reward] = placement.placement.items.as_slice() else {
        return Err("expected exactly one Battle Axe reward".into());
    };
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        server_digest,
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(START.x),
            i32::from(START.y),
            -i16::from(START.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut admitted = deps.admitted;
    let sessions = FreshAdmissionStore::from_root(h.root.clone());
    let current = sessions.current_session(admitted.game_session_id).await?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation_before_logout = current.current_character_lease().generation();
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("entry fence")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            server_digest,
            request.operation(),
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
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;

    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(log.clone()).ok_or("quest log bounds")?);
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    let quest_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "entry quest fence")?
        .ok_or("entry session")?;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        quest_fence
    ));
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;

    let journal_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|entry| entry.key == QUEST)
            .ok_or("Battle Axe journal index")?,
    )?;
    let reward_key = reward.item.key().as_str();
    let reward_count = i64::from(reward.count);
    let hole = placement_key(HOLE, 0).ok_or("pick target")?;
    let bone_pile = placement.bundle_placement_key;
    let pick = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", PICK, "definition-r1"))
        .ok_or("native pick")?;
    input_item(
        &owner,
        fence,
        &Offering {
            position: Position {
                x: START.x,
                y: START.y,
                floor: START.floor,
            },
            item: PICK.into(),
            count: 1,
        },
        1,
        true,
    )
    .await?;
    snapshot(h, &owner, &admitted, (&log, journal_index), reward_key, 0).await?;

    let step = super::desert_earned_route_fixtures::step;
    step(&mut owner, &mut admitted, South).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let dig = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(pick),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Object(target(&owner, hole)?)),
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        &owner,
        admitted,
        admitted.continuity.next_command_id,
        &dig,
        Some(pick),
    )
    .await?;
    admitted = next;
    assert_eq!(
        disposition,
        UseDisposition::Committed,
        "the carried pick must open the real Crystal sewer entrance",
    );
    snapshot(h, &owner, &admitted, (&log, journal_index), reward_key, 0).await?;
    step(&mut owner, &mut admitted, South).await?;
    assert_eq!(
        super::full_world_support::position(&owner, deps.actor).await?,
        MovementLocalPosition {
            x: i32::from(HOLE.x),
            y: i32::from(HOLE.y),
            floor: 9
        }
    );
    // The west wall and stalagmites divide this floor. Approach the pile from the east.
    for direction in [South, East, East, East, North, East, North, North, North] {
        step(&mut owner, &mut admitted, direction).await?;
    }
    snapshot(h, &owner, &admitted, (&log, journal_index), reward_key, 0).await?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Explorer", owner.owner_now());
    let chest = target(&owner, bone_pile)?;
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &chest).await?,
        UseDisposition::Committed
    );
    snapshot(
        h,
        &owner,
        &admitted,
        (&log, journal_index),
        reward_key,
        reward_count,
    )
    .await?;

    let found = owner.states.chat.drain(admitted.game_session_id);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(120))
        .ok_or("owner clock")?;
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, admitted.game_session_id);
    let successor = sessions.current_session(session).await?;
    assert_eq!(
        successor.current_character_lease().generation(),
        generation_before_logout + 1
    );
    let successor_fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    assert_eq!(successor_fence.character_id, quest_fence.character_id);
    let position = owner
        .read_admission_position(successor_fence)
        .await
        .map_err(|()| "saved position")?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, successor.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &position, successor_fence));
    admitted = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: successor
                .current_transport()
                .ok_or("successor controller")?,
            account_id: id(40),
        }),
        item_fence: Some(successor_fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: successor.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..admitted
    };
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize_player(&owner, actor, session).await;
    snapshot(
        h,
        &owner,
        &admitted,
        (&log, journal_index),
        reward_key,
        reward_count,
    )
    .await?;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Explorer", owner.owner_now());
    let chest = target(&owner, bone_pile)?;
    assert_eq!(
        super::annihilator_route_fixtures::use_target(&mut owner, &mut admitted, &chest).await?,
        UseDisposition::NothingToUse,
        "consumed once-only claim",
    );
    snapshot(
        h,
        &owner,
        &admitted,
        (&log, journal_index),
        reward_key,
        reward_count,
    )
    .await?;
    assert_eq!(
        [found, owner.states.chat.drain(session)],
        [
            "You have found a battle axe.",
            "The pile of bones is empty."
        ]
        .map(
            |text| vec![oteryn_protocol_oteryn::chat::ChatLine::Private {
                speaker_name: "Game".into(),
                text: text.into()
            }]
        )
    );
    assert_completed_log_line(&owner, &admitted, journal_index).await
}

fn target(owner: &ComposedFreshAdmission<'_, '_, '_>, key: u64) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("sewer world map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn snapshot(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    (log, journal_index): (&QuestLogContent, u32),
    reward_key: &str,
    count: i64,
) -> TestResult {
    let complete = count > 0;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "current quest fence")?
        .ok_or("active session")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(TRACK).copied(), complete.then_some(1));
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        complete
    );
    let inventory: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id = encode($1,'hex')::uuid ORDER BY i.definition_production_key",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    let mut expected = vec![(PICK.to_owned(), 1)];
    if complete {
        expected.push((reward_key.to_owned(), count));
        expected.sort_unstable();
    }
    assert_eq!(inventory, expected);
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id = encode($1,'hex')::uuid",
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    assert_eq!(
        claims,
        if complete {
            vec![CLAIM.to_owned()]
        } else {
            vec![]
        }
    );

    let QuestLogObservation::Changed(observation) = owner
        .quest_log_observation(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            None,
        )
        .await
    else {
        return Err("live quest log copy".into());
    };
    assert_eq!(
        log.line(&*observation.copy, journal_index)
            .map(|line| line.completed),
        complete.then_some(true),
    );
    Ok(())
}

async fn assert_completed_log_line(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    journal_index: u32,
) -> TestResult {
    let query = encode_quest_log_query(&QuestLogQuery::Quest {
        quest_index: journal_index,
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &query,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    let (_, output) =
        super::weather_wire_fixtures::fixture_access::serve_input(owner, *admitted, &input).await?;
    let mut frames = output.as_slice();
    while !frames.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
        let message = decode_wire_envelope(&frame).map_err(debug)?;
        if message.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(message.payload()).map_err(debug)?;
            if delta.domain_id == 16
                && matches!(
                    decode_quest_log(delta.payload).map_err(debug)?.view,
                    Some(QuestLogView::Line(line)) if line.quest_index == journal_index && line.completed
                )
            {
                return Ok(());
            }
        }
    }
    Err("completed Battle Axe journal line missing".into())
}
