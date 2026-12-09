use super::classic_quests_fixtures::install_positions;
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::seed_main_backpack;
use super::l6_paradox_native_fixtures::set_clock;
use super::quest_world_callbacks_fixtures::boxed_quest_connection;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{AdmittedSession, ConnectionEnd, FirstEntryOutcome};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::{
    CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityRef,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const PAULIE: &str = "oteryn:npc.paulie";
const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const CRYSTAL: &str = "oteryn:item.tibia.i3043";

#[test]
fn framed_coin_exchange_confirms_and_conserves_carried_value() -> TestResult {
    let name = "framed_coin_exchange_confirms_and_conserves_carried_value";
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h =
                    Harness::create_with_admission_seed(admin, "f_e02_wire", true, false).await?;
                let result = exercise(&h).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "E02 scenario thread panicked")??;
    println!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (2, 0, 7),
    );
    let deps = Dependencies::with_content(
        channel_pin,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let (consumer, clock, _, _) = purchase_fixture::current(id(40));
    let coordinator =
        SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.premium_coordinator = Some(&coordinator);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let start = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position()
    };
    let [npc] = install_positions(
        &owner,
        &admitted,
        [PAULIE],
        [Position {
            x: u16::try_from(start.x + 1)?,
            y: u16::try_from(start.y)?,
            floor: -i8::try_from(start.floor)?,
        }],
    )
    .await?;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session).await?;
    admitted.item_fence = Some(fence.item_fence());
    deps.initialize(&owner).await;
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[
            wire::CAPABILITY_NPC_SERVICE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
        ],
    )?;
    seed_main_backpack(h, &[(GOLD, 100), (GOLD, 100), (GOLD, 99)]).await?;
    let before = coins(h).await?;
    assert_eq!(before, [299, 0, 0]);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let ended = boxed_quest_connection(&mut server, admitted, &owner).await;
        drop(server);
        assert!(
            matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{ended:?}"
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let driving = async {
        while decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        // Crystal 201189f8 data-global/npc/paulie.lua:231-255 defines the
        // gold prompt order and 100:1 rate. Amount and confirmation accept surrounding words.
        for (offset, (text, line)) in [
            ("hi", None),
            (
                "Please CHANGE GOLD!",
                Some("How many platinum coins would you like to get?"),
            ),
            (
                "make it 2 platinum",
                Some(
                    "So you would like me to change 200 of your gold coins into 2 platinum coins?",
                ),
            ),
            ("yes please", Some("Here you are.")),
        ]
        .into_iter()
        .enumerate()
        {
            set_clock(&owner, owner.owner_now().get() + 1_000_000)?;
            let reply = talk(
                &mut client,
                admitted,
                admitted.continuity.next_command_id + u64::try_from(offset)?,
                npc,
                text,
            )
            .await?;
            assert_eq!(
                reply.open,
                Some((npc, wire::NpcConversationState::Open)),
                "{text}"
            );
            if let Some(line) = line {
                assert_eq!(reply.lines, [line], "{text}");
            } else {
                assert_eq!(reply.lines.len(), 1, "Paulie greeting");
            }
            if offset < 3 {
                assert_eq!(
                    coins(h).await?,
                    before,
                    "{text} cannot move coins before confirmation"
                );
            }
        }
        assert_eq!(coins(h).await?, [99, 2, 0]);
        // Crystal 201189f8 data-global/npc/paulie.lua:247-252 consumes exactly
        // 100 gold per platinum. The remainder is one gold short of another trade.
        for (offset, text, expected) in [
            (
                4,
                "change gold",
                "How many platinum coins would you like to get?",
            ),
            (
                5,
                "1",
                "So you would like me to change 100 of your gold coins into 1 platinum coins?",
            ),
            (6, "yes", "Sorry, you do not have enough gold coins."),
        ] {
            set_clock(&owner, owner.owner_now().get() + 1_000_000)?;
            let reply = talk(
                &mut client,
                admitted,
                admitted.continuity.next_command_id + offset,
                npc,
                text,
            )
            .await?;
            assert_eq!(
                reply.open,
                Some((npc, wire::NpcConversationState::Open)),
                "{text}"
            );
            assert_eq!(reply.lines, [expected], "{text} at the 99-gold boundary");
            assert_eq!(coins(h).await?, [99, 2, 0]);
        }
        client.shutdown().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    let after = coins(h).await?;
    assert_eq!(after, [99, 2, 0]);
    let gold_value = |[gold, platinum, crystal]: [i64; 3]| gold + 100 * platinum + 10_000 * crystal;
    assert_eq!(gold_value(before), gold_value(after));
    Ok(())
}

async fn talk(
    stream: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    npc: EntityRef,
    text: &str,
) -> TestResult<wire::NpcConversation> {
    let payload = wire::encode_npc_talk_intent(&NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_NPC_TALK_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    write_frame(stream, &frame).await?;
    let mut acknowledged = false;
    let mut conversation = None;
    loop {
        let frame = read_frame(stream).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, CommandStatus::Accepted, "{text}");
                assert_eq!(
                    wire::decode_npc_intent_result(result.payload).map_err(debug)?,
                    NpcIntentDisposition::Ok,
                    "{text}"
                );
                acknowledged = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == wire::STATE_DOMAIN_NPC_CONVERSATION {
                    conversation =
                        Some(wire::decode_npc_conversation(delta.payload).map_err(debug)?);
                }
            }
            MessageType::LivenessProbe => {
                super::qengine_rewards_fixtures::acknowledge_probe(
                    stream,
                    admitted.continuity.connection_generation,
                    envelope.payload(),
                )
                .await?;
            }
            _ => {}
        }
        if acknowledged && let Some(reply) = conversation {
            return Ok(reply);
        }
    }
}

async fn coins(h: &Harness) -> TestResult<[i64; 3]> {
    let mut totals = [0; 3];
    for (total, key) in totals.iter_mut().zip([GOLD, PLATINUM, CRYSTAL]) {
        *total = sqlx::query_scalar(
            "SELECT coalesce(sum(i.quantity), 0)::bigint
               FROM game_item_instances i
               JOIN game_item_container_entries e USING (item_instance_id)
              WHERE e.character_id = encode($1,'hex')::uuid
                AND i.definition_production_key = $2 AND i.lifecycle = 1",
        )
        .bind(id(41).as_slice())
        .bind(key)
        .fetch_one(&h.pool)
        .await?;
    }
    Ok(totals)
}
