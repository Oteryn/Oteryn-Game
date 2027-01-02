use super::{
    lane01_marks_tests::{Error, scenario},
    run_session,
};
use crate::play::{play_channel, tests::tests_audit::wire_admission};
use oteryn_protocol_oteryn::{self as wire, FoundationProtocolError};
use oteryn_session::write_frame;

#[cfg(bevy_shell)]
use super::lane01_activity_tests::write_activity_handoff;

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
        let (replacement, mut peer) = wire_admission(2, &[3, 4, 6, 18, 451], None).await?;
        let (_sender, commands) = tokio::sync::mpsc::unbounded_channel();
        let attempted = tokio::spawn(run_session(replacement?, commands, outbox.clone()));
        let frame = oteryn_session::read_frame(&mut peer).await;
        assert!(
            matches!(frame, Err(oteryn_session::SessionError::Io(ref error)) if error.kind() == std::io::ErrorKind::UnexpectedEof),
            "admission on the ended mailbox must close before sending a command"
        );
        attempted.await?;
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
#[cfg_attr(not(bevy_shell), test)]
pub fn idle_server_diagnostic_reaches_login_with_the_validated_trace() -> Result<(), Error> {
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
        let status = crate::play::test_window::offline_training_logout_status(link)?;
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
#[cfg_attr(not(bevy_shell), test)]
pub fn pending_logout_preserves_a_command_path_diagnostic_without_trace() -> Result<(), Error> {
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
        let status = crate::play::test_window::offline_training_logout_status(link)?;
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
#[cfg_attr(not(bevy_shell), test)]
pub fn house_destination_protocol_error_reaches_login_with_destination_trace() -> Result<(), Error>
{
    house_destination_fault(false, false)
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_house_ack_survives_destination_snapshot_fault() -> Result<(), Error> {
    house_destination_fault(true, false)
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_destination_protocol_error_instead_of_chunk_reaches_login() -> Result<(), Error> {
    house_destination_fault(false, true)
}

#[cfg(bevy_shell)]
fn house_destination_fault(expect_transfer: bool, during_body: bool) -> Result<(), Error> {
    use oteryn_session::property_services::house_transfer as house;
    use std::time::Duration;
    let mut cases = vec![(2, false), (3, false)];
    if expect_transfer {
        cases.push((2, true));
    }
    for (destination_generation, exit) in cases {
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
            use oteryn_client_ui::house_transfer::Intent;
            link.house_transfer_request(if exit { Intent::Exit } else { Intent::Enter });
            let frame = oteryn_session::read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, house::COMMAND_TYPE_HOUSE_TRANSFER);
            let ack = house::encode_house_transfer_ack(&house::HouseTransferAck {
                transfer: id(9),
                session: id(5),
                world: id(20),
                channel: id(21),
                house: (!exit).then(|| key.into()),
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
            if during_body {
                let begin = wire::encode_single_chunk_snapshot(
                    2,
                    1,
                    1,
                    &[wire::DomainSnapshot {
                        domain_id: 1,
                        revision: 1,
                        snapshot_type: 1,
                        payload: &[1],
                    }],
                )?
                .into_iter()
                .next()
                .ok_or("snapshot begin")?;
                write_frame(&mut peer, &begin).await?;
            }
            let error = FoundationProtocolError::MalformedFrame;
            write_frame(
                &mut peer,
                &wire::encode_protocol_error_with_trace(error, destination_generation, &id(0xcd))?,
            )
            .await?;
            task.await?;
            let status = crate::play::test_window::offline_training_logout_status(link)?;
            assert_eq!(
                status.contains(&format!(
                    "Server error {}. Connection trace {}.",
                    error.code(),
                    "cdcdcdcdcdcd70cd80cdcdcdcdcdcdcd"
                )),
                destination_generation == 2,
                "only a validated House destination terminal error supplies diagnostics: {status:?}"
            );
            if expect_transfer {
                let destination = if exit { "Channel at 102,200,7" } else { key };
                assert!(
                    status.contains("Transfer committed") && status.contains(destination),
                    "{status}"
                );
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
pub(super) fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn live_force_disconnect_commits_unconfirmed_logout() -> Result<(), Error> {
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
#[cfg_attr(not(bevy_shell), test)]
pub fn managed_preview_with_committed_body_is_fatal_without_move_advice() -> Result<(), Error> {
    scenario(managed_wrong_action(false))
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn managed_confirm_with_preview_body_is_fatal_with_move_advice() -> Result<(), Error> {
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
                &Reply::Preview(3).encode().ok_or("valid preview reply")?,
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
            &body.encode().ok_or("valid reply")?,
        )?,
    )
    .await?;
    let terminal = tokio::time::timeout(Duration::from_secs(1), task).await;
    assert!(
        terminal.is_ok(),
        "wrong-action accepted managed move must end play"
    );
    terminal??;
    let status = crate::play::test_window::offline_training_logout_status(link)?;
    assert_eq!(
        status.contains("Check both locations before moving the item again."),
        confirm,
        "{status:?}"
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn legacy_activity_snapshot_uses_destination_diagnostic() -> Result<(), Error> {
    scenario(activity_diagnostic(false, false))
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn activity_barrier_uses_destination_diagnostic() -> Result<(), Error> {
    scenario(activity_diagnostic(true, false))
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn activity_acknowledgement_uses_destination_diagnostic() -> Result<(), Error> {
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
    write_activity_handoff(&mut peer, &caps, requires_ack, after_ack.then_some(0), 41).await?;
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
    let status = crate::play::test_window::offline_training_logout_status(link)?;
    assert!(
        status.contains("Server error 1001. Connection trace cdcdcdcdcdcd70cd80cdcdcdcdcdcdcd."),
        "activity destination diagnostic missing from {status:?}"
    );
    Ok(())
}
#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    pub async fn fixture_start_wire(
        caps: &[u32],
    ) -> Result<(Self, tokio::io::DuplexStream, tokio::task::JoinHandle<()>), Error> {
        let (session, peer) = wire_admission(1, caps, None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        Ok((link, peer, task))
    }
}

#[cfg(bevy_shell)]
#[cfg_attr(not(bevy_shell), test)]
pub fn issued_move_advice_survives_a_committed_activity_handoff_without_replay() -> Result<(), Error>
{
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
        write_activity_handoff(&mut peer, &caps, false, Some(1), 41).await?;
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
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(status.contains("Logged out."));
        assert!(
            status.contains("Check both locations before moving the item again."),
            "handoff lost issued-move advice: {status:?}"
        );
        Ok(())
    })
}

#[test]
fn rem01c_held_quest_titles_survive_logout_refusal() -> Result<(), Error> {
    use oteryn_session::read_frame;
    use wire::server_info::{COMMAND_TYPE_SERVER_INFO_QUERY, Query, Reply};
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 21, 500], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox.clone()));
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 1)?).await?;
        read_frame(&mut peer).await?;
        outbox.quest_initialize(oteryn_client_runtime::quest_log::QuestState {
            revision: Some(1),
            ..Default::default()
        });
        let frame = read_frame(&mut peer).await?;
        let query = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(query.command_type, COMMAND_TYPE_SERVER_INFO_QUERY);
        assert_eq!(Query::decode(query.payload), Some(Query::Quests));
        link.request_logout();
        let reply = Reply::Quests(vec![(1, "A recovered title".into())])
            .encode()
            .ok_or("titles")?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                query.command_id,
                wire::CommandStatus::Accepted,
                &reply,
            )?,
        )
        .await?;
        let frame = read_frame(&mut peer).await?;
        let logout = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(logout.command_type, 23);
        let busy = wire::logout::encode_logout_result(wire::logout::LogoutResult::Busy)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                42,
                logout.command_id,
                wire::CommandStatus::Rejected,
                &busy,
            )?,
        )
        .await?;
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 2)?).await?;
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            2
        );
        assert_eq!(
            link.quest_panel().titles.get(&1).map(String::as_str),
            Some("A recovered title")
        );
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[test]
fn rem01c_recovered_admission_dispatches_first_stash_read() -> Result<(), Error> {
    use crate::play::{
        feature_0011_world_interaction::protocol::use_receipts::identity,
        session_initialize::BEFORE_ADMISSION_INITIALIZED,
        tests::tests_audit::wire_admission_with_scope,
    };
    use oteryn_session::{
        activity_scope::{ActivityScope, ActivityScopeSnapshot},
        read_frame,
        stash::COMMAND_TYPE_STASH_INTENT,
    };
    scenario(async {
        let caps = [6, 62, 117];
        let scope = ActivityScopeSnapshot {
            handoff: identity(9),
            source_session: identity(8),
            session: identity(1),
            scope: ActivityScope::Instance {
                world: identity(20),
                instance: identity(7),
            },
            scope_generation: 2,
            connection_generation: 1,
            lease_generation: 2,
            selection: caps.to_vec(),
            requires_ack: false,
        };
        let (session, mut peer) = wire_admission_with_scope(1, &caps, None, Some(scope)).await?;
        let (link, commands, outbox) = play_channel();
        let link = std::sync::Arc::new(link);
        let opening = link.clone();
        BEFORE_ADMISSION_INITIALIZED.with(|hook| {
            hook.replace(Some(Box::new(move || opening.open_stash())));
        });
        let task = tokio::spawn(run_session(session?, commands, outbox));
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 1)?).await?;
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            1
        );

        let mut view =
            crate::play::PlayView::new(oteryn_renderer::TileCoord::new(101, 200), 7, &[])?;
        super::lane01_marks_tests::tick(&mut view, &link)?;
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 2)?).await?;
        let frame = read_frame(&mut peer).await?;
        let envelope = wire::decode_wire_envelope(&frame)?;
        // The idle read can answer the probe before the command loop resumes.
        let frame = if envelope.message_type() == wire::MessageType::LivenessAck {
            tokio::time::timeout(std::time::Duration::from_secs(2), read_frame(&mut peer))
                .await
                .map_err(|_| "recovered admission lost the first Stash read")??
        } else {
            frame
        };
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            COMMAND_TYPE_STASH_INTENT,
        );
        drop(peer);
        task.await?;
        Ok(())
    })
}

/// Admission refuses steps until it is initialized. A direct request in that window is not queued,
/// so its caller must not wait for an answer; an arrow stays with the view and goes out afterwards.
#[test]
fn step_during_admission_is_refused_and_the_arrow_is_sent_afterwards() -> Result<(), Error> {
    use crate::{input::StepDir, play::session_initialize::BEFORE_ADMISSION_INITIALIZED};
    use oteryn_session::read_frame;
    use std::time::Duration;
    use wire::world_spatial::{StepDisposition, encode_step_result};
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6], None).await?;
        let (link, commands, outbox) = play_channel();
        let link = std::sync::Arc::new(link);
        let start = oteryn_renderer::TileCoord::new(101, 200);
        let mut view = crate::play::PlayView::new(start, 7, &[])?;

        // The shell closes admission before it hands the link out, so an early arrow meets it.
        outbox.begin_exchange_admission();
        view.arrow(StepDir::East);
        super::lane01_marks_tests::tick(&mut view, &link)?;
        assert!(
            !view.in_flight,
            "a refused arrow must not wait for an answer"
        );
        assert_eq!(
            view.steps.wanted,
            Some(StepDir::East),
            "a refused arrow must stay wanted"
        );

        // Force a direct request into the window that a parallel worker can otherwise hit.
        let (answer, accepted) = std::sync::mpsc::channel();
        let early = link.clone();
        BEFORE_ADMISSION_INITIALIZED.with(|hook| {
            hook.replace(Some(Box::new(move || {
                let _ = answer.send(early.try_ordered_step(StepDir::North));
            })));
        });
        let task = tokio::spawn(run_session(session?, commands, outbox));
        assert!(
            tokio::time::timeout(Duration::from_secs(1), read_frame(&mut peer))
                .await
                .is_err(),
            "a step refused during admission must not reach the wire"
        );
        assert!(!accepted.try_recv()?, "admission must refuse the step");

        super::lane01_marks_tests::tick(&mut view, &link)?;
        let frame = tokio::time::timeout(Duration::from_secs(2), read_frame(&mut peer))
            .await
            .map_err(|_| "the arrow pressed during admission was lost")??;
        let step = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(step.command_type, 1);
        assert_eq!(
            wire::world_spatial::decode_step_intent(step.payload)
                .map_err(oteryn_session::SessionError::WorldSpatial)?,
            wire::world_spatial::StepDirection::East
        );
        let blocked = encode_step_result(StepDisposition::Blocked);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                step.command_id,
                wire::CommandStatus::Accepted,
                &blocked,
            )?,
        )
        .await?;
        tokio::time::timeout(Duration::from_secs(2), async {
            while view.in_flight {
                super::lane01_marks_tests::tick(&mut view, &link)?;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok::<(), Error>(())
        })
        .await??;
        assert_eq!(view.own(), start);
        assert_eq!(view.steps.wanted, None, "the arrow must be sent once");
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn s6fu1_force_disconnect_keeps_house_ack_while_destination_is_pending() -> Result<(), Error> {
    use oteryn_session::{property_services::house_transfer as house, read_frame};
    use std::time::Duration;
    for exit in [false, true] {
        scenario(async move {
            let caps = [6, 21, 86];
            let (session, mut peer) = wire_admission(1, &caps, None).await?;
            let (link, commands, outbox) = play_channel();
            let task = tokio::spawn(run_session(session?, commands, outbox));
            link.set_session_task(task.abort_handle());
            while !link.house_transfer_panel().selected {
                tokio::task::yield_now().await;
            }
            let key = "oteryn:content.house.test";
            link.house_transfer_edit(0, key.into());
            use oteryn_client_ui::house_transfer::Intent;
            link.house_transfer_request(if exit { Intent::Exit } else { Intent::Enter });
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, house::COMMAND_TYPE_HOUSE_TRANSFER);
            let ack = house::encode_house_transfer_ack(&house::HouseTransferAck {
                transfer: id(9),
                session: id(5),
                world: id(20),
                channel: id(21),
                house: (!exit).then(|| key.into()),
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
            // Paused time advances only after the worker has run to its pending snapshot read.
            tokio::time::sleep(Duration::from_millis(1)).await;
            assert!(!task.is_finished());
            link.request_logout();
            let sent = crate::play::mailbox::lock(&link.mailbox)
                .logout_gate()
                .requested_at()
                .ok_or("logout fence")?;
            assert!(link.force_disconnect(sent));
            let status = link.terminal_outcomes();
            let destination = if exit { "Channel at 102,200,7" } else { key };
            assert!(status.contains(destination), "{status:?}");
            assert!(task.await.is_err_and(|error| error.is_cancelled()));
            Ok(())
        })?;
    }
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn s6fu1_confirmed_guild_join_survives_refresh_eof() -> Result<(), Error> {
    use wire::guild;
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 40], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.guild_panel().selected {
            tokio::task::yield_now().await;
        }
        let guild = id(12);
        link.guild_request(oteryn_client_ui::guild::Intent::Join(guild));
        let body = guild::encode_guild_intent_result(&guild::GuildIntentResult {
            code: 1,
            guild,
            revision: Some(2),
        })
        .map_err(|error| format!("{error:?}"))?;
        let frame = oteryn_session::read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, guild::COMMAND_TYPE_GUILD_INTENT);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                command.command_id,
                wire::CommandStatus::Accepted,
                &body,
            )?,
        )
        .await?;
        let frame = oteryn_session::read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            guild::COMMAND_TYPE_GUILD_QUERY
        );
        drop(peer);
        task.await?;
        assert!(link.terminal_outcomes().contains("Guild action accepted"));
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn s6fu1_confirmed_vip_add_survives_refresh_eof() -> Result<(), Error> {
    use wire::vip;
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 43], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.vip_panel().selected {
            tokio::task::yield_now().await;
        }
        link.vip_request(oteryn_client_ui::vip::Intent::Add("Alice".into()));
        let frame = oteryn_session::read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_type, vip::COMMAND_TYPE_VIP_LIST);
        let body = vip::encode_result(1, 2, 0, 0, "").map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                41,
                command.command_id,
                wire::CommandStatus::Accepted,
                &body,
            )?,
        )
        .await?;
        let frame = oteryn_session::read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .client_command(1)?
                .command_type,
            vip::COMMAND_TYPE_VIP_QUERY
        );
        drop(peer);
        task.await?;
        assert!(link.terminal_outcomes().contains("VIP contact added."));
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn s6fu1_confirmed_cast_consent_survives_eof() -> Result<(), Error> {
    use wire::cast::{COMMAND_TYPE_CAST_CONSENT, Message};
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6, 292], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while !link.cast_control_panel().consent_selected {
            tokio::task::yield_now().await;
        }
        link.cast_control_open();
        for (sequence, allowed) in [(41, false), (42, true)] {
            let frame = oteryn_session::read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(command.command_type, COMMAND_TYPE_CAST_CONSENT);
            let payload = Message::ConsentState {
                revision: sequence - 40,
                allowed,
            }
            .encode()
            .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &payload,
                )?,
            )
            .await?;
            if !allowed {
                while !link.cast_control_panel().consent_known {
                    tokio::task::yield_now().await;
                }
                assert!(link.terminal_outcomes().is_empty());
                link.cast_control_request(3);
            }
        }
        drop(peer);
        task.await?;
        assert!(link.terminal_outcomes().contains("Cast consent updated."));
        Ok(())
    })
}
