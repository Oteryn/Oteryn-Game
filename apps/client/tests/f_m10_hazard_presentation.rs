//! Present each hazard update through the native play task and view.
#[path = "../../../crates/session/tests/f_m10_hazards/f_m10_frames.rs"]
mod f_m10_frames;

use f_m10_frames::{Frames, TestResult, admit, frames, send_snapshot};
use oteryn_client::play::{
    GroundItem, PlayEvent, PlayLink, PlayView, Pushed, play_channel, run_session,
};
use oteryn_protocol_oteryn::appearance::Look;
use oteryn_renderer::TileCoord;
use oteryn_session::{EntityRef, write_frame};
use std::{path::Path, process::Command, time::Duration};

const DEADLINE: Duration = Duration::from_secs(3);

#[test]
fn native_play_presents_wet_trap_and_vitals_then_restores_the_dry_look() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let asset_dir = oteryn_client::map::ASSET_DIR_ENV;
    if std::env::var_os(asset_dir).as_deref() != Some(root.as_os_str()) {
        // Give this test process the pinned assets without changing the harness environment.
        let result = Command::new(std::env::current_exe()?)
            .env(asset_dir, root)
            .args([
                "--exact",
                "native_play_presents_wet_trap_and_vitals_then_restores_the_dry_look",
                "--nocapture",
            ])
            .output()?;
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(present())
        })?
        .join()
        .map_err(|_| "M10 native play thread panicked")?
}

async fn present() -> TestResult {
    let Frames {
        snapshot,
        updates,
        initial,
        player,
        trap,
        dry,
        wet,
    } = frames()?;
    let [swim, transform, field, drown, exit, duplicate] = updates;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (sent, session) = tokio::join!(send_snapshot(&mut peer, &snapshot), admit(client));
    sent?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let marker = own_sprite_pixels(&view)?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));

    let tile = TileCoord::new(trap.position.x, trap.position.y);
    wait_for_look(&mut view, &link, player.entity, &dry).await?;
    let dry_pixels = own_sprite_pixels(&view)?;
    let dry_facing = view.facing();
    assert!(dry_pixels != marker, "dry appearance must render an outfit");
    assert_eq!(trap_on_scene(&view, tile)?, (2145, 1));
    expect_health(&mut view, &link, initial.health).await?;

    write_frame(&mut peer, &swim).await?;
    wait_for_look(&mut view, &link, player.entity, &wet).await?;
    let wet_pixels = own_sprite_pixels(&view)?;
    assert!(wet_pixels != marker, "wet appearance must render an outfit");
    assert!(wet_pixels != dry_pixels, "swimming replaces the dry outfit");

    write_frame(&mut peer, &transform).await?;
    wait_for_push(&mut view, &link, |pushed| {
        pushed
            .entities
            .as_ref()
            .is_some_and(|rows| rows.contains(&trap))
    })
    .await?;
    assert_eq!(trap_on_scene(&view, tile)?, (2146, 1));

    write_frame(&mut peer, &field).await?;
    expect_health(&mut view, &link, 130).await?;
    write_frame(&mut peer, &drown).await?;
    expect_health(&mut view, &link, 110).await?;

    write_frame(&mut peer, &exit).await?;
    wait_for_look(&mut view, &link, player.entity, &dry).await?;
    let restored_pixels = own_sprite_pixels(&view)?;
    assert_eq!(
        view.facing(),
        dry_facing,
        "the fixture never turns the actor"
    );
    assert!(
        restored_pixels == dry_pixels,
        "exit restores the dry sprite (before {:?}, after {:?}, wet {:?})",
        sprite_summary(&dry_pixels),
        sprite_summary(&restored_pixels),
        sprite_summary(&wet_pixels),
    );
    assert_eq!(trap_on_scene(&view, tile)?, (2146, 1));

    write_frame(&mut peer, &duplicate).await?;
    tokio::time::timeout(DEADLINE, task).await??;
    assert!(matches!(link.poll(), Some(PlayEvent::Ended(_))));
    assert!(
        link.poll().is_none(),
        "duplicate produced a second publication"
    );
    assert_eq!(link.actor_vitals().map(|vitals| vitals.health), Some(110));
    assert_eq!(view.actor_vitals().map(|vitals| vitals.health), Some(110));
    Ok(())
}

async fn wait_for_look(
    view: &mut PlayView,
    link: &PlayLink,
    actor: EntityRef,
    expected: &Look,
) -> TestResult {
    wait_for_push(view, link, |pushed| {
        pushed.appearances.as_ref().is_some_and(|rows| {
            rows.iter()
                .any(|row| row.entity.entity == actor && row.look.as_ref() == Some(expected))
        })
    })
    .await
    .map_err(|error| format!("waiting for outfit {expected:?}: {error}").into())
}

async fn wait_for_push(
    view: &mut PlayView,
    link: &PlayLink,
    expected: impl Fn(&Pushed) -> bool,
) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            match link.poll() {
                Some(PlayEvent::Pushed(pushed)) => {
                    view.apply_pushed(&pushed)?;
                    if expected(&pushed) {
                        return Ok(());
                    }
                }
                Some(PlayEvent::Ended(class)) => {
                    return Err(format!("native play ended: {class:?}").into());
                }
                _ => tokio::task::yield_now().await,
            }
        }
    })
    .await?
}

async fn expect_health(view: &mut PlayView, link: &PlayLink, expected: u32) -> TestResult {
    tokio::time::timeout(DEADLINE, async {
        loop {
            view.tick(link).map_err(|error| format!("{error:?}"))?;
            if view
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == expected)
            {
                let hud = view.resource_status();
                assert!(
                    hud.contains(&format!("HP {expected}/150   MP 55/55")),
                    "{hud}"
                );
                return Ok::<(), Box<dyn std::error::Error + Send + Sync>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

fn trap_on_scene(view: &PlayView, tile: TileCoord) -> TestResult<(u32, u32)> {
    let trap = view
        .scene()
        .clone()
        .select_tile(tile)?
        .and_then(|target| target.item)
        .ok_or("trap is not selected on the native scene")?;
    Ok((GroundItem::definition(trap), trap.quantity()))
}

// Compare the sprite pixels, since successive outfits can reuse the same atlas cells.
fn own_sprite_pixels(view: &PlayView) -> TestResult<Vec<Vec<u8>>> {
    let scene = view.scene();
    let atlas = scene.atlas();
    let width = usize::try_from(atlas.width())?;
    let cell_size = usize::try_from(atlas.cell_px())?;
    let columns = width / cell_size;
    let actor = scene
        .player_quads()
        .first()
        .ok_or("missing player sprite")?;
    scene.sprites().instances()[actor.clone()]
        .iter()
        .map(|quad| {
            let cell = (0..atlas.cell_count())
                .find(|&index| {
                    u16::try_from(index)
                        .ok()
                        .and_then(|cell| atlas.uv_rect(cell).ok())
                        == Some(quad.uv)
                })
                .ok_or("player sprite UV did not reference an atlas cell")?;
            let cell = usize::try_from(cell)?;
            let left = (cell % columns) * cell_size;
            let top = (cell / columns) * cell_size;
            let row_length = cell_size * 4;
            let pixels = (top..top + cell_size)
                .flat_map(|row| {
                    let start = (row * width + left) * 4;
                    atlas.rgba()[start..start + row_length].iter().copied()
                })
                .collect();
            Ok(pixels)
        })
        .collect()
}

fn sprite_summary(cells: &[Vec<u8>]) -> (usize, usize, String) {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut visible = 0;
    for cell in cells {
        visible += cell.chunks_exact(4).filter(|pixel| pixel[3] != 0).count();
        hash.update(cell);
    }
    (cells.len(), visible, format!("{:x}", hash.finalize()))
}
