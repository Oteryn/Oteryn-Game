use super::fixture::{Harness, debug, id};
use super::qengine_voucher_stories_fixtures::{mask, mint_at, quantity, use_native};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::quest_log::QuestLogObservation;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType, decode_state_delta, decode_wire_envelope,
    encode_client_command,
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};

pub(super) const NAME: &str = "qengine-rewards-l9-crystal-warlord-full-journey";
pub(super) const START: Position = Position {
    x: 32795,
    y: 31749,
    floor: -10,
};
pub(super) const NPC: Position = Position {
    x: 32795,
    y: 31746,
    floor: -10,
};
const TITLE: &str = "Crystal Warlord Outfits Quest";
const OUTFIT: &str = "oteryn:outfit.crystal_warlord";

pub(super) async fn approach(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::world_spatial_entities::EntityRef> {
    let data = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../content/world/npc-placements/placements-00000-00055.json"),
    )?;
    let source: serde_json::Value = serde_json::from_slice(&data)?;
    let placement = source["records"]
        .as_array()
        .ok_or("source NPC placement records")?
        .iter()
        .map(|record| &record["declaration"])
        .find(|row| row["npc"] == "oteryn:npc.gnomally")
        .ok_or("source Gnomally placement")?;
    assert_eq!(
        placement["cell"],
        serde_json::json!({"x": NPC.x, "y": NPC.y, "floor": -NPC.floor})
    );
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("first admission fence")?;
    assert!(owner.track_restored(
        session,
        admitted.runtime_actor.ok_or("first admission actor")?,
        &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
        fence,
    ));
    super::annihilator_route_fixtures::step(owner, admitted, StepDirection::North).await?;
    let [npc] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        ["oteryn:npc.gnomally"],
        [NPC],
    )
    .await?;
    Ok(npc)
}

pub(super) async fn pick_up_tokens(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    item: u16,
    count: u16,
    ordinal: &mut u64,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_move::{ItemMoveStep, item_move},
        item_view::{ItemKey, ItemViewContinuity, SessionItemView},
        world_map::SessionMapView,
    };
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
        encode_item_move_intent_for,
    };

    let actor = admitted.runtime_actor.ok_or("Crystal Warlord actor")?;
    let session = admitted.game_session_id;
    let item = format!("oteryn:item.tibia.i{item}");
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("active token pickup")?
        .item_fence();
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence,
        &Offering {
            position: START,
            item: item.clone(),
            count,
        },
        *ordinal,
        false,
    )
    .await?;
    *ordinal += 1;
    owner.states.loop_ground.invalidate();
    let item: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_instances i
         JOIN game_item_ground_locations g USING (item_instance_id)
         WHERE i.definition_production_key = $1 AND i.lifecycle = 1 AND g.spatial_position = $2
         LIMIT 2",
    )
    .bind(&item)
    .bind(
        crate::durability::map_item_mint_audit::map_item_spatial_position(
            START.x,
            START.y,
            START.floor,
        ),
    )
    .fetch_one(&h.pool)
    .await?;
    let mut view = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
    view.snapshot(
        owner
            .observe_character_inventory(actor, session)
            .await
            .ok_or("token inventory")?,
        None,
    )
    .map_err(debug)?;
    owner
        .observe_world_map(actor, &mut SessionMapView::default(), &mut view)
        .await
        .ok_or("token map view")?
        .map_err(debug)?;
    let selection = ItemMoveSelection {
        equip_drop: false,
        container_tree: false,
        world_interaction: true,
        manual_sort: false,
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: view
                .table()
                .handle(&ItemKey::Instance(*item.as_bytes()))
                .ok_or("ground token handle")?,
            destination: ItemMoveDestination::MainBackpack,
        },
        selection,
    )
    .map_err(debug)?;
    let command = UseCommand {
        game_session_id: session,
        command_id: 100_000 + *ordinal,
        item_fence: Some(fence),
    };
    let result = item_move(owner, actor, command, &payload, selection, false, &mut view).await;
    assert!(
        matches!(result, ItemMoveStep::Result(ItemMoveOutcome::Moved, _)),
        "pick up crystalline tokens"
    );
    Ok(())
}

pub(super) async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    stage: usize,
) -> TestResult {
    let QuestLogObservation::Changed(source) = owner
        .quest_log_observation(
            admitted.runtime_actor.ok_or("Crystal Warlord actor")?,
            admitted.game_session_id,
            None,
        )
        .await
    else {
        return Err("Crystal Warlord journal observation unavailable".into());
    };
    let index = source.titles().into_iter().find(|(_, name)| name == TITLE);
    if stage == 0 {
        assert!(index.is_none(), "the first voucher has yet to be redeemed");
        return Ok(());
    }
    let (quest_index, _) =
        index.ok_or("redeemed Crystal Warlord voucher must appear in Quest Log")?;
    // Probe a copy so dispatch alone records the real query against its rate window.
    let queries = admitted.continuity.quest_log.queries;
    let mut ticks = tokio::time::interval(std::time::Duration::from_millis(10));
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let mut probe = queries;
            if probe.admit(tokio::time::Instant::now()) {
                break;
            }
            ticks.tick().await;
        }
    })
    .await
    .map_err(|_| "Crystal Warlord LOG query window did not reopen")?;
    let payload = encode_quest_log_query(&QuestLogQuery::Quest { quest_index }).map_err(debug)?;
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_QUEST_LOG_QUERY,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let initial = *admitted;
    let serving = async move { serve_admitted(&mut server, initial, owner, IDLE_LIVENESS).await };
    let receiving = async move {
        client.write_all(&input).await?;
        client.shutdown().await?;
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        Ok::<_, std::io::Error>(output)
    };
    let (end, output) = tokio::join!(serving, receiving);
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("Crystal Warlord LOG connection ended: {end:?}").into());
    };
    let output = output?;
    assert_eq!(next.continuity.next_command_id, command_id + 1);
    *admitted = next;
    let mut frames = output.as_slice();
    let mut line = None;
    while !frames.is_empty() {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut frames).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == 16
                && let Some(QuestLogView::Line(projected)) =
                    decode_quest_log(delta.payload).map_err(debug)?.view
            {
                line = Some(projected);
            }
        }
    }
    let line = line.ok_or_else(|| {
        format!("Crystal Warlord stage {stage} missing from LOG response for command {command_id}")
    })?;
    assert_eq!(line.quest_index, quest_index);
    assert_eq!(line.completed, stage == 3);
    assert_eq!(line.missions.len(), stage);
    for (mission, expected) in line.missions.iter().zip([
        "Crystal Warlord Base Outfit",
        "Cape and Mask",
        "Shield and Club",
    ]) {
        assert_eq!(mission.name, expected);
        assert!(mission.done);
    }
    Ok(())
}

pub(super) async fn relog_and_retry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    h: &Harness,
    vouchers: [u16; 3],
    ordinal: &mut u64,
) -> TestResult {
    let old = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "original quest fence")?
        .ok_or("original session")?;
    admitted = reconnect(owner, admitted, h).await?;
    let next = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "successor quest fence")?
        .ok_or("successor session")?;
    assert_eq!(next.character_id, old.character_id);
    assert_eq!(
        next.character_lease_generation,
        old.character_lease_generation + 1
    );
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Quest witness", owner.owner_now());
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );

    journal(owner, &mut admitted, 3).await?;
    rewards(owner, &admitted, h, vouchers).await?;
    mint_at(owner, &admitted, vouchers[2], 1, ordinal, START).await?;
    // The donor reports an already-owned addon as a successful interaction with
    // refusal feedback. An independent command must leave the new voucher intact.
    use_native(owner, &mut admitted, vouchers[2], UseDisposition::Committed).await?;
    assert_eq!(quantity(h, vouchers[2]).await?, 1);
    assert_eq!(appearance_receipts(h).await?, 3);
    let retry: (bool, String) = sqlx::query_as(
        "SELECT (effects #>> '{cosmetic,consumed}')::bool, effects #>> '{cosmetic,feedback}'
         FROM game_item_consume_transform_records WHERE game_session_id = encode($1,'hex')::uuid AND recipe = $2",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(format!("oteryn:item-cosmetic.i{}.v1", vouchers[2]))
    .fetch_one(&h.pool).await?;
    assert_eq!(retry, (false, "You already own this outfit part.".into()));
    journal(owner, &mut admitted, 3).await?;
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    old: AdmittedSession,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::gameplay_transport::{
        bed_regen,
        connection::{ControllerBinding, FirstEntryOutcome, LogoutReply, SessionContinuity},
        last_position::{AdmissionPosition, admitted_vitals},
    };
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let facts = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(
                &runtime,
                old.runtime_actor.ok_or("original actor")?,
                old.game_session_id,
            )
            .ok_or("original character facts")?
            .character_facts()
    };
    assert_eq!(
        owner.logout_session(old).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let session = super::full_world_support::relogin(h).await?;
    assert_ne!(session, old.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let transport = current.current_transport().ok_or("successor transport")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("successor character fence")?;
    let position = owner.read_admission_position(fence).await.map_err(debug)?;
    assert!(matches!(position, AdmissionPosition::Stored(_)));
    let monk = owner
        .load_monk_state(fence.character_id)
        .await
        .ok_or("successor monk state")?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &position)
            .await
            .map_err(debug)?;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize_admitted(
                    &runtime,
                    actor,
                    session,
                    facts,
                    monk,
                    owner.owner_now(),
                    admitted_vitals(&position, owner.world_id),
                    bed_regen::admitted_rest(&position, owner.world_id),
                    None,
                )
                .is_some()
        );
        actor
    };
    assert!(owner.track_restored(session, actor, &position, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport,
            account_id: id(40),
        }),
        first_entry: FirstEntryOutcome::Positioned,
        item_fence: Some(fence.item_fence()),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: old.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..old
    };
    owner.admit_progression_session(&mut successor).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(&successor).await;
    Ok(successor)
}

async fn rewards(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    vouchers: [u16; 3],
) -> TestResult {
    mask(owner, admitted, OUTFIT, 3).await?;
    assert_eq!(appearance_receipts(h).await?, 3);
    for item in vouchers.into_iter().chain([15698]) {
        assert_eq!(quantity(h, item).await?, 0, "consumed input {item}");
    }
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements
         WHERE account_id = encode($1,'hex')::uuid AND achievement_key = 'oteryn:achievement/crystal_clear'",
    ).bind(id(40).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(achievements, 1);
    let claims: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claims WHERE character_id = encode($1,'hex')::uuid
         AND claim_production_key LIKE 'oteryn:quest-exchange/%'",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        claims, 3,
        "both vouchers and the supply package were exchanged once"
    );
    Ok(())
}

async fn appearance_receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts
         WHERE account_id = encode($1,'hex')::uuid AND source_kind = 'item_action'",
    )
    .bind(id(40).as_slice())
    .fetch_one(&h.pool)
    .await?)
}
