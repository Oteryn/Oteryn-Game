use super::{
    lane01_marks_tests::{Error, container_wire, scenario},
    run_session,
};
use crate::play::{PlayLink, play_channel, tests::tests_audit::wire_admission};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_protocol_oteryn::{self as wire, item_view};
use oteryn_session::{CommandStatus, ItemHandle, ItemMoveDestination, read_frame, write_frame};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

const ADVICE: &str = "Check both locations before moving the item again.";

async fn expect_move(
    peer: &mut DuplexStream,
    source: ItemHandle,
    destination: ItemMoveDestination,
    count: Option<u32>,
) -> Result<u64, Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, 9);
    let (intent, actual_count) = item_view::decode_item_move_intent_with_count_for(
        command.payload,
        item_view::ItemMoveSelection {
            container_tree: true,
            ..Default::default()
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        (intent.source, intent.destination, actual_count),
        (source, destination, count)
    );
    Ok(command.command_id)
}

async fn accept(
    peer: &mut DuplexStream,
    sequence: u64,
    command: u64,
    body: &[u8],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, command, CommandStatus::Accepted, body)?,
    )
    .await?;
    Ok(())
}

async fn no_frame(peer: &mut DuplexStream) {
    assert!(
        tokio::time::timeout(Duration::from_millis(150), read_frame(peer))
            .await
            .is_err(),
        "a competing move emitted a wire frame"
    );
}

fn advice(link: PlayLink, prefix: Option<&str>) -> Result<(), Error> {
    let status = crate::play::test_window::offline_training_logout_status(link)?;
    assert_eq!(
        status.matches(ADVICE).count(),
        1,
        "issued move lost its advice: {status:?}"
    );
    if let Some(prefix) = prefix {
        assert!(
            status.contains(prefix),
            "confirmed prefix missing from {status:?}"
        );
    }
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn counted_move_loses_the_exact_counted_write() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6, 12, 14, 61], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while link.inventory_panel().inventory.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(link.item_drag_begin(DragItem {
            handle: ItemHandle::MIN,
            count: 5,
            equipped: false
        }));
        link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
        assert!(link.item_movement().prompt.is_some());
        link.item_move_confirm(Some(2));
        expect_move(
            &mut peer,
            ItemHandle::MIN,
            ItemMoveDestination::MainBackpack,
            Some(2),
        )
        .await?;
        drop(peer);
        task.await?;
        advice(link, None)
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn direct_container_move_loses_the_bound_parent_write() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14]).await?;
        let mut views = link.container_panel().views.ok_or("source views")?;
        views.views[0].parent_handle = Some(ItemHandle::MAX);
        let item = views.views[0].entries[0].handle;
        let body = wire::container_tree::encode_container_views(&views)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 42, 14, 2, 3, 1, &body)?,
        )
        .await?;
        while link.container_panel().views.as_ref() != Some(&views) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        link.container_move_to_parent(0, ItemHandle::MIN, item, ItemHandle::MAX);
        expect_move(
            &mut peer,
            item,
            ItemMoveDestination::Container(ItemHandle::MAX, None),
            None,
        )
        .await?;
        drop(peer);
        task.await?;
        advice(link, None)
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn browse_move_loses_the_browse_write() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14, 18, 230]).await?;
        let item = link.container_panel().views.ok_or("source views")?.views[0].entries[0].handle;
        link.browse_field_move(item, ItemMoveDestination::MainBackpack);
        expect_move(&mut peer, item, ItemMoveDestination::MainBackpack, None).await?;
        drop(peer);
        task.await?;
        advice(link, None)
    })
}

#[derive(Clone, Copy)]
enum BulkRoute {
    Filtered,
    Loaded,
    All,
    MoveContents,
}

#[cfg_attr(not(bevy_shell), test)]
pub fn filtered_bulk_loss_keeps_only_the_confirmed_prefix() -> Result<(), Error> {
    scenario(bulk_loss(BulkRoute::Filtered, false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn loaded_bulk_loss_keeps_only_the_confirmed_prefix() -> Result<(), Error> {
    scenario(bulk_loss(BulkRoute::Loaded, false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn bound_move_all_loss_keeps_only_the_confirmed_prefix() -> Result<(), Error> {
    scenario(bulk_loss(BulkRoute::All, false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn legacy_move_contents_loss_keeps_only_the_confirmed_prefix() -> Result<(), Error> {
    scenario(bulk_loss(BulkRoute::MoveContents, false))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn zero_byte_bulk_failure_reports_the_confirmed_prefix_at_play_end() -> Result<(), Error> {
    scenario(bulk_loss(BulkRoute::All, true))
}

async fn bulk_loss(route: BulkRoute, zero_byte_failure: bool) -> Result<(), Error> {
    use wire::container_tree::{CAPABILITY_CONTAINER_PAGES_V1, ContainerPage};
    let caps = [4, 6, 12, 14, CAPABILITY_CONTAINER_PAGES_V1];
    let (link, mut peer, task) = container_wire(&caps).await?;
    let views = link.container_panel().views.ok_or("source views")?;
    let source = &views.views[0];
    let destination = &views.views[1];
    let mut sequence = 42;
    let submitted = match route {
        BulkRoute::Filtered => link.container_move_filtered_bound(source, destination, |entry| {
            entry.handle != source.entries[0].handle
        }),
        BulkRoute::All => link.container_move_all_bound(source, destination),
        BulkRoute::MoveContents => {
            assert!(link.container_activate(0));
            link.container_move_all(1)
        }
        BulkRoute::Loaded => {
            assert!(link.container_load_contents_page(source, 0));
            let frame = read_frame(&mut peer).await?;
            let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            let seek = wire::container_tree::ContainerSeek::decode(command.payload)
                .ok_or("contents seek")?;
            assert_eq!((seek.view_id, seek.offset), (0, 0));
            let page = ContainerPage {
                offset: 0,
                total: u16::try_from(source.entries.len())?,
                page_size: seek.page_size,
            };
            accept(&mut peer, sequence, command.command_id, &page.encode()).await?;
            sequence += 1;
            let body = wire::container_tree::encode_container_views(&views)
                .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, sequence, 14, 2, 3, 1, &body)?,
            )
            .await?;
            sequence += 1;
            while link.container_panel().contents_page(source) != Some(page) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            link.container_move_loaded_bound(source, destination, page, &source.entries, |_| true)
        }
    };
    assert!(submitted);
    let first_index = usize::from(matches!(route, BulkRoute::Filtered));
    let target = ItemMoveDestination::Container(destination.container_handle, None);
    let first = expect_move(&mut peer, source.entries[first_index].handle, target, None).await?;
    let moved = item_view::encode_item_move_result(item_view::ItemMoveOutcome::Moved)
        .map_err(|error| format!("{error:?}"))?;
    accept(&mut peer, sequence, first, &moved).await?;
    if zero_byte_failure {
        // This current-thread peer closes after making the first result readable and
        // before the worker can poll the second write. DuplexStream rejects that write
        // with BrokenPipe and no bytes once its peer is dropped.
        drop(peer);
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(
            !status.contains(ADVICE),
            "an unwritten child is certain: {status:?}"
        );
        assert!(
            status.contains("Moved 1. 2 remaining."),
            "play end lost the confirmed bulk prefix: {status:?}"
        );
        return Ok(());
    }
    expect_move(
        &mut peer,
        source.entries[first_index + 1].handle,
        target,
        None,
    )
    .await?;
    peer.shutdown().await?;
    task.await?;
    assert_eq!(
        peer.read(&mut [0]).await?,
        0,
        "bulk emitted bytes after the unresolved member"
    );
    let prefix = if first_index == 1 {
        "Moved 1. 1 remaining."
    } else {
        "Moved 1. 2 remaining."
    };
    advice(link, Some(prefix))
}

async fn managed_preview(link: &PlayLink, peer: &mut DuplexStream) -> Result<(), Error> {
    use crate::play::feature_0602_managed_container_move::protocol::Status;
    use wire::container_batch::{COMMAND_TYPE_MANAGED_CONTAINER_MOVE, Reply, Request};
    assert!(link.managed_move(1, ItemHandle::MIN, false, false));
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_MANAGED_CONTAINER_MOVE);
    assert_eq!(
        Request::decode(command.payload),
        Some(Request::Preview {
            source: ItemHandle::MIN,
            recursive: false
        })
    );
    accept(
        peer,
        42,
        command.command_id,
        &Reply::Preview(3).encode().ok_or("valid preview reply")?,
    )
    .await?;
    while !matches!(
        link.managed_move_status(1),
        Some(Status::Preview { stacks: 3, .. })
    ) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(())
}

async fn read_confirm(peer: &mut DuplexStream) -> Result<u64, Error> {
    use wire::container_batch::{COMMAND_TYPE_MANAGED_CONTAINER_MOVE, Request};
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, COMMAND_TYPE_MANAGED_CONTAINER_MOVE);
    assert!(matches!(
        Request::decode(command.payload),
        Some(Request::Confirm { .. })
    ));
    Ok(command.command_id)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn managed_confirm_loses_the_issued_confirmation() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14, 98, 602]).await?;
        managed_preview(&link, &mut peer).await?;
        assert!(link.managed_move(1, ItemHandle::MIN, false, true));
        read_confirm(&mut peer).await?;
        drop(peer);
        task.await?;
        advice(link, None)
    })
}

#[test]
fn single_and_managed_senders_cannot_overtake_issued_bulk() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14, 98, 602]).await?;
        managed_preview(&link, &mut peer).await?;
        assert!(link.container_activate(0));
        assert!(link.container_move_all(1));
        let views = link.container_panel().views.ok_or("source views")?;
        let item = views.views[0].entries[0].handle;
        let target = ItemMoveDestination::Container(ItemHandle::MAX, None);
        let command = expect_move(&mut peer, item, target, None).await?;
        assert!(!link.managed_move(1, ItemHandle::MIN, false, true));
        if link.item_drag_begin(DragItem {
            handle: item,
            count: 1,
            equipped: false,
        }) {
            link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
        }
        let denied = item_view::encode_item_move_result(item_view::ItemMoveOutcome::NotOwner)
            .map_err(|error| format!("{error:?}"))?;
        accept(&mut peer, 43, command, &denied).await?;
        no_frame(&mut peer).await;
        assert!(!link.item_movement().pending);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn single_browse_and_bulk_senders_cannot_overtake_managed_confirm() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14, 18, 98, 230, 602]).await?;
        managed_preview(&link, &mut peer).await?;
        assert!(link.managed_move(1, ItemHandle::MIN, false, true));
        let command = read_confirm(&mut peer).await?;
        assert!(link.container_activate(0));
        assert!(!link.container_move_all(1));
        let item = link.container_panel().views.ok_or("source views")?.views[0].entries[0].handle;
        if link.item_drag_begin(DragItem {
            handle: item,
            count: 1,
            equipped: false,
        }) {
            link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
        }
        link.browse_field_move(item, ItemMoveDestination::MainBackpack);
        accept(
            &mut peer,
            43,
            command,
            &wire::container_batch::Reply::Committed(3)
                .encode()
                .ok_or("valid committed reply")?,
        )
        .await?;
        no_frame(&mut peer).await;
        assert_eq!(
            link.managed_move_status(1),
            Some(crate::play::feature_0602_managed_container_move::protocol::Status::Moved(3))
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

fn single_move(link: &PlayLink) {
    assert!(link.item_drag_begin(DragItem {
        handle: ItemHandle::MIN,
        count: 1,
        equipped: false
    }));
    link.item_drag_drop(Some(ItemMoveDestination::MainBackpack));
}

async fn barrier(peer: &mut DuplexStream) -> Result<(), Error> {
    write_frame(peer, &wire::encode_liveness_probe(1, 1)?).await?;
    let frame = read_frame(peer).await?;
    assert_eq!(
        wire::decode_wire_envelope(&frame)?
            .liveness_ack(1)?
            .probe_id,
        1
    );
    Ok(())
}

#[test]
fn unselected_ground_drop_is_unavailable_without_ending_play() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        barrier(&mut peer).await?;
        assert!(link.item_drag_begin(DragItem {
            handle: ItemHandle::MIN,
            count: 1,
            equipped: false,
        }));
        link.item_drag_drop(Some(ItemMoveDestination::Ground(
            item_view::WorldTilePosition {
                x: 101,
                y: 200,
                floor: 7,
            },
        )));
        while link.item_movement().pending {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            link.item_movement().feedback,
            Some("Item movement unavailable for this session"),
            "a ground drop without capability 11 or 12 must release as unavailable"
        );
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 2)?).await?;
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            2
        );
        assert!(!task.is_finished());
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[test]
fn held_browse_move_is_visible_after_logout_refusal() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task) = container_wire(&[4, 6, 12, 14, 18, 21, 230]).await?;
        let item = link.container_panel().views.ok_or("source views")?.views[0].entries[0].handle;
        link.browse_field_move(item, ItemMoveDestination::MainBackpack);
        let command = expect_move(&mut peer, item, ItemMoveDestination::MainBackpack, None).await?;
        link.request_logout();
        let moved = item_view::encode_item_move_result(item_view::ItemMoveOutcome::Moved)
            .map_err(|error| format!("{error:?}"))?;
        accept(&mut peer, 42, command, &moved).await?;
        let frame = read_frame(&mut peer).await?;
        let logout = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(logout.command_type, 23);
        let busy = wire::logout::encode_logout_result(wire::logout::LogoutResult::Busy)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 43, logout.command_id, CommandStatus::Rejected, &busy)?,
        )
        .await?;
        while link.logout_pending() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let panel = link.browse_field_panel();
        assert!(!panel.pending);
        assert_eq!(panel.feedback.as_deref(), Some("Item moved"));
        barrier(&mut peer).await?;
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn unselected_item_move_releases_without_a_write_or_notice() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[6], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        barrier(&mut peer).await?;
        single_move(&link);
        // The requested operation must not leave the session terminal or the peer blocked.
        write_frame(&mut peer, &wire::encode_liveness_probe(1, 2)?).await?;
        let frame = read_frame(&mut peer).await?;
        assert_eq!(
            wire::decode_wire_envelope(&frame)?
                .liveness_ack(1)?
                .probe_id,
            2
        );
        no_frame(&mut peer).await;
        assert!(!link.item_movement().pending);
        drop(peer);
        task.await?;
        assert!(!crate::play::test_window::offline_training_logout_status(link)?.contains(ADVICE));
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn closed_move_queue_releases_without_a_write_or_notice() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6], None).await?;
        let (link, commands, _outbox) = play_channel();
        drop(commands);
        single_move(&link);
        assert!(!link.item_movement().pending);
        no_frame(&mut peer).await;
        drop(session?);
        assert!(!crate::play::test_window::offline_training_logout_status(link)?.contains(ADVICE));
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn wrong_move_reply_id_never_settles_as_definitive() -> Result<(), Error> {
    scenario(async {
        let (session, mut peer) = wire_admission(1, &[4, 6], None).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        while link.inventory_panel().inventory.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        single_move(&link);
        let id = expect_move(
            &mut peer,
            ItemHandle::MIN,
            ItemMoveDestination::MainBackpack,
            None,
        )
        .await?;
        let body = item_view::encode_item_move_result(item_view::ItemMoveOutcome::Moved)
            .map_err(|error| format!("{error:?}"))?;
        accept(&mut peer, 41, id + 1, &body).await?;
        task.await?;
        advice(link, None)
    })
}

async fn logout_with_held_move(
    outcome: item_view::ItemMoveOutcome,
) -> Result<(PlayLink, DuplexStream, tokio::task::JoinHandle<()>, u64), Error> {
    let (session, mut peer) = wire_admission(1, &[4, 6, 21], None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while link.inventory_panel().inventory.is_none() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    single_move(&link);
    let id = expect_move(
        &mut peer,
        ItemHandle::MIN,
        ItemMoveDestination::MainBackpack,
        None,
    )
    .await?;
    link.request_logout();
    let body = item_view::encode_item_move_result(outcome).map_err(|error| format!("{error:?}"))?;
    accept(&mut peer, 41, id, &body).await?;
    let frame = read_frame(&mut peer).await?;
    let logout = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!((logout.command_type, logout.command_id), (23, id + 1));
    assert!(
        link.item_movement().pending,
        "the issued move must stay bound during logout"
    );
    assert!(link.item_movement().feedback.is_none());
    Ok((link, peer, task, id + 1))
}

#[cfg_attr(not(bevy_shell), test)]
pub fn held_move_refusal_settles_after_logout_refusal() -> Result<(), Error> {
    scenario(async {
        let outcome = item_view::ItemMoveOutcome::NotOwner;
        let (link, mut peer, task, logout) = logout_with_held_move(outcome).await?;
        let body = wire::logout::encode_logout_result(wire::logout::LogoutResult::Busy)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 42, logout, CommandStatus::Rejected, &body)?,
        )
        .await?;
        while link.logout_pending() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let expected = oteryn_client_runtime::inventory::feedback(Some(
            oteryn_client_runtime::inventory::MoveResponse {
                outcome,
                detail: None,
            },
        ));
        let movement = link.item_movement();
        assert!(!movement.pending);
        assert_eq!(movement.feedback, Some(expected));
        no_frame(&mut peer).await;
        drop(peer);
        task.await?;
        assert!(!crate::play::test_window::offline_training_logout_status(link)?.contains(ADVICE));
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn held_definitive_move_survives_logout_transport_loss() -> Result<(), Error> {
    scenario(async {
        let (link, peer, task, _) =
            logout_with_held_move(item_view::ItemMoveOutcome::Moved).await?;
        drop(peer);
        task.await?;
        assert!(!link.item_movement().pending);
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(status.contains("The connection closed before logout was confirmed."));
        assert!(
            !status.contains(ADVICE),
            "definitive move evidence must survive retirement: {status:?}"
        );
        assert!(
            status.contains("Item moved"),
            "play end lost the confirmed move: {status:?}"
        );
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_held_move_survives_busy_then_eof_before_a_frame() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, logout) =
            logout_with_held_move(item_view::ItemMoveOutcome::Moved).await?;
        let body = wire::logout::encode_logout_result(wire::logout::LogoutResult::Busy)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(1, 42, logout, CommandStatus::Rejected, &body)?,
        )
        .await?;
        drop(peer);
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(status.contains("Item moved"), "{status}");
        Ok(())
    })
}

#[cfg_attr(not(bevy_shell), test)]
pub fn rem01c_revoked_unwritten_bulk_child_keeps_the_confirmed_prefix() -> Result<(), Error> {
    use crate::combat_input::PlayCommand;
    use crate::play::mailbox::logout::ExchangeReply;
    use oteryn_client_runtime::inventory::MoveResponse;
    scenario(async {
        let (source_link, peer, task) = container_wire(&[4, 6, 12, 14]).await?;
        let views = source_link
            .container_panel()
            .views
            .ok_or("container views")?;
        drop(peer);
        task.await?;

        let (link, mut commands, outbox) = play_channel();
        outbox.container_initialize_with_house_capacity(Some(views.clone()), false);
        assert!(link.container_move_all_bound(&views.views[0], &views.views[1]));
        let PlayCommand::RegisteredExchange { epoch, serial } = commands.try_recv()? else {
            return Err("first bulk marker missing".into());
        };
        let first = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("first bulk move")?;
        assert!(first.progress.fixture_first_write(10, 7));
        outbox.hold_registered_reply(
            first.id,
            Ok(ExchangeReply::ItemMove {
                command_id: 7,
                response: MoveResponse {
                    outcome: item_view::ItemMoveOutcome::Moved,
                    detail: None,
                },
            }),
        )?;
        let (ended, child) = outbox.publish_exchange_reply_and_next(first.id);
        assert!(!ended);
        let child = child.ok_or("worker did not take the next bulk move")?;
        link.request_logout();
        assert!(!child.progress.fixture_first_write(10, 8));
        assert!(matches!(commands.try_recv()?, PlayCommand::Logout));
        outbox.accepted_logout_request();
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(status.contains("Moved 1. 2 remaining."), "{status}");
        Ok(())
    })
}
