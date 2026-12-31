use super::*;
use oteryn_session::EntityRef;

impl Scene {
    /// Whether exactly these icons hang beside one bar, each with its category, id and count.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn native_icons_rendered(&self, expected: &[(u8, u8, u16)]) -> bool {
        let mut cache = self.cache.clone();
        let expected: Vec<_> = expected
            .iter()
            .map(|(category, id, count)| creature_icons::CreatureIcon {
                category: *category,
                id: *id,
                count: (*count > 0).then(|| cache.text(&count.to_string(), [255; 3], [0; 3])),
            })
            .collect();
        match self.creature_icons.as_slice() {
            [] => expected.is_empty(),
            [held] => held.icons == expected,
            _ => false,
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn native_item_rendered_at(
        &self,
        at: oteryn_session::ActorPosition,
        reference: u32,
    ) -> bool {
        (self.world.native_item_resolved_at(at, reference)
            && self
                .world
                .tile(at.x, at.y)
                .is_some_and(|tile| !tile.under.is_empty() || !tile.over.is_empty())
            || self.object_draws.iter().any(|(position, item, draws)| {
                *position == at && *item == reference && !draws.is_empty()
            }))
            && (at.x - self.own.x).abs() <= 8
            && (at.y - self.own.y).abs() <= 6
            && !self.tiles.is_empty()
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn drome_hazard_tiles(&self) -> usize {
        self.drome_hazards.len()
    }
    pub(crate) fn native_own_state(&self) -> (Option<[u8; 16]>, Option<usize>) {
        (self.own_identity, self.own_draws.as_ref().map(Vec::len))
    }
    pub(crate) fn native_own_rendered(&self) -> bool {
        self.own_draws
            .as_ref()
            .is_some_and(|draws| !draws.is_empty())
    }
}

fn scene() -> Result<Scene, BatchError> {
    let world = Arc::new(World::builtin()?);
    let markers = [TileCoord::new(3, -1), TileCoord::new(-2, -2)];
    Scene::centered_on(
        world,
        Some(TileCoord::new(0, 0)),
        TileCoord::new(0, 0),
        StepDir::South,
        &markers,
    )
}

#[test]
fn scene_builds_one_quad_per_tile_and_one_per_sprite() -> Result<(), BatchError> {
    let scene = scene()?;
    assert_eq!(scene.tiles().len(), (SCENE_COLUMNS * SCENE_ROWS) as usize);
    assert_eq!(scene.tiles().vertex_count(), 165 * 6);
    assert_eq!(scene.sprites().len(), 3);
    assert_eq!(scene.sprites().vertex_count(), 18);
    Ok(())
}

#[test]
fn a_visible_entity_is_drawn_and_a_click_selects_it_with_its_reference() -> Result<(), BatchError> {
    let world = Arc::new(World::builtin()?);
    let entity = EntityRef {
        identity: [7; 16],
        generation: 3,
    };
    let on = |x| Targetable {
        tile: TileCoord::new(x, 1),
        kind: TargetKind::Entity,
        glyph: true,
        entity: Some(entity),
        item: None,
    };
    let mut scene = Scene::centered_with(
        world,
        Some(TileCoord::new(0, 0)),
        TileCoord::new(0, 0),
        StepDir::South,
        &[],
        // Two on one tile draw one glyph.
        &[on(2), on(2)],
    )?;
    assert_eq!(scene.sprites().len(), 2);
    assert_eq!(
        scene.select_tile(TileCoord::new(2, 1))?.map(|t| t.entity),
        Some(Some(entity))
    );
    Ok(())
}

#[test]
fn scene_view_fits_the_default_window_and_maps_clicks_to_tiles() -> Result<(), BatchError> {
    let scene = scene()?;
    assert_eq!(scene.view().viewport_px(), (720, 528));
    // Diagonal painter order puts the player between the two marker tiles.
    let [x, y] = scene.view().tile_to_screen(TileCoord::new(0, 0));
    assert_eq!(scene.sprites().instances()[1].position, [x, y]);
    assert_eq!(
        scene.view().screen_to_tile(x + 1.0, y + 1.0),
        Some(TileCoord::new(0, 0))
    );
    assert_eq!(scene.view().screen_to_tile(720.0, 0.0), None);
    Ok(())
}

#[test]
fn clicking_an_entity_or_an_object_targets_it_and_draws_a_highlight() -> Result<(), BatchError> {
    let mut scene = scene()?;
    assert_eq!(scene.target(), None);
    for (tile, kind) in [
        (TileCoord::new(0, 0), TargetKind::Entity),
        (TileCoord::new(-2, -2), TargetKind::Object),
    ] {
        // Click position -> tile -> selection -> highlight on the batch.
        let [x, y] = scene.view().tile_to_screen(tile);
        let clicked =
            crate::input::click_tile(scene.view(), f64::from(x) + 5.0, f64::from(y) + 5.0);
        assert_eq!(clicked, Some(tile));
        let picked = scene.select_tile(tile)?;
        assert_eq!(picked.map(|p| p.kind), Some(kind));
        assert_eq!(scene.target(), picked);
        assert_eq!(scene.sprites().len(), 4);
        assert_eq!(scene.sprites().instances()[3].position, [x, y]);
    }
    // An empty tile keeps the target; clearing removes the highlight.
    assert_eq!(scene.select_tile(TileCoord::new(5, 3))?, None);
    assert_eq!(scene.sprites().len(), 4);
    scene.clear_target()?;
    assert_eq!(scene.sprites().len(), 3);
    Ok(())
}

#[test]
fn a_displaced_sprite_two_tiles_past_the_view_is_drawn() -> Result<(), BatchError> {
    use crate::map::MapTile;
    // Column 16 and row 12 of the view, displaced back into its last column and row.
    let reach = |x, y| {
        let tile = MapTile {
            under: vec![Draw {
                cell: MARKER_CELL,
                offset: [-40, -40],
            }],
            ..MapTile::default()
        };
        ((x, y), tile)
    };
    let world = Arc::new(World::builtin_with([reach(9, 0), reach(0, 7)])?);
    let scene = Scene::centered_on(
        world,
        Some(TileCoord::new(0, 0)),
        TileCoord::new(0, 0),
        StepDir::South,
        &[],
    )?;
    assert_eq!(scene.sprites().len(), 3);
    Ok(())
}

#[test]
fn a_view_at_the_edge_of_the_coordinate_space_builds() -> Result<(), BatchError> {
    let world = Arc::new(World::builtin()?);
    let own = TileCoord::new(i32::MAX - 8, i32::MAX - 6);
    let scene = Scene::centered_on(world, Some(TileCoord::new(0, 0)), own, StepDir::South, &[])?;
    assert_eq!(scene.sprites().len(), 1);
    let world = Arc::new(World::builtin()?);
    let scene = Scene::centered_on(
        world,
        Some(TileCoord::new(i32::MAX, i32::MAX)),
        own,
        StepDir::South,
        &[],
    )?;
    assert_eq!(scene.sprites().len(), 1);
    Ok(())
}

#[test]
fn the_start_area_draws_real_sprites_around_the_player() -> Result<(), String> {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let world = Arc::new(World::load(&root)?);
    let start = TileCoord::new(crate::map::START.0, crate::map::START.1);
    let scene = Scene::centered_on(
        world,
        Some(TileCoord::new(0, 0)),
        start,
        StepDir::South,
        &[],
    )
    .map_err(|error| error.to_string())?;
    // Far more than a quad per tile, all inside the atlas and the batch cap.
    assert!(scene.sprites().len() > (SCENE_COLUMNS * SCENE_ROWS) as usize);
    for quad in scene.sprites().instances() {
        assert!(quad.uv.iter().all(|uv| (0.0..=1.0).contains(uv)));
    }
    // The same area through an anchored session position.
    let anchored = Scene::centered_on(
        Arc::clone(&scene.world),
        Some(TileCoord::new(start.x - 1, start.y + 1)),
        TileCoord::new(1, -1),
        StepDir::South,
        &[],
    )
    .map_err(|error| error.to_string())?;
    assert_eq!(anchored.sprites().len(), scene.sprites().len());
    // A join position at the edge of the coordinate space still maps exactly onto the start.
    let edge = TileCoord::new(i32::MIN + 20, i32::MAX - 20);
    let anchored = Scene::centered_on(
        Arc::clone(&scene.world),
        Some(TileCoord::new(
            start.x.wrapping_sub(edge.x),
            start.y.wrapping_sub(edge.y),
        )),
        edge,
        StepDir::South,
        &[],
    )
    .map_err(|error| error.to_string())?;
    assert_eq!(anchored.sprites().len(), scene.sprites().len());
    // Off the map's floor only the player is drawn.
    let off_floor = Scene::centered_on(Arc::clone(&scene.world), None, start, StepDir::South, &[])
        .map_err(|error| error.to_string())?;
    assert_eq!(
        off_floor.sprites().len(),
        scene.world.player(StepDir::South).len()
    );
    Ok(())
}

#[test]
fn t057_hiding_target_frame_preserves_selection() -> Result<(), BatchError> {
    let mut scene = scene()?;
    let picked = scene.select_tile(TileCoord::new(0, 0))?;
    assert!(picked.is_some());
    let shown = scene.sprites().len();
    scene.target_frame = false;
    scene.retain_target(picked)?;
    assert_eq!(scene.target(), picked);
    assert_eq!(scene.sprites().len() + 1, shown);
    scene.target_frame = true;
    scene.retain_target(picked)?;
    assert_eq!(scene.sprites().len(), shown);
    Ok(())
}

/// Between two tiles no ground may be painted over an actor, whichever way it walks.
#[test]
fn a_walking_actor_is_painted_after_the_ground_it_leaves() -> Result<(), BatchError> {
    use crate::map::MapTile;
    let ground = |cell, elevation| MapTile {
        under: vec![Draw {
            cell,
            offset: [0, 0],
        }],
        flat: 1,
        ground: 1,
        elevation,
        ..MapTile::default()
    };
    // The tiles differ in height; the one that paints the actor lifts it.
    let tiles = (-12..=12)
        .flat_map(|y| (-12..=12).map(move |x| ((x, y), ground(BLACK_CELL, (x + 2 * y) & 7))));
    let world = Arc::new(World::builtin_with(tiles)?);
    let actor = vec![Draw {
        cell: MARKER_CELL,
        offset: [-8, -8],
    }];
    let side = SCENE_TILE_PX as f32;
    let scale = side / 32.;
    for own in [true, false] {
        for (dx, dy) in [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ] {
            for left in [32, 16, 1, 0] {
                let step = format!("own {own}, step ({dx}, {dy}), {left} px left");
                let origin = TileCoord::new(0, 0);
                let mut scene =
                    Scene::centered_on(world.clone(), Some(origin), origin, StepDir::South, &[])?;
                // Where the actor still is, seen from the tile it walks to.
                let away = [-dx * left, -dy * left];
                let tile = if own { origin } else { TileCoord::new(2, 1) };
                let stride = if left == 0 {
                    painter::Stride::standing(tile)
                } else {
                    let away = away.map(|v| v as f32);
                    painter::Stride::walking(tile, [dx, dy], away, [8; 2])
                };
                if own {
                    scene.own_anchor = [8; 2];
                    scene.own_draws = Some(actor.clone());
                    scene.scroll = away.map(|v| -v as f32 * scale);
                } else {
                    scene.own_draws = Some(Vec::new());
                    scene.actor_draws.push(ActorDraw {
                        residual: [0.; 2],
                        entity: EntityRef {
                            identity: [7; 16],
                            generation: 1,
                        },
                        floor: scene.world.center().2,
                        tile,
                        stride,
                        displacement: [8; 2],
                        anchor: [8; 2],
                        dead: false,
                        draws: vec![Draw {
                            offset: [actor[0].offset[0] + away[0], actor[0].offset[1] + away[1]],
                            ..actor[0]
                        }],
                    });
                }
                scene.rebuild_sprites()?;
                let marker = scene.atlas().uv_rect(MARKER_CELL)?;
                let quads = scene.sprites().instances();
                let drawn: Vec<_> = (0..quads.len())
                    .filter(|i| quads[*i].uv == marker)
                    .collect();
                assert_eq!(drawn.len(), 1, "{step}");
                let at = drawn[0];
                if own {
                    assert_eq!(
                        scene.player_quads(),
                        std::slice::from_ref(&(at..at + 1)),
                        "{step}"
                    );
                }
                // The own quads stay on the screen while the map slides.
                let place = |i: usize| {
                    let scroll = if own && i == at {
                        [0.; 2]
                    } else {
                        scene.scroll
                    };
                    [0, 1].map(|axis| quads[i].position[axis] + scroll[axis])
                };
                let lift = (stride.painted.x + 2 * stride.painted.y) & 7;
                let [x, y] = scene.view().tile_to_screen(tile);
                let still = if own { [0; 2] } else { away };
                let expected = [
                    x + (still[0] - 8 - lift) as f32 * scale,
                    y + (still[1] - 8 - lift) as f32 * scale,
                ];
                assert_eq!(place(at), expected, "{step}");
                for later in at + 1..quads.len() {
                    let covers = place(later)
                        .into_iter()
                        .zip(place(at))
                        .all(|(ground, actor)| (ground - actor).abs() < side - 0.01);
                    assert!(!covers, "{step}: quad {later} covers the actor");
                }
            }
        }
    }
    Ok(())
}
