//! Party events reach the production House connection while the player is idle.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE, create_other_house_owner, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use super::party_membership_fixtures::read_live_frame;
use crate::foundation::{GameSessionId, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FreshAdmissionAuthority, LivenessPolicy, serve_admitted},
    party_command::party_member_handle,
    tcp_tls::write_frame,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    encode_client_command,
    house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
    party::{
        CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, CAPABILITY_PARTY_V1,
        DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1, PartyMembershipChange,
        decode_party_membership_notice,
    },
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    zones_nologout::{CAPABILITY_ZONES_NOLOGOUT_V1, STATE_DOMAIN_SERVER_MESSAGES},
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn sw2_party_house_drains_join_and_leave_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("sw2-party-house", move || {
        crate::bestiary_postgres_harness::runtime()?.block_on(async {
            let h =
                Harness::create_with_admission_seed(admin, "sw2_party_house", true, false).await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let teammate = create_other_house_owner(h, &authority, &evidence.evidence).await?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let mut admitted =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    let selected = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_PARTY_V1,
            oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1,
            CAPABILITY_ZONES_NOLOGOUT_V1,
            CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
        ],
    )
    .filter(|selected| selected.contains(CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1))
    .ok_or("party notices must be negotiated")?;
    admitted.continuity.selected_capabilities = selected;
    admitted.continuity.house_input_pending = Some(false);
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let policy = LivenessPolicy {
            interval: Duration::from_millis(500),
            missed_limit: 10,
        };
        let end = serve_admitted(&mut server, admitted, &owner, policy).await;
        drop(server);
        Ok(end)
    };
    let commands = async {
        read_message(&mut client, generation, MessageType::SnapshotCommit).await?;
        let mut payload = vec![8, 1, 18, u8::try_from(TRANSFER_TEST_HOUSE.len())?];
        payload.extend_from_slice(TRANSFER_TEST_HOUSE.as_bytes());
        write_frame(
            &mut client,
            &encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: 1,
                    command_type: COMMAND_TYPE_HOUSE_TRANSFER,
                    payload: &payload,
                },
            )?,
        )
        .await?;
        let frame = read_message(&mut client, generation, MessageType::CommandResult).await?;
        let reply = decode_command_result(decode_wire_envelope(&frame)?.payload())?;
        assert_eq!(reply.command_id, 1);
        assert_eq!(reply.status, CommandStatus::Accepted, "{:?}", reply.payload);
        read_message(&mut client, generation, MessageType::SnapshotCommit).await?;
        let destination = h
            .root
            .house_transfer_recovery(admitted.game_session_id)
            .await?
            .ok_or("committed House entry")?;
        assert_eq!(destination.ack.house.as_deref(), Some(TRANSFER_TEST_HOUSE));
        let generation = destination.ack.connection_generation;

        let character = admitted.item_fence.ok_or("owner item fence")?.character_id;
        let mut tx = h.pool.begin().await?;
        // Seed two members, then use the real World Party mailbox writers.
        sqlx::query(
            "INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($1,'hex')::uuid,1,3)",
        )
        .bind(character.as_bytes().as_slice())
        .bind(admitted.world_id.as_bytes().as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_party_members(character_id,party_id,seq,presence_state)
             VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid,1,2),
                   (encode($2,'hex')::uuid,encode($1,'hex')::uuid,2,2)",
        )
        .bind(character.as_bytes().as_slice())
        .bind(teammate.as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query("SELECT game_enqueue_party_membership_notice(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3)")
            .bind(character.as_bytes().as_slice())
            .bind(teammate.as_slice())
            .bind(PartyMembershipChange::Joined as i16)
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT game_party_remove_with_succession(encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
            .bind(character.as_bytes().as_slice())
            .bind(teammate.as_slice())
            .execute(&mut *tx)
            .await?;
        let queued: i32 = sqlx::query_scalar(
            "SELECT cardinality(events) FROM game_party_membership_notices
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(destination.ack.session.as_slice())
        .fetch_one(&mut *tx)
        .await?;
        // Removing the last teammate also disbands the Party (migration 3779).
        assert_eq!(queued, 3);
        tx.commit().await?;
        eprintln!("SW2_PARTY_HOUSE_POSTGRES_QUEUED");

        let mut recipient = admitted;
        recipient.game_session_id =
            GameSessionId::decode(&destination.ack.session).map_err(debug)?;
        recipient.continuity.connection_generation = generation;
        let handle = party_member_handle(recipient, teammate).ok_or("teammate handle")?;
        let mut revision = None;
        for expected in [PartyMembershipChange::Joined, PartyMembershipChange::Left] {
            loop {
                let frame = read_message(&mut client, generation, MessageType::StateDelta).await?;
                let delta = decode_state_delta(decode_wire_envelope(&frame)?.payload())?;
                if delta.domain_id == STATE_DOMAIN_SERVER_MESSAGES
                    && delta.delta_type == DELTA_TYPE_PARTY_MEMBERSHIP_NOTICE_V1
                {
                    let notice = decode_party_membership_notice(delta.payload).map_err(debug)?;
                    assert_eq!(notice.change, expected);
                    assert_eq!(
                        delta.base_revision,
                        *revision.get_or_insert(delta.base_revision)
                    );
                    revision = Some(delta.new_revision);
                    assert_eq!(notice.member_handle, handle);
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(serving, commands)
    })
    .await??;
    eprintln!("SW2_PARTY_HOUSE_POSTGRES_COMPLETED");
    Ok(())
}

async fn read_message(
    client: &mut DuplexStream,
    generation: u64,
    kind: MessageType,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_live_frame(client, generation).await?;
        if decode_wire_envelope(&frame)?.message_type() == kind {
            return Ok(frame);
        }
    }
}
