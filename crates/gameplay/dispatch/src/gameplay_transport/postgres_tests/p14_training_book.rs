use super::full_world_support::*;
use crate::gameplay_transport::capabilities::test_command;
use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::world_map::{
    MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk, decode_wire_envelope,
    item_view, server_modal, world_object,
};
use tokio::io::DuplexStream;

// The training book's inscription, from the Fandom Offline Training (Book) archive.
const TEXT: &str = "Information on Offline Training:\n4. Use a statue to be logged out of the game and train the skills associated with that statue.";

#[test]
fn p14_offline_training_book_publishes_live_handle_and_reads_via_use_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    super::kill_reward_e2e_fixtures::scenario_thread::run("p14-training-book", || {
        world_scenario!(
            "p14_training_book",
            |h,
             _request,
             seal,
             authority,
             world_id,
             _native,
             _world,
             _cells,
             _room,
             _pin,
             deps,
             actor,
             _session,
             owner,
             _fence,
             admitted| {
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 15, 18, 92, server_modal::CAPABILITY_SERVER_MODAL_V1],
                )
                .ok_or("map item and dialog capabilities")?;
                let (mut server, mut client) = tokio::io::duplex(1 << 20);
                let serving = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
                tokio::select! {
                    result = tokio::time::timeout(Duration::from_secs(5), read_book(&mut client)) => result??,
                    end = serving => return Err(format!("book connection ended before reading: {end:?}").into()),
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            },
            TEXT
        )
    })
}

async fn read_book(client: &mut DuplexStream) -> TestResult {
    let mut book = None;
    let mut other_book = false;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id != STATE_DOMAIN_WORLD_MAP_VIEW {
                        continue;
                    }
                    let snapshot = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    for tile in snapshot.tiles {
                        for item in tile
                            .items
                            .into_iter()
                            .filter(|item| item.appearance_id == 11441)
                        {
                            if tile.position.x == 9 {
                                assert!(
                                    matches!(item.origin, MapOrigin::Handle(_)),
                                    "the authored training book must have a live handle"
                                );
                                book = Some(item.origin);
                            } else {
                                assert!(matches!(item.origin, MapOrigin::BaseOrdinal { .. }));
                                other_book = true;
                            }
                        }
                    }
                }
            }
            MessageType::SnapshotCommit => break,
            _ => continue,
        }
    }
    let Some(MapOrigin::Handle(handle)) = book else {
        return Err("training book missing from map snapshot".into());
    };
    assert!(
        other_book,
        "the map shows the unrelated book with the same appearance"
    );
    let pickup = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
        source: handle,
        destination: item_view::ItemMoveDestination::MainBackpack,
    })
    .map_err(debug)?;
    let result = command(client, 1, item_view::COMMAND_TYPE_ITEM_MOVE_INTENT, &pickup).await?;
    assert_eq!(
        item_view::decode_item_move_result(&result).map_err(debug)?,
        item_view::ItemMoveOutcome::Stale
    );
    let result = command(
        client,
        2,
        world_object::COMMAND_TYPE_USE_INTENT,
        &world_object::encode_use_item_intent(handle),
    )
    .await?;
    assert_eq!(
        world_object::decode_use_result(&result).map_err(debug)?,
        world_object::UseDisposition::Committed
    );
    let result = command(
        client,
        3,
        server_modal::COMMAND_TYPE_SERVER_MODAL_QUERY,
        &[],
    )
    .await?;
    let server_modal::Reply::Dialog(dialog) =
        server_modal::Reply::decode(&result).map_err(debug)?
    else {
        return Err("USE did not open the training book".into());
    };
    assert_eq!(dialog.title, "Information on Offline Training");
    assert_eq!(dialog.message, TEXT);
    assert!(dialog.choices.is_empty());
    Ok(())
}

async fn command(
    client: &mut DuplexStream,
    id: u64,
    kind: u32,
    body: &[u8],
) -> TestResult<Vec<u8>> {
    write_frame(client, &test_command(id, kind, body)).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                (result.command_id, result.status),
                (id, CommandStatus::Accepted)
            );
            return Ok(result.payload.to_vec());
        }
    }
}
