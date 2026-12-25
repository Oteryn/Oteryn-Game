//! I18a regressions through the admitted connection and composed PostgreSQL owner.

mod fixture {
    // Plug this scenario driver into the existing browse setup.
    include!("browse_field/fixture.rs");
}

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
    // The reused fixture runs its durable stale-fence probes for this variant.
    Backpack,
    Duplicate,
    ReplacedGeneration,
    MixedStack,
    ReconnectMoving,
    ReconnectLostAck,
    Approach,
    // Named by the shared browse fixture; these drivers never select them.
    #[allow(dead_code, reason = "shared browse_field/fixture.rs matches on it")]
    StackOrder,
    #[allow(dead_code, reason = "shared browse_field/fixture.rs matches on it")]
    RetryGroundRead,
}

fn run_case(case: Case, name: &str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::scenario(case, async |owner, admitted, harness| {
                wire::exercise(owner, admitted, harness, case).await
            })
            .map_err(|error| error.to_string())
        })?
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

#[test]
fn mixed_tile_browse_reverses_item_order_and_excludes_terrain() -> TestResult {
    run_case(
        Case::MixedStack,
        "mixed_tile_browse_reverses_item_order_and_excludes_terrain",
    )
}

#[test]
fn disconnect_mid_approach_then_resume_requires_a_fresh_browse_view() -> TestResult {
    run_case(
        Case::ReconnectMoving,
        "disconnect_mid_approach_then_resume_requires_a_fresh_browse_view",
    )
}

#[test]
fn lost_opened_ack_then_resume_requires_a_fresh_browse_view() -> TestResult {
    run_case(
        Case::ReconnectLostAck,
        "lost_opened_ack_then_resume_requires_a_fresh_browse_view",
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
        if matches!(
            case,
            Case::Approach | Case::MixedStack | Case::ReconnectMoving | Case::ReconnectLostAck
        ) {
            let session =
                crate::gameplay_transport::FreshAdmissionStore::from_root(owner.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?
                    .0;
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    admitted.runtime_actor.ok_or("active actor")?,
                    admitted.game_session_id,
                    session.current_character_lease(),
                )
                .map_err(debug)?;
        }
        if matches!(case, Case::ReconnectMoving | Case::ReconnectLostAck) {
            reconnect(owner, admitted, harness, case == Case::ReconnectLostAck).await?;
            return Ok(None);
        }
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
            let inventory = snapshot(&mut client).await?;
            let target = match case {
                // Crystal 201189f8 src/game/game.cpp:5021-5049 walks only
                // outside areInRange<1, 1> and retries the original tile.
                Case::Approach => WorldTilePosition { x: 9, ..FIELD },
                _ => FIELD,
            };
            let open = encode_browse_field_intent(&BrowseFieldIntent::Open { position: target })
                .map_err(debug)?;
            let lost = match case {
                Case::ReconnectMoving | Case::ReconnectLostAck => {
                    unreachable!("served by reconnect")
                }
                Case::StackOrder | Case::RetryGroundRead => unreachable!("no I18a test selects it"),
                Case::MixedStack => {
                    mixed_stack(&mut client, &inventory.ok_or("inventory snapshot")?).await?;
                    None
                }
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
                    // The join reads the carried inventory under the same fence, so
                    // the lease moves only once the snapshot is through.
                    let changed = sqlx::query(
                        "UPDATE game_durability_reconnect_sessions
                         SET character_lease_generation = character_lease_generation + 1
                         WHERE game_session_id = encode($1, 'hex')::uuid",
                    )
                    .bind(admitted.game_session_id.as_bytes().as_slice())
                    .execute(&harness.pool)
                    .await?;
                    assert_eq!(changed.rows_affected(), 1);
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
                    // A visible row that is not a page boundary and an aligned
                    // index past the last row must both leave the view alone.
                    for (id, invalid_index) in [(3, 1), (4, 60)] {
                        send_seek(&mut client, id, field.view_id, invalid_index).await?;
                        outcome(
                            &mut client,
                            id,
                            CommandStatus::Accepted,
                            ContainerViewOutcome::Stale,
                        )
                        .await?;
                    }
                    send_seek(&mut client, 5, field.view_id, 30).await?;
                    outcome(
                        &mut client,
                        5,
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
        assert_eq!(
            receipts(harness).await?,
            i64::from(case == Case::MixedStack)
        );
        Ok(replay)
    }

    async fn reconnect(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: AdmittedSession,
        harness: &Harness,
        drop_opened_ack: bool,
    ) -> TestResult {
        use super::super::e2e_eqp_wire::{disconnected, publish_loss, send_command};
        use super::super::house_transfer_fixtures::{RecoverySource, resume_same_session};
        use protocol::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
        use protocol::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles;

        let recovery = RecoverySource::start(harness).await?;
        let owner = ComposedFreshAdmission {
            evidence: &recovery.evidence,
            activity_runtimes: Default::default(),
            ..owner.clone()
        };
        let target = if drop_opened_ack {
            FIELD
        } else {
            WorldTilePosition { x: 9, ..FIELD }
        };
        let payload = encode_browse_field_intent(&BrowseFieldIntent::Open { position: target })
            .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, admitted, &owner, LIVENESS);
        let driving = async {
            let _ = snapshot(&mut client).await?;
            send(&mut client, 1, &payload).await?;
            if drop_opened_ack {
                // The transport receives the result, but the player disconnects
                // before applying either the confirmation or the attached view.
                outcome(
                    &mut client,
                    1,
                    CommandStatus::Accepted,
                    ContainerViewOutcome::Opened,
                )
                .await?;
            } else {
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(envelope.message_type(), MessageType::CommandResult);
                    if envelope.message_type() == MessageType::StateDelta {
                        let delta =
                            protocol::decode_state_delta(envelope.payload()).map_err(debug)?;
                        assert_ne!(delta.domain_id, STATE_DOMAIN_CONTAINER_VIEWS);
                        if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            let movement = decode_world_spatial_entities_delta_with_item_handles(
                                delta.payload,
                            )
                            .map_err(debug)?;
                            if movement.actor_position.x != 6 {
                                assert_eq!(
                                    movement.actor_position.x, 7,
                                    "disconnect after first approach step"
                                );
                                break;
                            }
                        }
                    }
                }
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, driven) =
            tokio::time::timeout(Duration::from_secs(60), join_two(serving, driving)).await?;
        driven?;
        let lost = disconnected(end, "initial browse")?;
        assert_eq!(receipts(harness).await?, 0);
        publish_loss(&owner, lost).await?;

        let resumed = resume_same_session(
            &owner,
            lost.game_session_id,
            &RecoverySource::token(72)?,
            72,
            lost.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(resumed.continuity.connection_generation, 2);
        assert_eq!(resumed.game_session_id, lost.game_session_id);
        let retired_view = crate::gameplay_transport::container_view::browse_rules::dummy_view_id(
            target.x.try_into()?,
            target.y.try_into()?,
        );
        let seek_retired = encode_browse_field_intent(&BrowseFieldIntent::Seek {
            view_id: retired_view,
            index: 0,
        })
        .map_err(debug)?;
        // The disconnected walker is still at x=7. Open the neighboring cell
        // on the replacement connection so this phase tests browse authorization
        // independently of another paced movement and its PostgreSQL deadlines.
        let fresh_target = if drop_opened_ack {
            target
        } else {
            let actor = resumed.runtime_actor.ok_or("resumed actor")?;
            let position = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            assert_eq!((position.x, position.y, position.floor), (7, 0, 7));
            WorldTilePosition { x: 8, ..target }
        };
        let payload = encode_browse_field_intent(&BrowseFieldIntent::Open {
            position: fresh_target,
        })
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, resumed, &owner, LIVENESS);
        let driving = async move {
            let _ = snapshot(&mut client).await?;
            let id = resumed.continuity.next_command_id;
            send_command(
                &mut client,
                2,
                id,
                COMMAND_TYPE_BROWSE_FIELD_INTENT,
                &seek_retired,
            )
            .await?;
            outcome(
                &mut client,
                id,
                CommandStatus::Accepted,
                ContainerViewOutcome::Stale,
            )
            .await?;
            let id = id + 1;
            send_command(
                &mut client,
                2,
                id,
                COMMAND_TYPE_BROWSE_FIELD_INTENT,
                &payload,
            )
            .await?;
            outcome(
                &mut client,
                id,
                CommandStatus::Accepted,
                ContainerViewOutcome::Opened,
            )
            .await?;
            let opened = views(&mut client).await?;
            assert_eq!(opened.views.len(), 1);
            assert_eq!(
                opened.views[0].browse.ok_or("resumed field")?.position,
                fresh_target
            );
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, driven) =
            tokio::time::timeout(Duration::from_secs(60), join_two(serving, driving)).await?;
        driven?;
        disconnected(end, "successor browse")?;
        assert_eq!(receipts(harness).await?, 0);
        Ok(())
    }

    async fn mixed_stack(
        client: &mut DuplexStream,
        inventory: &protocol::item_view::CharacterInventory,
    ) -> TestResult {
        use super::super::e2e_eqp_wire::send_command;
        use protocol::item_view::{
            COMMAND_TYPE_ITEM_MOVE_INTENT, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome,
            ItemMoveSelection, decode_item_move_result_with_equip_drop,
            encode_item_move_intent_for,
        };
        let coin = inventory
            .entries
            .iter()
            .find(|item| item.count.get() == 7)
            .ok_or("fixture coins")?;
        let bag = inventory
            .entries
            .iter()
            .find(|item| item.count.get() == 1)
            .ok_or("fixture bag")?;
        let tile = WorldTilePosition { x: 6, ..FIELD };
        let drop = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: coin.handle,
                destination: ItemMoveDestination::Ground(tile),
            },
            ItemMoveSelection {
                equip_drop: true,
                container_tree: true,
                world_interaction: false,
                manual_sort: false,
            },
        )
        .map_err(debug)?;
        send_command(client, 1, 1, COMMAND_TYPE_ITEM_MOVE_INTENT, &drop).await?;
        let (status, payload) = result(client, 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_item_move_result_with_equip_drop(&payload, true).map_err(debug)?,
            ItemMoveOutcome::Moved
        );

        let open = encode_browse_field_intent(&BrowseFieldIntent::Open { position: tile })
            .map_err(debug)?;
        send(client, 2, &open).await?;
        outcome(
            client,
            2,
            CommandStatus::Accepted,
            ContainerViewOutcome::Opened,
        )
        .await?;
        let views = views(client).await?;
        assert_eq!(views.views.len(), 1);
        let view = &views.views[0];
        // `browse_rules::display_order` lists the lowest item first, as Tibia
        // Global does. The authored bag lies below the later ground coin.
        assert_eq!(view.browse.ok_or("mixed tile")?.total, 2);
        let actual: Vec<_> = view
            .entries
            .iter()
            .map(|item| (item.item_definition_ref, item.count.get()))
            .collect();
        assert_eq!(
            actual,
            [(bag.item_definition_ref, 1), (coin.item_definition_ref, 7)]
        );
        Ok(())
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
            let _ = snapshot(&mut client).await?;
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

    async fn snapshot(
        client: &mut DuplexStream,
    ) -> TestResult<Option<protocol::item_view::CharacterInventory>> {
        let mut inventory = None;
        loop {
            let frame = read_frame(client).await?;
            let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in protocol::decode_snapshot_chunk(envelope.payload())
                        .map_err(debug)?
                        .1
                    {
                        if domain.domain_id == protocol::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                        {
                            inventory = Some(
                                protocol::item_view::decode_character_inventory_with_equip_drop(
                                    domain.payload,
                                    true,
                                )
                                .map_err(debug)?,
                            );
                        }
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
                MessageType::SnapshotCommit => return Ok(inventory),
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
