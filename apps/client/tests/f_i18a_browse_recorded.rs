//! Replay frozen protocol-oteryn encoder output through Session and the play mailbox.

use oteryn_client::play::{PlayEvent, PlayLink, play_channel, run_session};
use oteryn_client_ui::browse_field::BrowseFieldPanel;
use oteryn_session::{
    ActorPosition, Admission, CharacterId, Session,
    browse_field::{BrowseFieldIntent, BrowseFieldPage, encode_browse_field_intent},
    item_view::WorldTilePosition,
    read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::{AsyncReadExt, DuplexStream};

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const FIELD: WorldTilePosition = WorldTilePosition {
    x: 9,
    y: 0,
    floor: 7,
};

async fn peer(mut server: DuplexStream) -> Result<(), Error> {
    read_frame(&mut server).await?;
    for frame in [ACCEPTED, BEGIN, CHUNK, COMMIT] {
        write_frame(&mut server, frame).await?;
    }
    assert_eq!(read_frame(&mut server).await?, OPEN_COMMAND);
    for frame in [APPROACH, OPENED, FIRST_PAGE] {
        write_frame(&mut server, frame).await?;
    }
    assert_eq!(read_frame(&mut server).await?, SEEK_COMMAND);
    for frame in [SOUGHT, LAST_PAGE] {
        write_frame(&mut server, frame).await?;
    }
    let mut byte = [0];
    assert_eq!(server.read(&mut byte).await?, 0);
    Ok(())
}

async fn panel_when(
    link: &PlayLink,
    ready: impl Fn(&BrowseFieldPanel) -> bool,
) -> Result<BrowseFieldPanel, Error> {
    Ok(tokio::time::timeout(DEADLINE, async {
        loop {
            let panel = link.browse_field_panel();
            if ready(&panel) {
                return panel;
            }
            tokio::task::yield_now().await;
        }
    })
    .await?)
}

fn check_page(panel: &BrowseFieldPanel, index: u16, handles: std::ops::RangeInclusive<u64>) {
    assert_eq!(panel.view_id, 15);
    assert_eq!(panel.views.views.len(), 1);
    let view = &panel.views.views[0];
    assert_eq!(view.view_id, panel.view_id);
    assert_eq!(view.container_handle.get(), 50);
    assert_eq!(view.capacity, 30);
    assert_eq!(
        view.browse,
        Some(BrowseFieldPage {
            position: FIELD,
            index,
            total: 31
        })
    );
    assert_eq!(
        view.entries
            .iter()
            .map(|entry| (
                entry.handle.get(),
                entry.item_definition_ref.get(),
                entry.count.get()
            ))
            .collect::<Vec<_>>(),
        handles.map(|handle| (handle, 42, 1)).collect::<Vec<_>>(),
    );
    assert_eq!(panel.response, [8, 1]);
}

#[test]
fn recorded_approach_open_and_seek_publish_the_requested_tile_and_page() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(peer(server));
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: CharacterId::decode(&[
                            1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22,
                            0x33, 0x44, 4,
                        ])?,
                        admission_material: b"browse-field-replay",
                        client_build_id: "browse-field-test",
                        supported_capabilities: &[4, 6, 12, 14, 18, 230],
                        deadline: DEADLINE,
                    },
                )
                .await?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session, commands, outbox));

                let initial = panel_when(&link, |panel| panel.selected).await?;
                assert!(initial.views.views.is_empty());
                link.browse_field_request(
                    encode_browse_field_intent(&BrowseFieldIntent::Open { position: FIELD })
                        .map_err(|error| format!("{error:?}"))?,
                );
                let opened = panel_when(&link, |panel| {
                    !panel.pending && !panel.views.views.is_empty()
                })
                .await?;
                check_page(&opened, 0, 51..=80);
                // The answer is shown a moment before the walk to the tile is.
                let own = tokio::time::timeout(DEADLINE, async {
                    loop {
                        let own = std::iter::from_fn(|| link.poll())
                            .filter_map(|event| match event {
                                PlayEvent::Pushed(update) => update.own,
                                _ => None,
                            })
                            .last();
                        if own.is_some() {
                            return own;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await?;
                assert_eq!(
                    own,
                    Some(ActorPosition {
                        x: 8,
                        y: 0,
                        floor: 7
                    })
                );

                link.browse_field_request(
                    encode_browse_field_intent(&BrowseFieldIntent::Seek {
                        view_id: opened.view_id,
                        index: 30,
                    })
                    .map_err(|error| format!("{error:?}"))?,
                );
                let sought = panel_when(&link, |panel| {
                    !panel.pending
                        && panel
                            .views
                            .views
                            .first()
                            .and_then(|view| view.browse)
                            .is_some_and(|page| page.index == 30)
                })
                .await?;
                check_page(&sought, 30, 81..=81);
                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                tokio::time::timeout(DEADLINE, peer).await???;
                Ok::<(), Error>(())
            })??;
            Ok(())
        })?
        .join()
        .map_err(|_| "browse field client replay panicked")?
}

// Server admission and the four snapshot domains, then the position delta,
// Opened result and page 0 delta, followed by the Seek result and page 30 delta.
const ACCEPTED: &[u8] = &[
    8, 2, 34, 77, 10, 16, 1, 147, 79, 16, 124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1, 18, 16,
    1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34, 51, 68, 2, 26, 16, 1, 147, 79, 16, 124, 0,
    112, 3, 128, 91, 59, 17, 34, 51, 68, 3, 32, 1, 48, 7, 56, 1, 64, 1, 72, 1, 80, 4, 80, 6, 80,
    12, 80, 14, 80, 18, 80, 230, 1,
];
const BEGIN: &[u8] = &[8, 11, 16, 1, 34, 9, 8, 1, 16, 1, 24, 222, 1, 32, 40];
const CHUNK: &[u8] = &[
    8, 12, 16, 1, 34, 227, 1, 8, 1, 26, 222, 1, 10, 102, 8, 1, 16, 1, 24, 2, 34, 94, 10, 32, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18,
    4, 8, 12, 24, 14, 26, 16, 1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 4, 34,
    34, 8, 1, 18, 16, 1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 4, 24, 1, 34, 4,
    8, 12, 24, 14, 40, 2, 48, 1, 56, 100, 10, 8, 8, 9, 16, 1, 24, 1, 34, 0, 10, 8, 8, 11, 16, 1,
    24, 1, 34, 0, 10, 8, 8, 14, 16, 1, 24, 1, 34, 0, 10, 86, 8, 17, 16, 1, 24, 1, 34, 78, 10, 76,
    10, 32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 18, 32, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 34, 4, 8, 12, 24, 14, 40, 14,
];
const COMMIT: &[u8] = &[8, 13, 16, 1, 34, 2, 8, 1];
const APPROACH: &[u8] = &[
    8, 9, 16, 1, 24, 41, 34, 86, 8, 1, 16, 1, 24, 2, 32, 2, 42, 76, 10, 32, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 4, 8, 16, 24, 14,
    34, 34, 8, 1, 18, 16, 1, 147, 79, 16, 124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 4, 24, 1,
    34, 4, 8, 16, 24, 14, 40, 2, 48, 1, 56, 100,
];
// Each command ends with field 16, the GameSession id from the recorded ServerAccepted
// field 1.
const OPEN_COMMAND: &[u8] = &[
    8, 7, 16, 1, 34, 32, 8, 7, 16, 184, 3, 34, 6, 10, 4, 8, 18, 24, 14, 130, 1, 16, 1, 147, 79, 16,
    124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1,
];
const OPENED: &[u8] = &[8, 8, 16, 1, 24, 42, 34, 8, 8, 7, 16, 1, 42, 2, 8, 1];
const FIRST_PAGE: &[u8] = &[
    8, 9, 16, 1, 24, 43, 34, 140, 2, 8, 14, 16, 1, 24, 2, 32, 1, 42, 129, 2, 10, 254, 1, 8, 15, 16,
    50, 32, 30, 42, 6, 8, 51, 16, 42, 24, 1, 42, 6, 8, 52, 16, 42, 24, 1, 42, 6, 8, 53, 16, 42, 24,
    1, 42, 6, 8, 54, 16, 42, 24, 1, 42, 6, 8, 55, 16, 42, 24, 1, 42, 6, 8, 56, 16, 42, 24, 1, 42,
    6, 8, 57, 16, 42, 24, 1, 42, 6, 8, 58, 16, 42, 24, 1, 42, 6, 8, 59, 16, 42, 24, 1, 42, 6, 8,
    60, 16, 42, 24, 1, 42, 6, 8, 61, 16, 42, 24, 1, 42, 6, 8, 62, 16, 42, 24, 1, 42, 6, 8, 63, 16,
    42, 24, 1, 42, 6, 8, 64, 16, 42, 24, 1, 42, 6, 8, 65, 16, 42, 24, 1, 42, 6, 8, 66, 16, 42, 24,
    1, 42, 6, 8, 67, 16, 42, 24, 1, 42, 6, 8, 68, 16, 42, 24, 1, 42, 6, 8, 69, 16, 42, 24, 1, 42,
    6, 8, 70, 16, 42, 24, 1, 42, 6, 8, 71, 16, 42, 24, 1, 42, 6, 8, 72, 16, 42, 24, 1, 42, 6, 8,
    73, 16, 42, 24, 1, 42, 6, 8, 74, 16, 42, 24, 1, 42, 6, 8, 75, 16, 42, 24, 1, 42, 6, 8, 76, 16,
    42, 24, 1, 42, 6, 8, 77, 16, 42, 24, 1, 42, 6, 8, 78, 16, 42, 24, 1, 42, 6, 8, 79, 16, 42, 24,
    1, 42, 6, 8, 80, 16, 42, 24, 1, 50, 6, 8, 18, 24, 14, 40, 31,
];
const SEEK_COMMAND: &[u8] = &[
    8, 7, 16, 1, 34, 32, 8, 8, 16, 184, 3, 34, 6, 18, 4, 8, 15, 16, 30, 130, 1, 16, 1, 147, 79, 16,
    124, 0, 112, 1, 128, 91, 59, 17, 34, 51, 68, 1,
];
const SOUGHT: &[u8] = &[8, 8, 16, 1, 24, 44, 34, 8, 8, 8, 16, 1, 42, 2, 8, 1];
const LAST_PAGE: &[u8] = &[
    8, 9, 16, 1, 24, 45, 34, 36, 8, 14, 16, 2, 24, 3, 32, 1, 42, 26, 10, 24, 8, 15, 16, 50, 32, 30,
    42, 6, 8, 81, 16, 42, 24, 1, 50, 8, 8, 18, 24, 14, 32, 30, 40, 31,
];
