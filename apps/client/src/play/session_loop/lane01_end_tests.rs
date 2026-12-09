use super::{
    lane01_marks_tests::{Error, scenario},
    run_session,
};
use crate::play::{play_channel, tests::tests_audit::wire_admission};
use oteryn_protocol_oteryn::{self as wire, FoundationProtocolError};
use oteryn_session::write_frame;

#[test]
fn terminal_delivery_cannot_be_reopened_by_another_fault() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox.clone()));
        write_frame(
            &mut peer,
            &wire::encode_protocol_error(FoundationProtocolError::MalformedFrame, 1)?,
        )
        .await?;
        task.await?;
        let terminal =
            |event: &crate::play::PlayEvent| matches!(event, crate::play::PlayEvent::Ended(_));
        assert_eq!(
            std::iter::from_fn(|| link.poll()).filter(terminal).count(),
            1
        );
        outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
        assert_eq!(
            std::iter::from_fn(|| link.poll()).filter(terminal).count(),
            0,
            "a later fault must never redeliver the terminal event"
        );
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn idle_server_diagnostic_reaches_login_with_the_validated_trace() -> Result<(), Error> {
    use wire::connection_trace::CAPABILITY_CONNECTION_TRACE_V1;
    scenario(async {
        let trace = id(0x0a);
        let (session, mut peer) =
            wire_admission(1, &[6, CAPABILITY_CONNECTION_TRACE_V1], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        let error = FoundationProtocolError::MalformedFrame;
        write_frame(
            &mut peer,
            &wire::encode_protocol_error_with_trace(error, 1, &trace)?,
        )
        .await?;
        task.await?;
        let status = crate::bevy_shell::offline_training_logout_status(link)?;
        let expected = format!(
            "Server error {}. Connection trace {}.",
            error.code(),
            "0a0a0a0a0a0a700a800a0a0a0a0a0a0a"
        );
        assert!(
            status.contains(&expected),
            "login status {status:?} must contain {expected:?}"
        );
        Ok(())
    })
}

#[test]
fn closed_logout_queue_is_unconfirmed() -> Result<(), Error> {
    use crate::play::{PlayEnd, PlayView};
    let (link, commands, _outbox) = play_channel();
    drop(commands);
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(101, 200), 7, &[])?;
    view.logout(&link);
    assert_eq!(
        view.tick(&link),
        Err(PlayEnd::LogoutUnconfirmed),
        "closing the queue must deliver unconfirmed logout without a wire request"
    );
    assert_eq!(view.tick(&link), Ok(()));
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn pending_logout_preserves_a_command_path_diagnostic_without_trace() -> Result<(), Error> {
    use std::time::Duration;
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 21], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(101, 200), 7, &[])?;
        view.arrow(crate::input::StepDir::North);
        super::lane01_marks_tests::tick(&mut view, &link)?;
        let frame = tokio::time::timeout(
            Duration::from_secs(1),
            oteryn_session::read_frame(&mut peer),
        )
        .await??;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            1
        );
        link.request_logout();
        let error = FoundationProtocolError::MalformedFrame;
        write_frame(&mut peer, &wire::encode_protocol_error(error, 1)?).await?;
        task.await?;
        let status = crate::bevy_shell::offline_training_logout_status(link)?;
        assert!(status.contains("The connection closed before logout was confirmed."));
        assert!(
            status.contains(&format!("Server error {}.", error.code())),
            "{status:?}"
        );
        assert!(!status.contains("Connection trace"));
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn house_destination_protocol_error_reaches_login_with_destination_trace() -> Result<(), Error> {
    use oteryn_session::property_services::house_transfer as house;
    use std::time::Duration;
    for destination_generation in [2, 3] {
        scenario(async move {
            let caps = [
                6,
                wire::connection_trace::CAPABILITY_CONNECTION_TRACE_V1,
                86,
            ];
            let (session, mut peer) = wire_admission(1, &caps, None).await?;
            let (link, commands, outbox) = play_channel();
            let task = tokio::spawn(run_session(session?, commands, outbox));
            while !link.house_transfer_panel().selected {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let key = "oteryn:content.house.test";
            link.house_transfer_edit(0, key.into());
            link.house_transfer_request(oteryn_client_ui::house_transfer::Intent::Enter);
            let frame = oteryn_session::read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, house::COMMAND_TYPE_HOUSE_TRANSFER);
            let ack = house::encode_house_transfer_ack(&house::HouseTransferAck {
                transfer: id(9),
                session: id(5),
                world: id(20),
                channel: id(21),
                house: Some(key.into()),
                scope_generation: 2,
                connection_generation: 2,
                lease_generation: 2,
                selection: caps.to_vec(),
                position: [102, 200, 7],
            })
            .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    41,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &ack,
                )?,
            )
            .await?;
            let error = FoundationProtocolError::MalformedFrame;
            write_frame(
                &mut peer,
                &wire::encode_protocol_error_with_trace(error, destination_generation, &id(0xcd))?,
            )
            .await?;
            task.await?;
            let status = crate::bevy_shell::offline_training_logout_status(link)?;
            assert_eq!(
                status.contains(&format!(
                    "Server error {}. Connection trace {}.",
                    error.code(),
                    "cdcdcdcdcdcd70cd80cdcdcdcdcdcdcd"
                )),
                destination_generation == 2,
                "only a validated House destination terminal error supplies diagnostics: {status:?}"
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[cfg(bevy_shell)]
#[test]
fn live_force_disconnect_commits_unconfirmed_logout() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 21], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        link.set_session_task(task.abort_handle());
        link.request_logout();
        let frame = oteryn_session::read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            23
        );
        let status = link.fixture_force_disconnect_choice()?;
        assert!(task.await.is_err_and(|error| error.is_cancelled()));
        assert!(
            status.contains("The connection closed before logout was confirmed."),
            "{status:?}"
        );
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn managed_preview_with_committed_body_is_fatal_without_move_advice() -> Result<(), Error> {
    scenario(managed_wrong_action(false))
}

#[cfg(bevy_shell)]
#[test]
fn managed_confirm_with_preview_body_is_fatal_with_move_advice() -> Result<(), Error> {
    scenario(managed_wrong_action(true))
}

#[cfg(bevy_shell)]
async fn managed_wrong_action(confirm: bool) -> Result<(), Error> {
    use crate::play::feature_0602_managed_container_move::protocol::Status;
    use oteryn_session::{ItemHandle, container_batch::Reply, read_frame};
    use std::time::Duration;
    let (link, mut peer, task) =
        super::lane01_marks_tests::container_wire(&[4, 6, 12, 14, 98, 602]).await?;
    assert!(link.managed_move(1, ItemHandle::MIN, false, false));
    let mut frame = read_frame(&mut peer).await?;
    let mut request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    let command_type = oteryn_session::container_batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE;
    assert_eq!(request.command_type, command_type);
    let mut sequence = 42;
    if confirm {
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                sequence,
                request.command_id,
                wire::CommandStatus::Accepted,
                &Reply::Preview(3).encode(),
            )?,
        )
        .await?;
        while !matches!(
            link.managed_move_status(1),
            Some(Status::Preview { stacks: 3, .. })
        ) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(link.managed_move(1, ItemHandle::MIN, false, true));
        frame = read_frame(&mut peer).await?;
        request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(request.command_type, command_type);
        sequence += 1;
    }
    let body = if confirm {
        Reply::Preview(3)
    } else {
        Reply::Committed(3)
    };
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            sequence,
            request.command_id,
            wire::CommandStatus::Accepted,
            &body.encode(),
        )?,
    )
    .await?;
    let terminal = tokio::time::timeout(Duration::from_secs(1), task).await;
    assert!(
        terminal.is_ok(),
        "wrong-action accepted managed move must end play"
    );
    terminal??;
    let status = crate::bevy_shell::offline_training_logout_status(link)?;
    assert_eq!(
        status.contains("Check both locations before moving the item again."),
        confirm,
        "{status:?}"
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn legacy_activity_snapshot_uses_destination_diagnostic() -> Result<(), Error> {
    scenario(activity_diagnostic(false, false))
}

#[cfg(bevy_shell)]
#[test]
fn activity_barrier_uses_destination_diagnostic() -> Result<(), Error> {
    scenario(activity_diagnostic(true, false))
}

#[cfg(bevy_shell)]
#[test]
fn activity_acknowledgement_uses_destination_diagnostic() -> Result<(), Error> {
    scenario(activity_diagnostic(true, true))
}

#[cfg(bevy_shell)]
async fn activity_diagnostic(requires_ack: bool, after_ack: bool) -> Result<(), Error> {
    let caps = [
        6,
        wire::connection_trace::CAPABILITY_CONNECTION_TRACE_V1,
        117,
    ];
    let (link, mut peer, task) = crate::play::PlayLink::fixture_start_wire(&caps).await?;
    write_activity_handoff(&mut peer, &caps, requires_ack, after_ack.then_some(0)).await?;
    if after_ack {
        let frame = oteryn_session::read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(2)?;
        assert_eq!(
            (command.command_type, command.command_id),
            (wire::activity_scope::COMMAND_TYPE_ACTIVITY_SCOPE_ACK, 1)
        );
    }
    let error = FoundationProtocolError::MalformedFrame;
    write_frame(
        &mut peer,
        &wire::encode_protocol_error_with_trace(error, 2, &id(0xcd))?,
    )
    .await?;
    task.await?;
    let status = crate::bevy_shell::offline_training_logout_status(link)?;
    assert!(
        status.contains("Server error 1001. Connection trace cdcdcdcdcdcd70cd80cdcdcdcdcdcdcd."),
        "activity destination diagnostic missing from {status:?}"
    );
    Ok(())
}
#[cfg(bevy_shell)]
async fn write_activity_handoff(
    peer: &mut tokio::io::DuplexStream,
    caps: &[u32],
    requires_ack: bool,
    destination_sequence: Option<u64>,
) -> Result<(), Error> {
    use wire::{
        DomainSnapshot,
        activity_scope::{self, ActivityScope, ActivityScopeSnapshot},
        world_spatial_entities as spatial,
    };
    let scope = ActivityScopeSnapshot {
        handoff: id(30),
        source_session: id(1),
        session: id(2),
        scope: ActivityScope::Instance {
            world: id(20),
            instance: id(31),
        },
        scope_generation: 2,
        connection_generation: 2,
        lease_generation: 2,
        selection: caps.to_vec(),
        requires_ack,
    };
    let encode = |scope: &ActivityScopeSnapshot| {
        activity_scope::encode_activity_scope(scope).map_err(|error| format!("{error:?}"))
    };
    for frame in wire::encode_single_chunk_snapshot(
        1,
        2,
        41,
        &[DomainSnapshot {
            domain_id: 99,
            revision: 1,
            snapshot_type: 1,
            payload: &encode(&scope)?,
        }],
    )? {
        write_frame(peer, &frame).await?;
    }
    if let Some(sequence) = destination_sequence {
        let scope = ActivityScopeSnapshot {
            requires_ack: false,
            ..scope.clone()
        };
        let position = wire::world_spatial::ActorPosition {
            x: 102,
            y: 200,
            floor: 7,
        };
        let own_identity = id(4);
        let world = spatial::encode_world_spatial_entities_snapshot(
            &spatial::WorldSpatialEntitiesSnapshot {
                content_generation: [1; 32],
                actor_position: position,
                own_identity,
                entities: vec![spatial::WorldSpatialEntity {
                    entity: spatial::EntityRef {
                        identity: own_identity,
                        generation: 1,
                    },
                    position,
                    kind: spatial::EntityKind::Player,
                    motion: None,
                    display_name: None,
                    detail: spatial::EntityDetail::Actor {
                        direction: wire::world_spatial::StepDirection::South,
                        appearance_ref: 0,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        let payload = encode(&scope)?;
        let inventory = wire::item_view::encode_character_inventory(&Default::default())
            .map_err(|error| format!("{error:?}"))?;
        let container = wire::item_view::encode_open_container(&Default::default())
            .map_err(|error| format!("{error:?}"))?;
        let mut domains = vec![
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &world,
            },
            DomainSnapshot {
                domain_id: 2,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            },
            DomainSnapshot {
                domain_id: 99,
                revision: 2,
                snapshot_type: 1,
                payload: &payload,
            },
        ];
        if caps.contains(&4) {
            domains.extend(
                [(9, &inventory), (11, &container)].map(|(domain_id, payload)| DomainSnapshot {
                    domain_id,
                    revision: 1,
                    snapshot_type: 1,
                    payload,
                }),
            );
        }
        for frame in wire::encode_single_chunk_snapshot(2, 1, sequence, &domains)? {
            write_frame(peer, &frame).await?;
        }
    }
    Ok(())
}
#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub(crate) async fn fixture_start_wire(
        caps: &[u32],
    ) -> Result<(Self, tokio::io::DuplexStream, tokio::task::JoinHandle<()>), Error> {
        let (session, peer) = wire_admission(1, caps, None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        Ok((link, peer, task))
    }
}

#[cfg(bevy_shell)]
#[test]
fn issued_move_advice_survives_a_committed_activity_handoff_without_replay() -> Result<(), Error> {
    use oteryn_client_ui::inventory::movement::DragItem;
    use oteryn_session::read_frame;
    use std::{num::NonZeroU64, time::Duration};
    scenario(async {
        let caps = [4, 6, 21, 117];
        let (link, mut peer, task) = crate::play::PlayLink::fixture_start_wire(&caps).await?;
        while link.inventory_panel().inventory.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(link.item_drag_begin(DragItem {
            handle: NonZeroU64::MIN,
            count: 1,
            equipped: false
        }));
        link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::MainBackpack));
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            9
        );
        write_activity_handoff(&mut peer, &caps, false, Some(1)).await?;
        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(101, 200), 7, &[])?;
        while link.item_movement().pending
            || super::super::mailbox::lock(&link.mailbox).world_input_blocked()
        {
            super::lane01_marks_tests::tick(&mut view, &link)?;
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        super::lane01_marks_tests::tick(&mut view, &link)?;
        link.request_logout();
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(2)?;
        assert_eq!(
            (command.command_type, command.command_id),
            (23, 1),
            "destination must never replay the move"
        );
        let body = wire::logout::encode_logout_result(wire::logout::LogoutResult::Accepted)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                2,
                2,
                command.command_id,
                wire::CommandStatus::Accepted,
                &body,
            )?,
        )
        .await?;
        task.await?;
        let status = crate::bevy_shell::offline_training_logout_status(link)?;
        assert!(status.contains("Logged out."));
        assert!(
            status.contains("Check both locations before moving the item again."),
            "handoff lost issued-move advice: {status:?}"
        );
        Ok(())
    })
}
