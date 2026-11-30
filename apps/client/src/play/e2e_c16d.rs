//! C16d uses the same shell controls, queue, live panel and scene as a native session.
use super::{
    PlayEvent, PlayLink, PlayView, harness_support, play_channel, session_initialize,
    session_stepper::publish,
};
use crate::combat_input::PlayCommand;
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_renderer::TileCoord;
use oteryn_session::{
    Admission, CharacterId, ItemMoveDestination, item_movement::WorldTilePosition,
    test_support::wire,
};
use std::{path::Path, time::Duration};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

// Global item IDs 3003, 3178 and 3197 resolve to these pinned definition references.
const ROPE: u32 = 17_492;
const CHAMELEON: u32 = 19_142;
const DISINTEGRATE: u32 = 19_221;

#[test]
#[ignore = "requires captures from the current C16d node-boot invocation"]
fn e2e_c16d_native_drag_cast_and_render() -> TestResult {
    let directory = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C16d live capture required")?;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
            runtime
                .block_on(replay(Path::new(&directory)))
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "C16d native replay panicked")??;
    Ok(())
}

async fn replay(directory: &Path) -> TestResult {
    use sha2::{Digest, Sha256};
    let manifest = std::env::var("C16D_CAPTURE_DIGESTS")?;
    let mut digests = std::collections::BTreeMap::new();
    for line in manifest.lines() {
        let (name, digest) = line
            .split_once(' ')
            .ok_or("C16d invalid capture manifest")?;
        if digests.insert(name, digest).is_some() {
            return Err("C16d duplicate capture manifest entry".into());
        }
    }
    let mut captured = |name: &str| -> TestResult<Vec<u8>> {
        let expected = digests.remove(name).ok_or("C16d unbound capture file")?;
        let bytes = std::fs::read(directory.join(name))?;
        if format!("{:02x?}", Sha256::digest(&bytes).as_slice()) != expected {
            return Err(format!("C16d capture does not belong to this invocation: {name}").into());
        }
        Ok(bytes)
    };
    let character = CharacterId::decode(&captured("c16d-character.bin")?)?;
    let boundaries = captured("c16d-boundaries.bin")?;
    let (boundaries, remainder) = boundaries.as_chunks::<8>();
    if boundaries.len() != 3 || !remainder.is_empty() {
        return Err("C16d capture has invalid command boundaries".into());
    }
    for (action, item, boundary) in [
        ("drop", ROPE, Some(boundaries[0])),
        ("chameleon", CHAMELEON, Some(boundaries[1])),
        ("disintegrate", DISINTEGRATE, Some(boundaries[2])),
        ("relog", ROPE, None),
        ("expired", ROPE, None),
    ] {
        let (server, commands) = if let Some(file) = match action {
            "relog" => Some("c16d-admission.bin"),
            "expired" => Some("c16d-expired.bin"),
            _ => None,
        } {
            (captured(file)?, Vec::new())
        } else {
            (
                captured(&format!("{action}-server.bin"))?,
                captured(&format!("{action}-client.bin"))?,
            )
        };
        if boundary.is_some() && commands.is_empty() {
            return Err(format!("C16d {action} has no captured command").into());
        }
        harness_support::replay_production_path(
            &server,
            &commands,
            boundary
                .map(u64::from_le_bytes)
                .map(usize::try_from)
                .transpose()?
                .unwrap_or(server.len()),
            Admission {
                character_id: character,
                schema_revision: 1,
                appearance_items: None,
                admission_material: b"offline-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
            async |mut session| {
                let own = *session
                    .world_entities()
                    .ok_or("C16d missing actor")?
                    .own_identity();
                if session.world_map_snapshot().is_none() {
                    return Err("C16d missing Map17".into());
                }
                let mut view =
                    PlayView::from_join(session.join_snapshot())?.with_join_scene(&session)?;
                let (link, mut commands, outbox) = play_channel();
                session_initialize::initialize(&session, &outbox)?;
                let mut held = Vec::new();
                publish(&mut session, &outbox, &mut held);
                present(&mut view, &link)?;
                let tile = TileCoord::new(
                    view.own()
                        .x
                        .checked_add(1)
                        .ok_or("C16d east tile overflow")?,
                    view.own().y,
                );
                let count = || {
                    link.inventory_panel()
                        .rows()
                        .iter()
                        .filter(|row| row.item_definition_ref.get() == item)
                        .map(|row| u64::from(row.count.get()))
                        .sum::<u64>()
                };
                let mut expected_inventory = None;
                if boundary.is_some() {
                    if count() != 2 {
                        return Err(format!("C16d {action}: expected two displayed items").into());
                    }
                    let row = link
                        .inventory_panel()
                        .rows()
                        .into_iter()
                        .find(|row| row.item_definition_ref.get() == item)
                        .ok_or("C16d control item unavailable")?;
                    let mut expected = link
                        .inventory_panel()
                        .inventory
                        .ok_or("C16d displayed inventory unavailable")?;
                    let index = expected
                        .entries
                        .iter()
                        .position(|entry| entry.handle == row.handle)
                        .ok_or("C16d gesture item is not a carried bag entry")?;
                    if let Some(count) = std::num::NonZeroU32::new(row.count.get() - 1) {
                        expected.entries[index].count = count;
                    } else {
                        expected.entries.remove(index);
                    }
                    expected_inventory = Some(expected);
                    if action == "drop" {
                        if row.count.get() != 1
                            || !link.item_drag_begin(DragItem {
                                handle: row.handle,
                                count: 1,
                                equipped: false,
                            })
                        {
                            return Err("C16d native drag did not arm the rope".into());
                        }
                        link.item_drag_drop(Some(ItemMoveDestination::Ground(WorldTilePosition {
                            x: tile.x,
                            y: tile.y,
                            floor: view.floor,
                        })));
                    } else if !link.inventory_select(row.handle)
                        || !(if action == "chameleon" {
                            link.inventory_use_with()
                        } else {
                            link.inventory_use_rune()
                        })
                        || !view.use_with_click(tile, &link)
                    {
                        return Err(
                            "C16d native rune control did not submit the planned target".into()
                        );
                    }
                    match commands.try_recv()? {
                        PlayCommand::MoveItem(request) if action == "drop" => {
                            outbox.item_move_run(&mut session, request).await?;
                        }
                        PlayCommand::WorldContext(command) if action != "drop" => {
                            use oteryn_client_runtime::world_interaction::Target;
                            if action == "chameleon" {
                                use oteryn_session::world_map::MapOrigin;
                                let Some(super::GroundItem::Map { item, .. }) =
                                    view.item_drag_binding(tile)
                                else {
                                    return Err("C16d missing visible Chameleon item".into());
                                };
                                let MapOrigin::Handle(handle) = item.origin else {
                                    return Err("C16d missing issued Chameleon item handle".into());
                                };
                                if item.definition
                                    != oteryn_session::world_map::MapDefinition::Item(
                                        ROPE.try_into()?,
                                    )
                                    || command.target != Target::Item(handle)
                                {
                                    return Err(
                                        "C16d Chameleon did not use the visible rope handle".into(),
                                    );
                                }
                            }
                            outbox.world_context_run(&mut session, &command).await?;
                        }
                        _ => return Err("C16d shell submitted an unexpected command".into()),
                    }
                    if commands.try_recv().is_ok() {
                        return Err("C16d shell submitted duplicate commands".into());
                    }
                    publish(&mut session, &outbox, &mut held);
                    // Apply ordinary network publications after the terminal command reply.
                    session.service_liveness(Duration::from_millis(100)).await?;
                    publish(&mut session, &outbox, &mut held);
                    present(&mut view, &link)?;
                }
                if let Some(expected) = expected_inventory
                    && link.inventory_panel().inventory.as_ref() != Some(&expected)
                {
                    return Err(
                        format!("C16d {action}: unexpected displayed inventory change").into(),
                    );
                }
                let position = oteryn_session::ActorPosition {
                    x: tile.x,
                    y: tile.y,
                    floor: view.floor,
                };
                let own_item = view.appearances.iter().any(|entry| {
                    entry.entity.entity.identity == own
                        && entry.look
                            == Some(wire::appearance::Look::Item {
                                definition_ref: ROPE,
                            })
                });
                let rope_on_ground = view
                    .item_drag_binding(tile)
                    .is_some_and(|entry| entry.definition() == ROPE);
                let scene = view.scene();
                if count() != 1
                    || !match action {
                        "drop" => rope_on_ground && scene.native_item_rendered_at(position, ROPE),
                        "chameleon" => {
                            rope_on_ground && own_item && scene.native_own_item_rendered(ROPE)
                        }
                        "expired" => {
                            !rope_on_ground
                                && !scene.native_item_rendered_at(position, ROPE)
                                && !scene.native_own_item_rendered(ROPE)
                                && scene.native_own_rendered()
                                && view.appearances.iter().any(|entry| {
                                    entry.entity.entity.identity == own
                                        && matches!(
                                            entry.look,
                                            Some(wire::appearance::Look::Outfit { .. })
                                        )
                                })
                        }
                        _ => {
                            !rope_on_ground
                                && !scene.native_item_rendered_at(position, ROPE)
                                && own_item
                                && scene.native_own_item_rendered(ROPE)
                        }
                    }
                {
                    return Err(format!(
                        "C16d {action}: wrong displayed inventory, tile or transformed actor"
                    )
                    .into());
                }
                Ok(())
            },
        )
        .await?;
    }
    if !digests.is_empty() {
        return Err("C16d unexpected capture manifest entries".into());
    }
    Ok(())
}

fn present(view: &mut PlayView, link: &PlayLink) -> TestResult {
    while let Some(event) = link.poll() {
        match event {
            PlayEvent::Pushed(pushed) => view.apply_pushed(&pushed)?,
            PlayEvent::Ended(class) => return Err(format!("C16d client ended: {class:?}").into()),
            _ => return Err("C16d received an unexpected presentation event".into()),
        }
    }
    view.sync_own_item_appearance(link)?;
    Ok(())
}
