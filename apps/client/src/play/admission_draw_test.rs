//! What an admitted player sees on the first frame, also after leaving and entering again.
use super::*;
use std::num::NonZeroU32;

const OWN: (i32, i32) = (100, 200);
const RAT: (i32, i32) = (101, 200);

/// The ground around the player, in the order the wire requires.
fn ground() -> Vec<world_map::MapTile> {
    (OWN.1 - 3..=OWN.1 + 3)
        .flat_map(|y| (OWN.0 - 4..=OWN.0 + 4).map(move |x| (x, y)))
        .map(|(x, y)| world_map::MapTile {
            position: wire::world_spatial::ActorPosition { x, y, floor: 7 },
            items: vec![world_map::MapItem {
                definition: world_map::MapDefinition::Terrain(NonZeroU32::MIN),
                count: 1,
                sub_type: 0,
                origin: world_map::MapOrigin::BaseOrdinal {
                    ordinal: 0,
                    object_revision: 0,
                },
                appearance_id: 0,
            }],
            more: false,
            ground_speed: 150,
        })
        .collect()
}

/// The ground of every received tile, the neighbour on its tile and the player at the centre.
fn assert_first_frame(view: &crate::play::PlayView, entry: &str) -> Result<(), String> {
    let scene = view.scene();
    let side = scene.view().tile_px() as f32;
    let quads = scene.sprites().instances();
    for tile in ground() {
        let at = (tile.position.x, tile.position.y);
        let screen = scene.view().tile_to_screen(TileCoord::new(at.0, at.1));
        let drawn = quads
            .iter()
            .filter(|quad| quad.size == [side; 2] && quad.position == screen)
            .count();
        // The ground, with the actor that stands on it.
        let expected = if at == OWN || at == RAT { 2 } else { 1 };
        assert_eq!(drawn, expected, "quads drawn on {at:?} after the {entry}");
    }
    assert_eq!(view.own(), TileCoord::new(OWN.0, OWN.1));
    let own = scene
        .player_quads()
        .iter()
        .find(|range| !range.is_empty())
        .ok_or_else(|| format!("own character is not drawn after the {entry}"))?;
    let (width, height) = scene.view().viewport_px();
    for quad in &quads[own.clone()] {
        assert_eq!(quad.size, [side; 2]);
        assert_eq!(
            quad.position.map(|edge| edge + side / 2.),
            [width as f32 / 2., height as f32 / 2.],
            "own character must stand at the centre after the {entry}"
        );
    }
    Ok(())
}

#[test]
fn map_and_actors_are_drawn_around_the_centred_player_on_entry_and_relog()
-> Result<(), Box<dyn std::error::Error>> {
    crate::account_services::test_server::test_thread(|| {
        let (world, channel) = route_ids()?;
        let stack = Stack::start_with_frames(Vec::new(), frames_with(world, channel, ground())?)?;
        let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
        for entry in ["first entry", "relog"] {
            let admission = client.request_gameplay_entry()?;
            assert_first_frame(&admission.play_view()?, entry)?;
            // Leaving the world: nothing of this session is kept for the next entry.
            drop(admission);
        }
        client.shutdown();
        stack.finish();
        Ok(())
    })
}
