//! Frozen protocol-oteryn frames for a successful partial pickup into an open backpack.
use oteryn_client::play::{play_channel, run_session};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_session::{
    Admission, CharacterId, ItemMoveDestination, Session, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type TestError = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPABILITIES: &[u32] = &[4, 6, 12, 14, 18, 61, 230];

#[test]
fn recorded_partial_browse_pickup_updates_source_and_target_in_one_page_delta()
-> Result<(), TestError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "partial browse pickup thread panicked")?
}

async fn replay() -> Result<(), TestError> {
    let (client, server) = tokio::io::duplex(1 << 16);
    let peer = tokio::spawn(recorded_peer(server));
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&[
                1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, 4,
            ])?,
            admission_material: b"f-i18b-client",
            client_build_id: "f-i18b-fixture",
            supported_capabilities: CAPABILITIES,
            deadline: DEADLINE,
        },
    )
    .await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    let (source, target) = tokio::time::timeout(DEADLINE, async {
        loop {
            let panel = link.browse_field_panel();
            if panel.selected
                && let [source, target] = panel.views.views.as_slice()
            {
                break (source.clone(), target.clone());
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "initial Browse Field and backpack views did not arrive")?;
    let [stack, neighbour] = source.entries.as_slice() else {
        return Err("recording must start with two adjacent coin stacks".into());
    };
    assert_eq!((stack.handle.get(), stack.count.get()), (51, 7));
    assert_eq!((neighbour.handle.get(), neighbour.count.get()), (52, 7));
    assert!(source.browse.is_some());
    assert!(target.browse.is_none());
    assert!(target.entries.is_empty());
    assert!(link.item_drag_begin(DragItem {
        equipped: false,
        handle: stack.handle,
        count: stack.count.get(),
    }));
    link.item_drag_drop(Some(ItemMoveDestination::Container(
        target.container_handle,
        None,
    )));
    assert!(link.item_movement().prompt.is_some());
    link.item_move_confirm(Some(3));

    let panel = tokio::time::timeout(DEADLINE, async {
        loop {
            let panel = link.browse_field_panel();
            if panel.views.views.first().is_some_and(|view| {
                view.entries
                    .first()
                    .is_some_and(|item| item.count.get() == 4)
            }) {
                break panel;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "Browse Field did not apply the recorded pickup page delta")?;
    let [after_source, after_target] = panel.views.views.as_slice() else {
        return Err("the same page delta must retain both open views".into());
    };
    assert_eq!(after_source.browse, source.browse);
    assert_eq!(after_target.container_handle, target.container_handle);
    let [remainder, untouched] = after_source.entries.as_slice() else {
        return Err("the partial move must keep both ground stacks".into());
    };
    assert_eq!(remainder.handle, stack.handle);
    assert_eq!(remainder.count.get(), 4);
    assert_eq!(untouched, neighbour);
    let [picked_up] = after_target.entries.as_slice() else {
        return Err("the carried backpack must contain the split stack".into());
    };
    assert_eq!((picked_up.handle.get(), picked_up.count.get()), (53, 3));
    assert_eq!(picked_up.item_definition_ref, stack.item_definition_ref);
    let movement = link.item_movement();
    assert!(!movement.pending);
    assert_eq!(
        movement.feedback,
        Some(oteryn_client_ui::localization::tr("Item moved"))
    );
    assert_eq!(link.container_panel().views.as_ref(), Some(&panel.views));

    drop(link);
    tokio::time::timeout(DEADLINE, task).await??;
    tokio::time::timeout(DEADLINE, peer).await???;
    Ok(())
}

async fn recorded_peer(mut server: DuplexStream) -> Result<(), TestError> {
    read_frame(&mut server).await?;
    for frame in [ACCEPTED, BEGIN, CHUNK, COMMIT] {
        write_frame(&mut server, frame).await?;
    }
    assert_eq!(read_frame(&mut server).await?, PICKUP);
    for frame in [MOVED, PAGE_DELTA] {
        write_frame(&mut server, frame).await?;
    }
    assert_eq!(server.read(&mut [0]).await?, 0);
    Ok(())
}

// Complete envelopes with generation 1, join sequence 40 and command ordinal 7.
// Domain 14 revision 2 contains the remainder and the new carried entry together.
const ACCEPTED: &[u8] = &[
    8, 2, 34, 79, 10, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1, 18, 16,
    1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34, 51, 68, 2, 26, 16, 1, 147, 79, 16, 124, 0,
    112, 3, 128, 91, 59, 17, 34, 51, 68, 3, 32, 1, 48, 7, 56, 1, 64, 1, 72, 1, 80, 4, 80, 6, 80,
    12, 80, 14, 80, 18, 80, 61, 80, 230, 1,
];
const BEGIN: &[u8] = &[8, 11, 16, 1, 34, 9, 8, 1, 16, 1, 24, 141, 2, 32, 40];
const CHUNK: &[u8] = &[
    8, 12, 16, 1, 34, 146, 2, 8, 1, 26, 141, 2, 10, 102, 8, 1, 16, 5, 24, 2, 34, 94, 10, 32, 17,
    17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    17, 17, 17, 17, 17, 17, 17, 18, 4, 8, 12, 24, 14, 26, 16, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 34, 34, 8, 1, 18, 16, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 24, 1, 34, 4,
    8, 12, 24, 14, 40, 3, 48, 1, 56, 100, 10, 17, 8, 9, 16, 1, 24, 1, 34, 9, 10, 7, 8, 10, 16, 166,
    22, 24, 1, 10, 8, 8, 11, 16, 1, 24, 1, 34, 0, 10, 48, 8, 14, 16, 1, 24, 1, 34, 40, 10, 30, 16,
    50, 32, 30, 42, 7, 8, 51, 16, 215, 23, 24, 7, 42, 7, 8, 52, 16, 215, 23, 24, 7, 50, 6, 8, 14,
    24, 14, 40, 2, 10, 6, 8, 1, 16, 10, 32, 20, 10, 84, 8, 17, 24, 1, 34, 78, 10, 76, 10, 32, 17,
    17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
    17, 17, 17, 17, 17, 17, 17, 18, 32, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34,
    34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 4, 8, 12, 24, 14, 40,
    14,
];
const COMMIT: &[u8] = &[8, 13, 16, 1, 34, 2, 8, 1];
// The command ends with field 16, the GameSession id from ACCEPTED's field 1.
const PICKUP: &[u8] = &[
    8, 7, 16, 1, 34, 33, 8, 7, 16, 9, 34, 8, 8, 51, 42, 2, 8, 10, 48, 3, 130, 1, 16, 1, 147, 79,
    16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1,
];
const MOVED: &[u8] = &[8, 8, 16, 1, 24, 41, 34, 8, 8, 7, 16, 1, 42, 2, 8, 1];
const PAGE_DELTA: &[u8] = &[
    8, 9, 16, 1, 24, 42, 34, 59, 8, 14, 16, 1, 24, 2, 32, 1, 42, 49, 10, 30, 16, 50, 32, 30, 42, 7,
    8, 51, 16, 215, 23, 24, 4, 42, 7, 8, 52, 16, 215, 23, 24, 7, 50, 6, 8, 14, 24, 14, 40, 2, 10,
    15, 8, 1, 16, 10, 32, 20, 42, 7, 8, 53, 16, 215, 23, 24, 3,
];
