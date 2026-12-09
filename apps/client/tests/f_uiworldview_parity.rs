use oteryn_client::play::PlayView;
use oteryn_client_assets::world::{MANIFEST_PATH, MANIFEST_SHA256};
use oteryn_client_assets::{AppearanceIndex, AssetStore, Catalog, Placement, SpriteSheets};
use oteryn_protocol_oteryn::GameSessionId;
use oteryn_protocol_oteryn::world_map::{
    MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewSnapshot,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, JoinSnapshot, WorldSpatialObservation};
use sha2::{Digest, Sha256};
use std::num::NonZeroU32;
use std::path::Path;

type Error = Box<dyn std::error::Error>;

const NAME: &str = "visible_floors_project_in_perspective_and_items_draw_bottom_first";
const AT: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 10,
};

#[test]
fn visible_floors_project_in_perspective_and_items_draw_bottom_first() -> Result<(), Error> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if std::env::var_os(oteryn_client::map::ASSET_DIR_ENV).as_deref() != Some(root.as_os_str()) {
        let scratch = tempfile::tempdir()?;
        let result = std::process::Command::new(std::env::current_exe()?)
            .env("TMPDIR", scratch.path())
            .env(oteryn_client::map::ASSET_DIR_ENV, &root)
            .args(["--exact", NAME, "--nocapture"])
            .output()?;
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed;"));
        return Ok(());
    }
    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let catalog = Catalog::load(&store)?;
    let index = AppearanceIndex::load(&store, &catalog)?;
    let mut sheets = SpriteSheets::new(store, catalog);
    let mut normal_items = Vec::new();
    for appearance in index.iter().filter(|a| {
        !a.ground
            && !a.ground_border
            && !a.on_bottom
            && !a.on_top
            && a.phases == 1
            && a.elevation == 0
            && a.pattern_width == 1
            && a.pattern_height == 1
            && a.pattern_depth == 1
            && a.light.is_none()
    }) {
        let frames = index.resolve_frames(&sheets, appearance.id, Placement::at(102, 198, 10))?;
        if let [frame] = frames.as_slice()
            && let [cell] = frame.cells.as_slice()
            && (cell.offset_x, cell.offset_y) == (0, 0)
        {
            let rgba = sheets.cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?;
            let digest: [u8; 32] = Sha256::digest(&rgba).into();
            if rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
                && normal_items.iter().all(|(_, prior)| *prior != digest)
            {
                normal_items.push((appearance.id, digest));
                if normal_items.len() == 2 {
                    break;
                }
            }
        }
    }
    let [(bottom, bottom_pixels), (top, top_pixels)] = normal_items.as_slice() else {
        return Err(
            "pinned appearances must contain two visually distinct, ordinary single-cell items"
                .into(),
        );
    };
    let stack = ActorPosition {
        x: 102,
        y: 198,
        ..AT
    };
    let above = ActorPosition {
        x: 103,
        y: 203,
        floor: 9,
    };
    let map_tile = |position, appearances: &[u32]| -> Result<MapTile, Error> {
        Ok(MapTile {
            position,
            ground_speed: 0,
            more: false,
            items: appearances
                .iter()
                .enumerate()
                .map(|(ordinal, &appearance)| {
                    Ok(MapItem {
                        definition: MapDefinition::Item(NonZeroU32::try_from(appearance)?),
                        appearance_id: appearance.try_into()?,
                        origin: MapOrigin::BaseOrdinal {
                            ordinal: ordinal.try_into()?,
                            object_revision: 0,
                        },
                        count: 1,
                        sub_type: 0,
                    })
                })
                .collect::<Result<_, Error>>()?,
        })
    };
    let mut view = PlayView::from_join(&JoinSnapshot {
        game_session_id: GameSessionId::decode(&[
            1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, 1,
        ])?,
        world_spatial: WorldSpatialObservation {
            actor_position: AT,
            content_generation: [7; 32],
        },
        world_spatial_revision: 1,
        world_object_overlay: vec![],
        world_object_overlay_revision: 0,
    })?;
    let mut map = WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [7; 32],
            bundle_digest: [8; 32],
            reset_epoch: 1,
            origin: AT,
            first_visible_floor: 8,
        },
        tiles: vec![
            map_tile(stack, &[*bottom, *top])?,
            map_tile(above, &[*bottom])?,
        ],
    };
    view.set_live_map(&map)?;
    // Crystal 201189f8 src/server/network/protocol/protocolgame.cpp:1688-1700
    // emits consecutive common (down) items in stack order.
    assert_eq!(
        pixels_at(&view, stack.x, stack.y),
        vec![*bottom_pixels, *top_pixels]
    );
    // Crystal protocolgame.cpp:1822-1836 shifts the floor by origin z minus tile z.
    assert_eq!(pixels_at(&view, 102, 202).len(), 1);

    // OTClient dda0520a src/client/mapview.cpp:850-900 raises the first-visible
    // boundary under cover. Oteryn transmits that boundary in the map header.
    map.header.first_visible_floor = 10;
    view.set_live_map(&map)?;
    #[cfg(not(any(target_os = "windows", feature = "bevy-shell")))]
    assert!(pixels_at(&view, 102, 202).is_empty());
    assert_eq!(
        pixels_at(&view, stack.x, stack.y),
        vec![*bottom_pixels, *top_pixels]
    );
    Ok(())
}

fn pixels_at(view: &PlayView, x: i32, y: i32) -> Vec<[u8; 32]> {
    let scene = view.scene();
    let screen = scene.view().tile_to_screen(TileCoord::new(x, y));
    let atlas = scene.atlas();
    let width = atlas.width() as usize;
    let height = atlas.height() as usize;
    let side = atlas.cell_px() as usize;
    scene
        .sprites()
        .instances()
        .iter()
        .filter(|quad| quad.position == screen)
        .map(|quad| {
            let left = (quad.uv[0] * width as f32).round() as usize;
            let top = (quad.uv[1] * height as f32).round() as usize;
            let mut pixels = Sha256::new();
            for row in top..top + side {
                let first = (row * width + left) * 4;
                pixels.update(&atlas.rgba()[first..first + side * 4]);
            }
            pixels.finalize().into()
        })
        .collect()
}
