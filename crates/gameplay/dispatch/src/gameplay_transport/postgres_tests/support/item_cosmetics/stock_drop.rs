use super::*;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, MessageType, decode_snapshot_chunk, decode_wire_envelope,
    encode_client_command,
};
use tokio::io::AsyncWriteExt;

pub(super) async fn execute(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    let command_id = admitted.continuity.next_command_id;
    let source = id(71);
    assert_eq!(positive::item_quantity(h, 71).await?, 1);
    assert_eq!(positive::receipt_count(h).await?, 0);

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let peer = async move {
        let mut handle = None;
        loop {
            let raw = super::super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&raw)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if envelope.message_type() == MessageType::SnapshotChunk {
                let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                for domain in domains {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            decode_character_inventory(domain.payload).map_err(debug)?;
                        assert_eq!(inventory.entries.len(), 1);
                        handle = inventory.entries.first().map(|entry| entry.handle);
                    }
                }
            }
        }
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle.ok_or("issued doll handle")?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id,
                command_type: oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )?;

        let mut blocker = h.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:appearance-account:' || encode($1,'hex')::uuid::text,0))")
            .bind(id(40).as_slice()).execute(&mut *blocker).await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        tokio::time::timeout(std::time::Duration::from_secs(4), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)) AND wait_event_type='Lock' AND query LIKE '%oteryn:appearance-account:%')",
                ).bind(blocker_pid).fetch_one(&h.pool).await?;
                if waiting { return Ok::<(), sqlx::Error>(()); }
            }
        }).await??;
        // The writer is inside the transaction. Before releasing it, neither the
        // source debit nor its receipt is visible to a separate connection.
        assert_eq!(positive::item_quantity(h, 71).await?, 1);
        assert_eq!(positive::receipt_count(h).await?, 0);
        drop(client);
        blocker.rollback().await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, peer) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(serving, peer)
    })
    .await?;
    peer?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric AND source_item_instance_id=encode($3,'hex')::uuid AND consume_source",
    ).bind(admitted.game_session_id.as_bytes().as_slice()).bind(command_id.to_string()).bind(source.as_slice()).fetch_one(&h.pool).await?;
    let carried: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid)",
    ).bind(source.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!((receipts, carried), (1, false));
    assert!(positive::grant_count(h).await? > 0);
    assert_eq!(positive::receipt_count(h).await?, 1);
    eprintln!("PG_EXECUTED doll USE peer drop at grant lock retained one atomic consume");
    Ok(())
}
