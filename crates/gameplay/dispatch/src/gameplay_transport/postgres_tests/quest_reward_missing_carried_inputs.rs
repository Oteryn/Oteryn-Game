use super::fixture::{Harness, debug, id, run};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{MessageType, MovementLocalPosition, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{FirstEntryOutcome, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::{loader, world_callbacks::Position};
use oteryn_protocol_oteryn::npc_service::{
    CAPABILITY_NPC_SERVICE_V1, COMMAND_TYPE_NPC_TALK_INTENT, NpcConversation, NpcConversationState,
    NpcIntentDisposition, NpcTalkIntent, STATE_DOMAIN_NPC_CONVERSATION, decode_npc_conversation,
    decode_npc_intent_result, encode_npc_talk_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[test]
fn quest_reward_missing_carried_inputs_returns_typed_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quest-reward-carried-inputs", || {
        run(async |admin| exercise(admin).await)
    })
}

async fn exercise(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "quest_reward_inputs", false, false).await?;
    prepare_current_session(&h).await?;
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
    let generation = controller.active().ok_or("active generation")?;
    let world = super::questpc8_mystery_geometry_fixtures::world()?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        world.map_revision_digest(),
        (33081, 32670, 3),
    );
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &pin,
        &pin,
        world.map_revision(),
    )
    .await?;
    deps = Dependencies::with_content(pin, deps.room, deps.spells)?;
    deps.runtime
        .get_mut()
        .initialize_pinned_test_position(
            deps.actor,
            MovementLocalPosition {
                x: 33081,
                y: 32670,
                floor: 3,
            },
        )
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

    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&premium);
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(loaded.catalogue().clone()));
    super::item_look_fixtures::seed_main_backpack(&h, &[("oteryn:item.tibia.i3031", 1)]).await?;

    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[CAPABILITY_NPC_SERVICE_V1],
    )
    .ok_or("NPC capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_NPC_SERVICE_V1)
    );
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    admitted.item_fence = Some(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("quest fence")?
            .item_fence(),
    );
    let [rashid] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        ["oteryn:npc.rashid"],
        [Position {
            x: 33080,
            y: 32670,
            floor: -3,
        }],
    )
    .await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;

    let before = reward_state(&h).await?;
    let reply = confirm_rashid_mission(&owner, admitted, rashid).await?;
    assert_eq!(
        reward_state(&h).await?,
        before,
        "missing trophy must preserve inventory and quest state"
    );
    let reply = reply.ok_or("Rashid did not reply to the rejected confirmation")?;
    assert_eq!(reply.open, Some((rashid, NpcConversationState::Open)));
    assert_eq!(reply.lines, ["You don't have the required items."]);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn confirm_rashid_mission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
) -> TestResult<Option<NpcConversation>> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
    };
    let driving = async {
        for (command_id, text, status, disposition) in [
            (1, "hi", CommandStatus::Accepted, NpcIntentDisposition::Ok),
            (
                2,
                "mission",
                CommandStatus::Accepted,
                NpcIntentDisposition::Ok,
            ),
            (
                3,
                "yes",
                CommandStatus::Rejected,
                NpcIntentDisposition::Rejected,
            ),
        ] {
            let payload = encode_npc_talk_intent(&NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            })
            .map_err(debug)?;
            let frame = encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_NPC_TALK_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, status, "{text}");
                    assert_eq!(
                        decode_npc_intent_result(result.payload).map_err(debug)?,
                        disposition
                    );
                    break;
                }
            }
        }
        client.shutdown().await?;
        loop {
            let frame = match read_frame(&mut client).await {
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
                result => result?,
            };
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_NPC_CONVERSATION {
                    return Ok(Some(decode_npc_conversation(delta.payload).map_err(debug)?));
                }
            }
        }
    };
    let (_, reply) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    reply
}

async fn reward_state(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT jsonb_build_array(
            ARRAY(SELECT to_jsonb(i) FROM game_item_instances i ORDER BY item_instance_id),
            ARRAY(SELECT to_jsonb(e) FROM game_item_container_entries e ORDER BY item_instance_id),
            ARRAY(SELECT to_jsonb(b) FROM game_item_container_slots b ORDER BY item_instance_id),
            ARRAY(SELECT to_jsonb(s) FROM game_character_quest_states s ORDER BY quest_key),
            ARRAY(SELECT to_jsonb(t) FROM game_character_quest_tracks t ORDER BY track_key),
            (SELECT count(*) FROM game_character_quest_receipts),
            (SELECT count(*) FROM game_quest_callback_consumptions),
            (SELECT count(*) FROM game_quest_reward_sources),
            (SELECT count(*) FROM game_reward_claim_mint_receipts)
        )",
    )
    .fetch_one(&h.pool)
    .await?)
}
