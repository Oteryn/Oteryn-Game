//! I18a regressions through the admitted connection and composed PostgreSQL owner.

#[path = "browse_field/fixture.rs"]
mod fixture;

use super::TestResult;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

const BAG: &str = "oteryn:item.tibia.i2854";
const COIN: &str = "oteryn:item.tibia.i3031";
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 7,
    y: 0,
    floor: 7,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Malformed,
    NoCapability,
    Budget,
    Paging,
    Backpack,
    Duplicate,
    ReplacedGeneration,
    Approach,
}

fn run_case(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || fixture::scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn malformed_open_is_rejected_without_creating_a_view() -> TestResult {
    run_case(
        Case::Malformed,
        "malformed_open_is_rejected_without_creating_a_view",
    )
}

#[test]
fn unnegotiated_browse_is_rejected_without_creating_a_view() -> TestResult {
    run_case(
        Case::NoCapability,
        "unnegotiated_browse_is_rejected_without_creating_a_view",
    )
}

#[test]
fn exhausted_view_budget_rejects_browse_without_creating_a_view() -> TestResult {
    run_case(
        Case::Budget,
        "exhausted_view_budget_rejects_browse_without_creating_a_view",
    )
}

#[test]
fn seek_refuses_missing_view_and_invalid_page_without_changing_selection() -> TestResult {
    run_case(
        Case::Paging,
        "seek_refuses_missing_view_and_invalid_page_without_changing_selection",
    )
}

#[test]
fn revoked_browse_observer_returns_stale_without_publishing_a_view() -> TestResult {
    run_case(
        Case::Backpack,
        "revoked_browse_observer_returns_stale_without_publishing_a_view",
    )
}

#[test]
fn duplicate_open_replays_the_result_without_another_view_delta_or_receipt() -> TestResult {
    run_case(
        Case::Duplicate,
        "duplicate_open_replays_the_result_without_another_view_delta_or_receipt",
    )
}

#[test]
fn browse_walk_stops_one_tile_short_of_the_requested_field() -> TestResult {
    run_case(
        Case::Approach,
        "browse_walk_stops_one_tile_short_of_the_requested_field",
    )
}

#[test]
fn generation_replaced_during_browse_read_cannot_publish_stale_view() -> TestResult {
    run_case(
        Case::ReplacedGeneration,
        "generation_replaced_during_browse_read_cannot_publish_stale_view",
    )
}

mod wire {
    use super::super::fixture::{Harness, debug, join_two};
    use super::super::item_look_fixtures::read_frame;
    use super::{Case, FIELD, TestResult, WorldTilePosition};
    use crate::gameplay_transport::ComposedFreshAdmission;
    use crate::gameplay_transport::browse_field::FENCE_READ_BARRIER;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{
        AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, LivenessPolicy, serve_admitted,
    };
    use crate::gameplay_transport::container_view::MAX_VIEW_COMMANDS_PER_WINDOW;
    use oteryn_protocol_oteryn::{self as protocol, CommandStatus, MessageType};
    use protocol::browse_field::{
        BrowseFieldIntent, COMMAND_TYPE_BROWSE_FIELD_INTENT, encode_browse_field_intent,
    };
    use protocol::container_tree::{
        ContainerViewOutcome, ContainerViews, STATE_DOMAIN_CONTAINER_VIEWS,
        decode_container_view_result, decode_container_views_for,
    };
    use std::{cell::Cell, sync::Arc, time::Duration};
    use tokio::io::{AsyncWriteExt, DuplexStream};
    use tokio::sync::Notify;

    const LIVENESS: LivenessPolicy = LivenessPolicy {
        interval: Duration::from_secs(600),
        missed_limit: 3,
    };

    pub(super) async fn exercise(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        mut admitted: AdmittedSession,
        harness: &Harness,
        case: Case,
    ) -> TestResult<Option<Vec<u8>>> {
        match case {
            Case::NoCapability => {
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 12, 14, 18])
                        .ok_or("baseline capabilities")?;
            }
            Case::Budget => {
                // Seed the reconnect-carried window at admission so PostgreSQL
                // latency between commands cannot drain the exhausted budget.
                let now = tokio::time::Instant::now() + Duration::from_secs(60);
                for _ in 0..MAX_VIEW_COMMANDS_PER_WINDOW {
                    assert!(admitted.continuity.item_view.view_commands.admit(now));
                }
            }
            Case::Backpack => {
                admitted
                    .item_fence
                    .as_mut()
                    .ok_or("active item fence")?
                    .character_lease_generation += 1;
            }
            _ => {}
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let barrier = Arc::new((Notify::new(), Notify::new()));
        let serving = FENCE_READ_BARRIER.scope(
            (
                if case == Case::ReplacedGeneration {
                    2
                } else {
                    usize::MAX
                },
                Cell::new(0),
                Arc::clone(&barrier),
            ),
            serve_admitted(&mut server, admitted, owner, LIVENESS),
        );
        let client_task = async move {
            snapshot(&mut client).await?;
            let target = match case {
                // Crystal 201189f8 src/game/game.cpp:5021-5049 walks only
                // outside areInRange<1, 1> and retries the original tile.
                Case::Approach => WorldTilePosition { x: 9, ..FIELD },
                _ => FIELD,
            };
            let open = encode_browse_field_intent(&BrowseFieldIntent::Open { position: target })
                .map_err(debug)?;
            let lost = match case {
                Case::Malformed | Case::NoCapability | Case::Budget => {
                    let payload = if case == Case::Malformed {
                        &[]
                    } else {
                        open.as_slice()
                    };
                    send(&mut client, 1, payload).await?;
                    assert_eq!(
                        result(&mut client, 1).await?,
                        (CommandStatus::Rejected, vec![])
                    );
                    // A second response bounds the stream check for mutations
                    // emitted after the first command's result.
                    send(&mut client, 2, payload).await?;
                    assert_eq!(
                        result(&mut client, 2).await?,
                        (CommandStatus::Rejected, vec![])
                    );
                    None
                }
                Case::Backpack => {
                    for id in 1..=2 {
                        send(&mut client, id, &open).await?;
                        outcome(
                            &mut client,
                            id,
                            CommandStatus::Accepted,
                            ContainerViewOutcome::Stale,
                        )
                        .await?;
                    }
                    None
                }
                Case::ReplacedGeneration => {
                    send(&mut client, 1, &open).await?;
                    barrier.0.notified().await;
                    let changed = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions
                         SET current_generation = current_generation + 1
                         WHERE game_session_id = encode($1, 'hex')::uuid",
                    )
                    .bind(admitted.game_session_id.as_bytes().as_slice())
                    .execute(&harness.pool)
                    .await?;
                    assert_eq!(changed.rows_affected(), 1);
                    barrier.1.notify_one();
                    outcome(
                        &mut client,
                        1,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Stale,
                    )
                    .await?;
                    // A follow-up seek cannot see a window from the revoked generation.
                    send_seek(&mut client, 2, 0, 0).await?;
                    outcome(
                        &mut client,
                        2,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Stale,
                    )
                    .await?;
                    None
                }
                Case::Paging => {
                    send_seek(&mut client, 1, 0, 0).await?;
                    outcome(
                        &mut client,
                        1,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Stale,
                    )
                    .await?;
                    send(&mut client, 2, &open).await?;
                    outcome(
                        &mut client,
                        2,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Opened,
                    )
                    .await?;
                    let first = views(&mut client).await?;
                    assert_eq!(first.views.len(), 1);
                    let field = &first.views[0];
                    assert_eq!(field.browse.ok_or("first page")?.index, 0);
                    send_seek(&mut client, 3, field.view_id, 31).await?;
                    outcome(
                        &mut client,
                        3,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Stale,
                    )
                    .await?;
                    send_seek(&mut client, 4, field.view_id, 30).await?;
                    outcome(
                        &mut client,
                        4,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Opened,
                    )
                    .await?;
                    let last = views(&mut client).await?;
                    assert_eq!(last.views.len(), 1);
                    assert_eq!(last.views[0].view_id, field.view_id);
                    assert_eq!(last.views[0].container_handle, field.container_handle);
                    assert_eq!(last.views[0].browse.ok_or("last page")?.index, 30);
                    assert_eq!(last.views[0].entries.len(), 1);
                    None
                }
                Case::Duplicate | Case::Approach => {
                    send(&mut client, 1, &open).await?;
                    outcome(
                        &mut client,
                        1,
                        CommandStatus::Accepted,
                        ContainerViewOutcome::Opened,
                    )
                    .await?;
                    let stop_x = owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(admitted.runtime_actor.ok_or("active actor")?)
                        .map_err(debug)?
                        .position()
                        .x;
                    assert_eq!(stop_x, if case == Case::Approach { 8 } else { 6 });
                    let opened = views(&mut client).await?;
                    assert_eq!(opened.views.len(), 1);
                    assert_eq!(
                        opened.views[0].browse.ok_or("opened field")?.position,
                        target
                    );
                    if case == Case::Duplicate {
                        send(&mut client, 1, &open).await?;
                        outcome(
                            &mut client,
                            1,
                            CommandStatus::DuplicateReplay,
                            ContainerViewOutcome::Opened,
                        )
                        .await?;
                        send_seek(&mut client, 2, opened.views[0].view_id, 30).await?;
                        outcome(
                            &mut client,
                            2,
                            CommandStatus::Accepted,
                            ContainerViewOutcome::Stale,
                        )
                        .await?;
                        // The fixture reconnects a freshly composed owner and discards
                        // this connection's acknowledged sequence and view handles.
                        Some(open)
                    } else {
                        None
                    }
                }
            };
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(lost)
        };
        let (end, result) =
            tokio::time::timeout(Duration::from_secs(60), join_two(serving, client_task)).await?;
        let replay = result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(receipts(harness).await?, 0);
        Ok(replay)
    }

    pub(super) async fn replay(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        harness: &Harness,
        payload: &[u8],
    ) -> TestResult {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, admitted, owner, LIVENESS);
        let client_task = async move {
            snapshot(&mut client).await?;
            send(&mut client, 1, payload).await?;
            outcome(
                &mut client,
                1,
                CommandStatus::Accepted,
                ContainerViewOutcome::Opened,
            )
            .await?;
            let current = views(&mut client).await?;
            assert_eq!(current.views.len(), 1);
            assert_eq!(current.views[0].browse.ok_or("fresh view")?.position, FIELD);
            assert!(current.views[0].container_handle.get() > 1000);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, result) =
            tokio::time::timeout(Duration::from_secs(60), join_two(serving, client_task)).await?;
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        assert_eq!(receipts(harness).await?, 0);
        Ok(())
    }

    async fn snapshot(client: &mut DuplexStream) -> TestResult {
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in protocol::decode_snapshot_chunk(envelope.payload())
                        .map_err(debug)?
                        .1
                    {
                        if domain.domain_id == STATE_DOMAIN_CONTAINER_VIEWS {
                            assert!(
                                decode_container_views_for(domain.payload, true)
                                    .map_err(debug)?
                                    .views
                                    .is_empty()
                            );
                        }
                    }
                }
                MessageType::SnapshotCommit => return Ok(()),
                other => assert_ne!(other, MessageType::CommandResult),
            }
        }
    }

    async fn send(client: &mut DuplexStream, id: u64, payload: &[u8]) -> TestResult {
        let frame = protocol::encode_client_command(
            1,
            &protocol::ClientCommandValue {
                command_id: id,
                command_type: COMMAND_TYPE_BROWSE_FIELD_INTENT,
                payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        Ok(())
    }

    async fn send_seek(client: &mut DuplexStream, id: u64, view_id: u8, index: u16) -> TestResult {
        let payload = encode_browse_field_intent(&BrowseFieldIntent::Seek { view_id, index })
            .map_err(debug)?;
        send(client, id, &payload).await
    }

    async fn result(client: &mut DuplexStream, id: u64) -> TestResult<(CommandStatus, Vec<u8>)> {
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, id);
                return Ok((reply.status, reply.payload.to_vec()));
            }
            if envelope.message_type() == MessageType::StateDelta {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                assert_ne!(
                    delta.domain_id, STATE_DOMAIN_CONTAINER_VIEWS,
                    "unexpected container mutation"
                );
            }
        }
    }

    async fn outcome(
        client: &mut DuplexStream,
        id: u64,
        status: CommandStatus,
        expected: ContainerViewOutcome,
    ) -> TestResult {
        let (actual, payload) = result(client, id).await?;
        assert_eq!(actual, status);
        assert_eq!(
            decode_container_view_result(&payload).map_err(debug)?,
            expected
        );
        Ok(())
    }

    async fn views(client: &mut DuplexStream) -> TestResult<ContainerViews> {
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_CONTAINER_VIEWS {
                    return decode_container_views_for(delta.payload, true).map_err(debug);
                }
            }
        }
    }

    async fn receipts(harness: &Harness) -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts")
                .fetch_one(&harness.pool)
                .await?,
        )
    }
}
