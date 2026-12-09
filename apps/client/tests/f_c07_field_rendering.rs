use oteryn_client::{map::ASSET_DIR_ENV, play::PlayView};
use oteryn_client_assets::{
    AppearanceIndex, AssetStore, Catalog, Placement, SpriteSheets,
    world::{MANIFEST_PATH, MANIFEST_SHA256},
};
use oteryn_protocol_oteryn::world_map::{
    WorldMapViewSnapshot, decode_world_map_delta, decode_world_map_snapshot, in_window, tile_order,
};
use oteryn_renderer::{AtlasImage, QuadInstance, TileCoord};
use std::path::Path;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn recorded_field_placement_and_decay_render_authored_stack_and_remove_expired_sprite() -> TestResult
{
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if std::env::var_os(ASSET_DIR_ENV).as_deref() != Some(root.as_os_str()) {
        let output = std::process::Command::new(std::env::current_exe()?)
            .env(ASSET_DIR_ENV, &root)
            .args(["--exact", "recorded_field_placement_and_decay_render_authored_stack_and_remove_expired_sprite"])
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return Ok(());
    }

    let store = AssetStore::open_pinned(
        &root.join("content/assets/files"),
        &root.join(MANIFEST_PATH),
        MANIFEST_SHA256,
    )?;
    let catalog = Catalog::load(&store)?;
    let appearances = AppearanceIndex::load(&store, &catalog)?;
    let mut sheets = SpriteSheets::new(store, catalog);
    let mut map = decode_world_map_snapshot(SNAPSHOT).map_err(|error| format!("{error:?}"))?;
    let origin = map.header.origin;
    let mut view = PlayView::new(TileCoord::new(origin.x, origin.y), origin.floor, &[])?;
    let target = TileCoord::new(101, 100);
    view.set_live_map(&map)?;
    let baseline = rendered_stack(&view, target);
    let above_ground = baseline
        .iter()
        .rposition(|quad| quad.offset == [0.0, 0.0])
        .ok_or("rendered ground at the field tile")?
        + 1;
    let mut previous = baseline.clone();
    for (appearance, payload) in [
        (Some(2118), PLACED),
        (Some(2119), MEDIUM),
        (Some(2120), SMALL),
        (None, EXPIRED),
    ] {
        apply_recorded_delta(&mut map, payload)?;
        view.set_live_map(&map)?;
        let rendered = rendered_stack(&view, target);
        let mut expected = baseline.clone();
        if let Some(appearance) = appearance {
            let phase = appearances.resolve_phase(
                &sheets,
                appearance,
                Placement::at(101, 100, i32::from(origin.floor)),
                0,
            )?;
            assert!(!phase.cells.is_empty());
            assert!(!phase.on_top, "field belongs to the ground-side stack");
            let scale = view.scene().view().tile_px() as f32 / 32.0;
            let cells = phase
                .cells
                .iter()
                .map(|cell| {
                    Ok(RenderedCell {
                        offset: [cell.offset_x as f32 * scale, cell.offset_y as f32 * scale],
                        rgba: sheets.cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?,
                    })
                })
                .collect::<TestResult<Vec<_>>>()?;
            expected.splice(above_ground..above_ground, cells);
        }
        assert_eq!(
            rendered.len(),
            expected.len(),
            "field appearance {appearance:?}, projected quad count"
        );
        for (index, (actual, expected)) in rendered.iter().zip(expected).enumerate() {
            assert!(
                actual == &expected,
                "field appearance {appearance:?}, projected quad {index} pixels or draw order"
            );
        }
        assert!(
            rendered != previous,
            "field appearance {appearance:?} failed to update pixels"
        );
        previous = rendered;
    }
    Ok(())
}

fn apply_recorded_delta(map: &mut WorldMapViewSnapshot, payload: &[u8]) -> TestResult {
    let next =
        decode_world_map_delta(&map.header, payload).map_err(|error| format!("{error:?}"))?;
    map.tiles.retain(|tile| {
        in_window(next.header.origin, tile.position)
            && !next.cleared.contains(&tile.position)
            && !next
                .tiles
                .iter()
                .any(|replacement| replacement.position == tile.position)
    });
    map.header = next.header;
    map.tiles.extend(next.tiles);
    map.tiles.sort_by_key(|tile| tile_order(&tile.position));
    Ok(())
}

#[derive(Clone, PartialEq)]
struct RenderedCell {
    offset: [f32; 2],
    rgba: Vec<u8>,
}

fn rendered_stack(view: &PlayView, tile: TileCoord) -> Vec<RenderedCell> {
    let scene = view.scene();
    let position = scene.view().tile_to_screen(tile);
    scene
        .sprites()
        .instances()
        .iter()
        .filter_map(|quad| {
            Some(RenderedCell {
                offset: [
                    quad.position[0] - position[0],
                    quad.position[1] - position[1],
                ],
                rgba: sprite_pixels(scene.atlas(), quad)?,
            })
        })
        .collect()
}

fn sprite_pixels(atlas: &AtlasImage, quad: &QuadInstance) -> Option<Vec<u8>> {
    let width = atlas.width() as usize;
    let height = atlas.height() as usize;
    let [u0, v0, u1, v1] = quad.uv;
    let x0 = (u0 * atlas.width() as f32).round() as usize;
    let y0 = (v0 * atlas.height() as f32).round() as usize;
    let x1 = (u1 * atlas.width() as f32).round() as usize;
    let y1 = (v1 * atlas.height() as f32).round() as usize;
    let size = atlas.cell_px() as usize;
    // UI primitives and glyph quads do not occupy full sprite cells.
    if x0 + size != x1 || y0 + size != y1 || x1 > width || y1 > height {
        return None;
    }
    let mut result = Vec::with_capacity(size * size * 4);
    for row in y0..y1 {
        let start = (row * width + x0) * 4;
        result.extend_from_slice(&atlas.rgba()[start..start + size * 4]);
    }
    Some(result)
}

// Domain 17 payloads captured from the real dispatch fire scenario, from
// its admitted baseline through placement and each durable decay transition.
const SNAPSHOT: &[u8] = &[
    10, 78, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
    239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 32, 119, 114,
    229, 158, 49, 162, 115, 31, 44, 61, 152, 40, 5, 112, 200, 229, 30, 2, 125, 219, 73, 84, 95,
    206, 111, 68, 174, 195, 76, 231, 123, 229, 34, 8, 8, 200, 1, 16, 200, 1, 24, 14, 18, 23, 10, 8,
    8, 198, 1, 16, 198, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 200, 1, 16, 198, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 202, 1, 16, 198, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 204, 1, 16, 198, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 198, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 200, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 202, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 204, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 198, 1, 16, 202, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 200, 1, 16, 202, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 202, 1, 16, 202, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1, 18, 23, 10, 8,
    8, 204, 1, 16, 202, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1,
];
const PLACED: &[u8] = &[
    10, 78, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
    239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 32, 119, 114,
    229, 158, 49, 162, 115, 31, 44, 61, 152, 40, 5, 112, 200, 229, 30, 2, 125, 219, 73, 84, 95,
    206, 111, 68, 174, 195, 76, 231, 123, 229, 34, 8, 8, 200, 1, 16, 200, 1, 24, 14, 18, 35, 10, 8,
    8, 202, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 18, 10, 8, 158, 81, 16, 1,
    40, 3, 56, 198, 16, 32, 150, 1,
];
const MEDIUM: &[u8] = &[
    10, 78, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
    239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 32, 119, 114,
    229, 158, 49, 162, 115, 31, 44, 61, 152, 40, 5, 112, 200, 229, 30, 2, 125, 219, 73, 84, 95,
    206, 111, 68, 174, 195, 76, 231, 123, 229, 34, 8, 8, 202, 1, 16, 200, 1, 24, 14, 18, 35, 10, 8,
    8, 202, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 18, 10, 8, 168, 81, 16, 1,
    40, 3, 56, 199, 16, 32, 150, 1,
];
const SMALL: &[u8] = &[
    10, 78, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
    239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 32, 119, 114,
    229, 158, 49, 162, 115, 31, 44, 61, 152, 40, 5, 112, 200, 229, 30, 2, 125, 219, 73, 84, 95,
    206, 111, 68, 174, 195, 76, 231, 123, 229, 34, 8, 8, 202, 1, 16, 200, 1, 24, 14, 18, 35, 10, 8,
    8, 202, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 18, 10, 8, 180, 81, 16, 1,
    40, 3, 56, 200, 16, 32, 150, 1,
];
const EXPIRED: &[u8] = &[
    10, 78, 10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
    239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 32, 119, 114,
    229, 158, 49, 162, 115, 31, 44, 61, 152, 40, 5, 112, 200, 229, 30, 2, 125, 219, 73, 84, 95,
    206, 111, 68, 174, 195, 76, 231, 123, 229, 34, 8, 8, 202, 1, 16, 200, 1, 24, 14, 18, 23, 10, 8,
    8, 202, 1, 16, 200, 1, 24, 14, 18, 8, 8, 1, 16, 1, 32, 0, 56, 100, 32, 150, 1,
];
