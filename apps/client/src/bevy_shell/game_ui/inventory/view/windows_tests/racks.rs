use super::*;
use wire::container_tree::{COMMAND_TYPE_CONTAINER_VIEW_SEEK, MAX_CONTAINER_VIEW_ENTRIES};
use wire::item_view::{ItemMoveOutcome, ItemMoveSelection, decode_item_move_intent_for};

#[test]
fn move_contents_twenty_five_stack_rack_loads_both_pages_before_moving() -> Result<(), Error> {
    scenario(|| move_rack(25, false, 25))
}

#[test]
fn move_contents_twenty_stack_rack_uses_one_seek() -> Result<(), Error> {
    scenario(|| move_rack(20, false, 25))
}

#[test]
fn move_contents_rack_retries_rate_limited_tail_without_staling() -> Result<(), Error> {
    scenario(|| move_rack(25, true, 25))
}

#[test]
fn partial_rack_transfer_restores_the_tail_page_without_a_refusal() -> Result<(), Error> {
    scenario(|| move_rack(25, false, 1))
}

async fn move_rack(total: u16, refuse_tail: bool, room: usize) -> Result<(), Error> {
    let all = (101..101 + u64::from(total))
        .map(item)
        .collect::<Result<Vec<_>, _>>()?;
    let destination = (201..201 + (25 - room) as u64)
        .map(item)
        .collect::<Result<Vec<_>, _>>()?;
    let mut views = two_bags(all.clone(), destination)?;
    for view in &mut views.views {
        view.capacity = 25;
    }
    let (mut app, mut peer, task) = fixture(&[49, 446, 606], &Default::default(), &views).await?;
    app.init_resource::<ButtonInput<KeyCode>>();
    super::super::super::bulk::install(&mut app);
    tokio::time::pause();

    activate_named(&mut app, "inventory.container.page.next")?;
    command(&mut peer, COMMAND_TYPE_CONTAINER_VIEW_SEEK, &[4, 12, 0, 12]).await?;
    views.views[0].entries = all[12..all.len().min(24)].to_vec();
    let mut receipt = (1, 1, 1);
    rack_page(&mut peer, &views, &mut receipt, total, 12, 12).await?;
    wait_for_page_result(&mut app).await?;
    assert!(slot(&mut app, all[12]).is_some());
    activate_named(&mut app, "inventory.bulk.open")?;
    app.update();
    activate_named(&mut app, "inventory.bulk.destination")?;

    let width = MAX_CONTAINER_VIEW_ENTRIES as u8;
    for offset in (0..total).step_by(usize::from(width)) {
        let [low, high] = offset.to_le_bytes();
        let payload = [4, low, high, width];
        rack_seek(&mut app, &mut peer, receipt.0, &payload).await?;
        if refuse_tail && offset > 0 {
            let refused_at = tokio::time::Instant::now();
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    receipt.1,
                    receipt.0,
                    wire::CommandStatus::Rejected,
                    &[],
                )?,
            )
            .await?;
            receipt.0 += 1;
            receipt.1 += 1;
            wait_for_page_result(&mut app).await?;
            assert!(!play_link(&app)?.container_panel().page_needs_refresh(4));
            rack_seek(&mut app, &mut peer, receipt.0, &payload).await?;
            assert!(refused_at.elapsed() >= Duration::from_secs(1));
            assert!(!play_link(&app)?.container_panel().page_needs_refresh(4));
        }
        views.views[0].entries = all
            [usize::from(offset)..all.len().min(usize::from(offset) + usize::from(width))]
            .to_vec();
        rack_page(&mut peer, &views, &mut receipt, total, offset, width).await?;
    }

    for (index, expected) in all.iter().enumerate() {
        let frame = poll_frame(&mut app, &mut peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            request.command_type, 9,
            "the next command must move a stack"
        );
        assert_eq!(request.command_id, receipt.0);
        let intent = decode_item_move_intent_for(
            request.payload,
            ItemMoveSelection {
                container_tree: true,
                ..Default::default()
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        assert_eq!(intent.source, expected.handle);
        assert_eq!(
            intent.destination,
            ItemMoveDestination::Container(views.views[1].container_handle, None)
        );
        let outcome = if index < room {
            ItemMoveOutcome::Moved
        } else {
            ItemMoveOutcome::NoRoom
        };
        let result = wire::item_view::encode_item_move_result(outcome)
            .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                receipt.1,
                receipt.0,
                wire::CommandStatus::Accepted,
                &result,
            )?,
        )
        .await?;
        if outcome == ItemMoveOutcome::NoRoom {
            receipt.0 += 1;
            receipt.1 += 1;
            break;
        }
        let remaining = &all[index + 1..];
        // The server clamps the last page when fewer than 21 stacks remain.
        views.views[0].entries = if remaining.len() > usize::from(width) {
            remaining[usize::from(width)..].to_vec()
        } else {
            remaining.to_vec()
        };
        views.views[1].entries.push(*expected);
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                receipt.1 + 1,
                14,
                receipt.2,
                receipt.2 + 1,
                1,
                &rack_bytes(&views)?,
            )?,
        )
        .await?;
        receipt = (receipt.0 + 1, receipt.1 + 2, receipt.2 + 1);
    }
    let offset = if room < all.len() {
        let remaining = &all[room..];
        let total = total - room as u16;
        rack_seek(&mut app, &mut peer, receipt.0, &[4, 0, 0, width]).await?;
        assert_eq!(
            play_link(&app)?.item_movement().feedback,
            Some("There is not enough room")
        );
        views.views[0].entries = remaining[..usize::from(width)].to_vec();
        rack_page(&mut peer, &views, &mut receipt, total, 0, width).await?;

        let restore = rack_seek(&mut app, &mut peer, receipt.0, &[4, width, 0, width]).await;
        assert_rack_page(&mut app, 0, 12, total)?;
        restore?;
        views.views[0].entries = remaining[usize::from(width)..].to_vec();
        rack_page(
            &mut peer,
            &views,
            &mut receipt,
            total,
            u16::from(width),
            width,
        )
        .await?;
        u16::from(width)
    } else {
        0
    };
    let finished = async {
        let mut poll = tokio::time::interval(Duration::from_millis(10));
        loop {
            poll.tick().await;
            app.update();
            let link = play_link(&app)?;
            if !link.item_movement().pending
                && link.container_panel().views.as_ref() == Some(&views)
            {
                return Ok::<(), Error>(());
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(1), finished).await??;
    let unexpected =
        tokio::time::timeout(Duration::from_millis(100), poll_frame(&mut app, &mut peer)).await;
    assert!(
        unexpected.is_err(),
        "the transfer must not issue another seek"
    );
    let remaining = total.saturating_sub(room as u16);
    assert_rack_page(
        &mut app,
        offset,
        if offset == 0 { 12 } else { width },
        remaining,
    )?;
    if offset > 0 {
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == "Page 2/2")
        );
    }
    task.abort();
    Ok(())
}

fn assert_rack_page(app: &mut App, offset: u16, page_size: u8, total: u16) -> Result<(), Error> {
    let panel = play_link(app)?.container_panel();
    assert_eq!(panel.feedback, None);
    assert!(
        !app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Container page request refused"),
    );
    let source = panel
        .views
        .as_ref()
        .and_then(|views| views.views.first())
        .ok_or("rack")?;
    assert_eq!(
        panel.page(source),
        Some(ContainerPage {
            offset,
            page_size,
            total
        })
    );
    Ok(())
}

async fn rack_seek(
    app: &mut App,
    peer: &mut DuplexStream,
    id: u64,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = tokio::time::timeout(Duration::from_secs(2), poll_frame(app, peer))
        .await
        .map_err(|_| format!("missing rack seek at offset {}", payload[1]))??;
    let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(request.command_id, id);
    assert_eq!(request.command_type, COMMAND_TYPE_CONTAINER_VIEW_SEEK);
    assert_eq!(request.payload, payload);
    Ok(())
}

async fn rack_page(
    peer: &mut DuplexStream,
    views: &ContainerViews,
    receipt: &mut (u64, u64, u64),
    total: u16,
    offset: u16,
    page_size: u8,
) -> Result<(), Error> {
    let page = ContainerPage {
        offset,
        total,
        page_size,
    };
    let (id, sequence, revision) = *receipt;
    write_frame(
        peer,
        &wire::encode_command_result(
            1,
            sequence,
            id,
            wire::CommandStatus::Accepted,
            &page.encode(),
        )?,
    )
    .await?;
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            sequence + 1,
            14,
            revision,
            revision + 1,
            1,
            &rack_bytes(views)?,
        )?,
    )
    .await?;
    *receipt = (id + 1, sequence + 2, revision + 1);
    Ok(())
}

pub(super) fn rack_bytes(views: &ContainerViews) -> Result<Vec<u8>, Error> {
    wire::container_tree::encode_container_views_with_house_capacity(views, false, true)
        .map_err(|error| format!("{error:?}").into())
}
