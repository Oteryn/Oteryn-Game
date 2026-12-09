//! Replay a Radiant hunt and expedition journal update through the play client.
use oteryn_client::play::{PlayEvent, PlayView, play_channel, run_session};
use oteryn_client_ui::quest_log::panel_text;
use oteryn_session::{Admission, CharacterId, Session, read_frame, write_frame};
use std::time::Duration;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[4, 6, 16, 286];
const DEADLINE: Duration = Duration::from_secs(5);
const ROSTER: [&str; 6] = [
    "Radiant Acolyte",
    "Radiant Inquisitor",
    "Radiant Paragon",
    "Radiant Templar",
    "Radiant Warden",
    "Radiant Zealot",
];

#[test]
fn radiant_roster_death_loot_and_briefing_reach_the_play_view() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| oteryn_client_runtime::ClientRuntime::new()?.block_on(replay())?)?
        .join()
        .map_err(|_| "Radiant client replay panicked")?
}

async fn replay() -> Result<(), Error> {
    let (client, mut server) = tokio::io::duplex(64 * 1024);
    let (send_updates, receive_updates) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        read_frame(&mut server).await?;
        for frame in STARTUP {
            write_frame(&mut server, &decode(frame)?).await?;
        }
        receive_updates.await?;
        for frame in UPDATES {
            write_frame(&mut server, &decode(frame)?).await?;
        }
        use tokio::io::AsyncReadExt;
        assert_eq!(server.read(&mut [0]).await?, 0);
        Ok::<(), Error>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(5))?,
            admission_material: b"radiant-client-replay",
            client_build_id: "radiant-client-replay",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let runner = tokio::spawn(run_session(session, commands, outbox));
    let initial_names = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll() {
                view.apply_pushed(&pushed)?;
                if let Some(appearances) = pushed.appearances {
                    break Ok::<_, Error>(creature_names(&appearances));
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    assert_eq!(initial_names, ROSTER);
    let names_before = view.scene().name_count();
    assert_eq!(names_before, ROSTER.len() + 1);
    assert_eq!(link.inventory_panel().rows().len(), 1);

    send_updates
        .send(())
        .map_err(|()| "Radiant replay ended before updates")?;
    let surviving_names = tokio::time::timeout(DEADLINE, async {
        loop {
            if let Some(PlayEvent::Pushed(pushed)) = link.poll() {
                view.apply_pushed(&pushed)?;
                if let Some(appearances) = pushed.appearances {
                    break Ok::<_, Error>(creature_names(&appearances));
                }
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    assert_eq!(
        surviving_names,
        ROSTER
            .map(str::to_owned)
            .into_iter()
            .filter(|name| name != "Radiant Warden")
            .collect::<Vec<_>>()
    );
    assert_eq!(view.scene().name_count(), names_before - 1);
    tokio::time::timeout(DEADLINE, async {
        while link.quest_panel().state.revision != Some(2)
            || link.inventory_panel().rows().len() != 2
        {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(link.quest_select_mission(1, 1));
    let journal = panel_text(&link.quest_panel());
    assert!(journal.contains("Briefing (completed)"));
    assert!(journal.contains("Report to Mira Sedge."));
    let rows = link.inventory_panel().rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].item_definition_ref.get(), 54_355);
    assert_eq!(rows[1].count.get(), 1);
    assert!(link.inventory_select(rows[1].handle));
    assert!(link.inventory_panel().text().contains("54355 ×1"));
    drop(link);
    tokio::time::timeout(DEADLINE, runner).await??;
    tokio::time::timeout(DEADLINE, peer).await???;
    Ok(())
}

fn creature_names(appearances: &[oteryn_session::VisibleAppearance]) -> Vec<String> {
    let mut names = appearances
        .iter()
        .filter(|actor| actor.entity.kind == oteryn_session::EntityKind::Creature)
        .filter_map(|actor| actor.entity.display_name)
        .filter_map(|name| name.as_str().ok().map(str::to_owned))
        .collect::<Vec<_>>();
    names.sort();
    names
}

fn id(tag: u8) -> [u8; 16] {
    let mut id = [tag; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

// Frozen protocol-oteryn encoder output for a synthetic Radiant hunt.
// The selected roster loses Warden and the inventory gains a Tatty Robe
// (Crystal 201189f8, data-global/monster/summer_update_2026/radiant_warden.lua:76).
const STARTUP: &[&str] = &[
    concat!(
        "080222490a10020202020202700280020202020202021210030303030303700380030303030303031a1004040404",
        "04047004800404040404040420013001380140014801500450065010509e02",
    ),
    "080b10012209080110011886042001",
    concat!(
        "080c1001228b0408011a86040ab20308011001180222a9030a200707070707070707070707070707070707070707",
        "070707070707070707070707120608c8011090031a1001010101010170018001010101010101222c080112100101",
        "01010101700180010101010101011801220608c801109003280338646a084578706c6f7265722233080212100a0a",
        "0a0a0a0a700a800a0a0a0a0a0a0a1801220608ca01109003280338646a0f52616469616e742041636f6c79746522",
        "36080212100b0b0b0b0b0b700b800b0b0b0b0b0b0b1801220608cc01109003280338646a1252616469616e742049",
        "6e7175697369746f722233080212100c0c0c0c0c0c700c800c0c0c0c0c0c0c1801220608ce01109003280338646a",
        "0f52616469616e742050617261676f6e2233080212100d0d0d0d0d0d700d800d0d0d0d0d0d0d1801220608d00110",
        "9003280338646a0f52616469616e742054656d706c61722232080212100e0e0e0e0e0e700e800e0e0e0e0e0e0e18",
        "01220608d201109003280338646a0e52616469616e742057617264656e2232080212100f0f0f0f0f0f700f800f0f",
        "0f0f0f0f0f1801220608d401109003280338646a0e52616469616e74205a65616c6f740a0808021001180122000a",
        "1108091001180122090a07080110a61618010a32081010011801222a122808011a24080112084272696566696e67",
        "1a16537065616b207769746820417264656e20436f6c652e",
    ),
    "080d100122020801",
];

const UPDATES: &[&str] = &[
    concat!(
        "080910011802224a08011001180220022a400a200707070707070707070707070707070707070707070707070707",
        "070707070707120608c8011090032a140a100e0e0e0e0e0e700e800e0e0e0e0e0e0e1001",
    ),
    "080910011803221d08091001180220012a130a07080110a61618011208080210d3a8031801",
    concat!(
        "080910011804223508101001180220012a2b122908011a25080112084272696566696e671a155265706f72742074",
        "6f204d6972612053656467652e2001",
    ),
];

fn decode(frame: &str) -> Result<Vec<u8>, Error> {
    frame
        .as_bytes()
        .chunks(2)
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect()
}
