//! The player's own quest marks (reply 741), on two floors, on the minimap of the whole client.
//! The server answers from `gameplay_transport/personal_map_marks.rs`.
use crate::bevy_shell::{
    HostOwner,
    click_harness::{SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::prelude::*;
use oteryn_session::{
    ActorPosition,
    personal_map_marks::{
        CAPABILITY_PERSONAL_MAP_MARKS_V1, COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY, PersonalMapMark,
        PersonalMapMarks,
    },
    test_support::wire::{
        DomainSnapshot, item_view, npc_service, world_map, world_spatial_entities,
    },
};
use std::sync::{Arc, Mutex, PoisonError};

const CAPS: [u32; 5] = [
    npc_service::CAPABILITY_NPC_SERVICE_V1,
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    CAPABILITY_PERSONAL_MAP_MARKS_V1,
];
const RED: [u8; 3] = [255, 0, 0];
/// The five dots of a cross in its cell of four pixels.
const CROSS: [[i32; 2]; 5] = [[0, 0], [2, 0], [1, 1], [0, 2], [2, 2]];

fn mark(key: &str, x: u16, y: u16, floor: i8) -> PersonalMapMark {
    PersonalMapMark {
        key: key.into(),
        x,
        y,
        floor,
        text: "Treasure".into(),
    }
}

/// The red dots on the map itself; its text is below, from pixel 100.
fn dots(app: &App) -> Vec<[i32; 2]> {
    let owner = app.world().non_send::<HostOwner>();
    let Some(play) = owner.play.as_ref() else {
        return Vec::new();
    };
    let scene = play.view.scene();
    let atlas = scene.atlas();
    let mut dots: Vec<_> = scene.sprites().instances()[scene.minimap_quad_range()]
        .iter()
        .filter(|quad| quad.size == [1.; 2] && quad.position[1] < 100.)
        .filter(|quad| {
            let x = (quad.uv[0] * atlas.width() as f32) as usize;
            let y = (quad.uv[1] * atlas.height() as f32) as usize;
            let at = (y * atlas.width() as usize + x) * 4;
            atlas.rgba()[at..at + 3] == RED
        })
        .map(|quad| quad.position.map(|at| at as i32))
        .collect();
    dots.sort_unstable();
    dots
}

/// What the client holds and draws, for the message of a failed wait.
fn drawn(app: &App) -> String {
    let owner = app.world().non_send::<HostOwner>();
    let Some(play) = owner.play.as_ref() else {
        return format!("no play, {:?}: {}", owner.phase, owner.status);
    };
    let scene = play.view.scene();
    let quads = &scene.sprites().instances()[scene.minimap_quad_range()];
    let small: Vec<_> = quads
        .iter()
        .filter(|quad| quad.size == [1.; 2])
        .map(|quad| (quad.position, quad.uv))
        .take(5)
        .collect();
    format!(
        "{:?}: {}; {} quads, caption {}, camera {:?}, atlas {}x{}, small quads {small:?}",
        owner.phase,
        owner.status,
        quads.len(),
        scene.minimap_caption_height(),
        play.view.minimap_camera(),
        scene.atlas().width(),
        scene.atlas().height(),
    )
}

/// The cross of a mark this many tiles away from the player, whose tile is the cell in the
/// middle of the 31 by 25 cells.
fn cross(east: i32, south: i32) -> Vec<[i32; 2]> {
    let mut cross = CROSS.map(|[x, y]| [(15 + east) * 4 + x, (12 + south) * 4 + y]);
    cross.sort_unstable();
    cross.into()
}

#[test]
fn each_personal_mark_is_on_its_tile_of_its_own_floor_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let inventory = item_view::encode_character_inventory_with_appearances(
                &item_view::CharacterInventory::default(),
                false,
                false,
            )
            .map_err(fault)?;
            let container = item_view::encode_open_container(&item_view::OpenContainer::default())
                .map_err(fault)?;
            let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
                header: world_map::MapViewHeader {
                    content_generation: [17; 32],
                    bundle_digest: [2; 32],
                    reset_epoch: 1,
                    origin: ActorPosition {
                        x: 100,
                        y: 100,
                        floor: 7,
                    },
                    first_visible_floor: 7,
                },
                tiles: Vec::new(),
            })
            .map_err(fault)?;
            let domain = |domain_id, revision, payload| DomainSnapshot {
                domain_id,
                revision,
                snapshot_type: 1,
                payload,
            };
            let marks = PersonalMapMarks(vec![mark("cave", 98, 104, 8), mark("chest", 103, 98, 7)]);
            let reply = marks.encode().ok_or("the marks")?;
            let heard = Arc::new(Mutex::new(Vec::new()));
            let asked = Arc::clone(&heard);
            let mut played = Played::new(
                size,
                &CAPS,
                &[
                    domain(item_view::STATE_DOMAIN_CHARACTER_INVENTORY, 0, &inventory),
                    domain(item_view::STATE_DOMAIN_OPEN_CONTAINER, 0, &container),
                    domain(world_map::STATE_DOMAIN_WORLD_MAP_VIEW, 1, &map),
                ],
                move |kind, _| {
                    asked
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(kind);
                    Ok(if kind == COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY {
                        Answer::accept(reply.clone())
                    } else {
                        Answer::reject(Vec::new())
                    })
                },
            )?;
            assert!(
                played
                    .sent(COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY)?
                    .is_empty()
            );
            let client = &mut played.client;
            let waited = client.wait("the marks", |app| !dots(app).is_empty());
            waited.map_err(|error| {
                let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
                format!("{error}; commands {heard:?}; {}", drawn(&client.app))
            })?;
            assert_eq!(dots(&client.app), cross(3, -2), "on the player's floor");

            for (button, expected) in [
                ("minimap-floor-down", cross(-2, 4)),
                ("minimap-floor-down", Vec::new()),
                ("Rose centre", cross(3, -2)),
                ("minimap-floor-up", Vec::new()),
            ] {
                client.click(button, |app| named(app, button))?;
                client.app.update();
                assert_eq!(dots(&client.app), expected, "after {button}");
            }
        }
        Ok(())
    })
}
