//! Creature names use Tibia's game font from the official graphics bundle in the asset root.
use super::*;
use oteryn_client_assets::tibia_graphics::GraphicsPins;
use oteryn_client_assets::tibia_graphics::fixture::{self, ADVANCE, GLYPH_HEIGHT, GLYPH_WIDTH};

fn bundle_root() -> std::io::Result<(tempfile::TempDir, GraphicsPins)> {
    let fixture = tempfile::tempdir()?;
    let root = fixture.path();
    let files = root.join("content/assets/files");
    std::fs::create_dir_all(&files)?;
    Ok((fixture, fixture::write(&files)?))
}

fn creature(name: &str) -> Result<VisibleAppearance, BatchError> {
    Ok(VisibleAppearance {
        entity: oteryn_session::WorldSpatialEntity {
            motion: None,
            entity: oteryn_session::EntityRef {
                identity: [8; 16],
                generation: 1,
            },
            kind: oteryn_session::EntityKind::Creature,
            position: oteryn_session::ActorPosition {
                x: 101,
                y: 200,
                floor: 0,
            },
            display_name: Some(
                oteryn_session::EntityDisplayName::new(name)
                    .map_err(|_| BatchError::InvalidView)?,
            ),
            detail: EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    })
}

#[test]
fn creature_names_draw_the_tibia_game_font_from_the_asset_bundle()
-> Result<(), Box<dyn std::error::Error>> {
    let (fixture, pins) = bundle_root()?;
    let root = fixture.path();
    let tile = TileCoord::new(100, 200);
    let mut scene =
        Scene::centered_on(Arc::new(World::builtin()?), None, tile, StepDir::South, &[])?;
    scene.cache.graphics_pins = Some(pins);
    scene.set_presentations_from(&[creature("Rat")?], 0, Some(root.to_path_buf()))?;
    let quads = scene.sprites.instances();
    let name = &quads[quads.len() - 3..];
    let atlas = scene.atlas();
    let width = atlas.width() as usize;
    for (index, (quad, character)) in name.iter().zip("Rat".chars()).enumerate() {
        assert_eq!(quad.size, [32.0, 32.0], "one bundle glyph per cell");
        assert_eq!(
            quad.position[0] - name[0].position[0],
            index as f32 * f32::from(ADVANCE),
            "the font's own advance"
        );
        let left = (quad.uv[0] * atlas.width() as f32).round() as usize;
        let top = (quad.uv[1] * atlas.height() as f32).round() as usize;
        for y in 0..usize::from(GLYPH_HEIGHT) {
            for x in 0..usize::from(GLYPH_WIDTH) {
                let at = ((top + y) * width + left + x) * 4;
                // Full health paints the fill green; the outline stays black.
                let expected = match fixture::glyph_index(character, x, y) {
                    0 => [0; 4],
                    1 => [0, 0, 0, 255],
                    _ => [0, 188, 0, 255],
                };
                assert_eq!(atlas.rgba()[at..at + 4], expected, "{character} {x},{y}");
            }
        }
    }
    // A character the bundle font lacks keeps the builtin glyph.
    scene.set_presentations_from(&[creature("Rat!")?], 0, Some(root.to_path_buf()))?;
    let quads = scene.sprites.instances();
    let last = quads[quads.len() - 1];
    assert_eq!(last.size, [8.0, 12.0]);
    assert_eq!(
        last.position[0] - quads[quads.len() - 2].position[0],
        f32::from(ADVANCE) + 1.0,
        "the builtin glyph follows the last bundle glyph's advance"
    );
    Ok(())
}

#[test]
fn the_players_own_npc_marks_get_cells_of_the_atlas() -> Result<(), Box<dyn std::error::Error>> {
    let tile = TileCoord::new(100, 200);
    for mark in [None, Some([7, 8, 9, 255].repeat(32 * 32))] {
        let mut scene =
            Scene::centered_on(Arc::new(World::builtin()?), None, tile, StepDir::South, &[])?;
        // The first and the last mark, to see that each has a cell of its own.
        scene.cache.npc_marks[0].clone_from(&mark);
        scene.cache.npc_marks[5] = mark.as_ref().map(|_| [1, 2, 3, 255].repeat(32 * 32));
        scene.set_presentations_from(&[creature("Rat")?], 0, None)?;
        let drawn = scene.npc_cells().map(|cell| {
            cell.map(|cell| {
                let atlas = scene.atlas();
                let uv = atlas.uv_rect(cell)?;
                let left = (uv[0] * atlas.width() as f32).round() as usize;
                let top = (uv[1] * atlas.height() as f32).round() as usize;
                let at = (top * atlas.width() as usize + left) * 4;
                Ok::<_, BatchError>(atlas.rgba()[at..at + 4].to_vec())
            })
            .transpose()
        });
        for (index, drawn) in drawn.into_iter().enumerate() {
            let expected = match (index, &mark) {
                (0, Some(_)) => Some(vec![7, 8, 9, 255]),
                (5, Some(_)) => Some(vec![1, 2, 3, 255]),
                _ => None,
            };
            assert_eq!(drawn?, expected, "{index}");
        }
    }
    Ok(())
}
