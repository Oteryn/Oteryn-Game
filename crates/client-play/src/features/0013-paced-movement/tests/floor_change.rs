//! A server position on another floor, or far away: what was around the player is gone at once
//! and the camera jumps.
use super::*;
use oteryn_session::{
    EntityDetail, EntityKind, VisibleAppearance, WorldSpatialEntity,
    actor_motion::ActorMotion,
    world_map::{MapTile, MapViewHeader, WorldMapViewSnapshot},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

pub(super) const ME: u8 = 1;
pub(super) const OLD: u8 = 2;
const NEW: u8 = 3;

pub(super) fn at(x: i32, y: i32, floor: i16) -> ActorPosition {
    ActorPosition { x, y, floor }
}

pub(super) fn actor(identity: u8, position: ActorPosition, moved: u64) -> VisibleAppearance {
    VisibleAppearance {
        entity: WorldSpatialEntity {
            // A relocation, not a step: a new position without a step duration.
            motion: Some(ActorMotion {
                translation_revision: moved,
                ..ActorMotion::default()
            }),
            display_name: None,
            entity: EntityRef {
                identity: [identity; 16],
                generation: 1,
            },
            kind: if identity == ME {
                EntityKind::Player
            } else {
                EntityKind::Creature
            },
            position,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: u32::from(identity),
                health_percent: 100,
            },
        },
        look: None,
        light: None,
        forge_stacks: None,
    }
}

/// The server's window around `own` with the `others` it lists. The surface stays in the window
/// of the first floor below it, but is not visible from there.
pub(super) fn pushed(own: ActorPosition, moved: u64, others: &[VisibleAppearance]) -> Pushed {
    let tiles = (own.floor.min(7)..=own.floor)
        .rev()
        .flat_map(|floor| {
            (own.y - 3..=own.y + 3)
                .flat_map(move |y| (own.x - 4..=own.x + 4).map(move |x| at(x, y, floor)))
        })
        .map(|position| MapTile {
            position,
            items: Vec::new(),
            more: false,
            ground_speed: 150,
        })
        .collect();
    let mut appearances = vec![actor(ME, own, moved)];
    appearances.extend_from_slice(others);
    Pushed {
        own: Some(own),
        own_identity: Some([ME; 16]),
        map: Some(Box::new(WorldMapViewSnapshot {
            header: MapViewHeader {
                origin: own,
                content_generation: [1; 32],
                bundle_digest: [2; 32],
                reset_epoch: 1,
                first_visible_floor: own.floor,
            },
            tiles,
        })),
        entities: Some(
            appearances
                .iter()
                .skip(1)
                .map(|entry| entry.entity)
                .collect(),
        ),
        appearances: Some(appearances),
        ..Default::default()
    }
}

/// The quads of one tile size on the tile at (`x`, `y`).
fn drawn_on(view: &PlayView, x: i32, y: i32) -> usize {
    let scene = view.scene();
    let side = scene.view().tile_px() as f32;
    let screen = scene.view().tile_to_screen(TileCoord::new(x, y));
    scene
        .sprites()
        .instances()
        .iter()
        .filter(|quad| quad.size == [side; 2] && quad.position == screen)
        .count()
}

/// The player walking on the surface next to `neighbours`.
fn walking(neighbours: &[VisibleAppearance]) -> Result<PlayView, Box<dyn std::error::Error>> {
    let mut view = PlayView::new(TileCoord::new(100, 200), 7, &[])?;
    view.apply_pushed(&pushed(at(100, 200, 7), 0, neighbours))?;
    view.apply(&moved_to(101, 200, 7))?;
    let started = view.walk_started().ok_or("the step does not walk")?;
    assert!(view.camera_offset(started).is_some());
    Ok(view)
}

/// Relocates two players to `to`: one leaves a creature behind that the lists still hold, the
/// other was always alone. Both must see the same.
fn assert_relocated(to: ActorPosition) -> TestResult {
    let old = actor(OLD, at(102, 200, 7), 0);
    let new = actor(NEW, at(to.x + 1, to.y, to.floor), 0);
    let mut view = walking(std::slice::from_ref(&old))?;
    let mut alone = walking(&[])?;
    assert_eq!(drawn_on(&view, 102, 200), drawn_on(&alone, 102, 200) + 1);

    view.apply_pushed(&pushed(to, 1, &[old, new.clone()]))?;
    alone.apply_pushed(&pushed(to, 1, std::slice::from_ref(&new)))?;
    assert_eq!(
        (view.own(), view.floor()),
        (TileCoord::new(to.x, to.y), to.floor)
    );
    assert_eq!(
        view.scene().sprites().instances(),
        alone.scene().sprites().instances(),
        "an actor of the place left behind is still drawn"
    );
    // The control: the actor of the new place is in that frame, over the ground.
    assert_eq!(
        drawn_on(&view, to.x + 1, to.y),
        drawn_on(&view, to.x + 2, to.y) + 1
    );

    assert_eq!(
        view.walk_started(),
        None,
        "the camera glides to the new place"
    );
    assert_eq!(view.camera_offset(std::time::Instant::now()), None);
    let scene = view.scene();
    let side = scene.view().tile_px() as f32;
    let (width, height) = scene.view().viewport_px();
    let own = scene
        .player_quads()
        .iter()
        .find(|range| !range.is_empty())
        .ok_or("the player is not drawn")?;
    for quad in &scene.sprites().instances()[own.clone()] {
        assert_eq!(
            quad.position.map(|edge| edge + side / 2.),
            [width as f32 / 2., height as f32 / 2.],
            "the player must stand at the centre"
        );
    }
    Ok(())
}

#[test]
fn a_floor_change_drops_the_old_floors_actors_and_jumps_the_camera() -> TestResult {
    assert_relocated(at(101, 200, 8))
}

#[test]
fn a_teleport_drops_the_old_neighbours_and_jumps_the_camera() -> TestResult {
    assert_relocated(at(300, 400, 7))
}
