//! One tile of the server's map, drawn with the real artwork: what covers what, and how high the
//! stack lifts whoever stands on it.
use super::{
    departures::{Cell, item_cells},
    own_walk::citizen,
    *,
};
use std::num::NonZeroU32;
use wire::{
    appearance, item_view,
    world_map::{
        self, MapDefinition, MapItem, MapOrigin, MapTile, MapViewHeader, WorldMapViewDelta,
    },
};

#[path = "batch8.rs"]
mod batch8;

#[path = "batch9_minimap_walk.rs"]
mod batch9_minimap_walk;

pub(super) const WITH_MAP: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const GROUND: u16 = 101;
const BORDER: u16 = 312;
/// Drawn over the ground and the border, and under whoever stands on the tile.
const BOTTOM: u16 = 254;
/// Drawn over whoever stands on the tile.
const ARCH: u16 = 25_340;
const PARCEL: u16 = 3_503;
/// How high a parcel lifts what is on it.
const PARCEL_HEIGHT: i32 = 8;
const CELL_SIDE: i32 = 32;
const RAT_TILE: ActorPosition = ActorPosition {
    x: 96,
    y: 101,
    floor: 7,
};

/// A tile with the ground and `things`, in the order the server sends them.
pub(super) fn tile(position: ActorPosition, things: &[u16]) -> MapTile {
    let items = (0..)
        .zip(std::iter::once(&GROUND).chain(things))
        .map(|(ordinal, appearance_id)| MapItem {
            definition: if ordinal == 0 {
                MapDefinition::Terrain(NonZeroU32::MIN)
            } else {
                MapDefinition::Item(NonZeroU32::MIN.saturating_add(u32::from(*appearance_id)))
            },
            count: 1,
            sub_type: 0,
            origin: MapOrigin::BaseOrdinal {
                ordinal,
                object_revision: 1,
            },
            appearance_id: *appearance_id,
        })
        .collect();
    MapTile {
        position,
        items,
        more: false,
        ground_speed: 150,
    }
}

/// Every position of the server's window around `origin` on its own floor, in wire order.
pub(super) fn window(origin: ActorPosition) -> impl Iterator<Item = ActorPosition> {
    let left = origin.x - world_map::VIEW_LEFT;
    let top = origin.y - world_map::VIEW_TOP;
    (top..top + world_map::VIEW_HEIGHT).flat_map(move |y| {
        (left..left + world_map::VIEW_WIDTH).map(move |x| ActorPosition { x, y, ..origin })
    })
}

/// The map the server sends when the player joins: plain ground everywhere but on `special`.
pub(super) fn joined_map(special: &MapTile) -> WorldMapViewSnapshot {
    WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [7; 32],
            reset_epoch: 1,
            origin: OWN,
            first_visible_floor: OWN.floor,
        },
        tiles: window(OWN)
            .map(|position| {
                if position == special.position {
                    special.clone()
                } else {
                    tile(position, &[])
                }
            })
            .collect(),
    }
}

impl Client {
    /// The server moves the window of `header` to `origin` and sends `tiles`.
    pub(super) async fn send_map(
        &mut self,
        header: &mut MapViewHeader,
        origin: ActorPosition,
        tiles: Vec<MapTile>,
    ) -> TestResult {
        let before = *header;
        header.origin = origin;
        let delta = WorldMapViewDelta {
            header: *header,
            tiles,
            cleared: Vec::new(),
        };
        let payload = world_map::encode_world_map_delta(&before, &delta)
            .map_err(|error| format!("map: {error:?}"))?;
        self.send_delta(
            world_map::STATE_DOMAIN_WORLD_MAP_VIEW,
            world_map::DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
            &payload,
        )
        .await
    }

    /// The map and actor cells of the frame in the order they are painted.
    fn painted(&self) -> Vec<([f32; 2], Vec<u8>)> {
        let scene = self.view.scene();
        let side = scene.view().tile_px() as f32;
        let minimap = scene.minimap_quad_range();
        scene
            .sprites()
            .instances()
            .iter()
            .enumerate()
            .filter(|(index, quad)| !minimap.contains(index) && quad.size == [side; 2])
            .map(|(_, quad)| (quad.position, quad_rgba(scene.atlas(), quad.uv)))
            .collect()
    }

    /// Where `at` is, in unscaled pixels from `tile`.
    fn unscaled(&self, at: [f32; 2], tile: [f32; 2]) -> [i32; 2] {
        let scale = self.view.scene().view().tile_px() as f32 / CELL_SIDE as f32;
        [0, 1].map(|axis| ((at[axis] - tile[axis]) / scale).round() as i32)
    }
}

/// What a tile shows once `cells` are painted on it one after another.
fn flatten<'a>(cells: impl IntoIterator<Item = &'a Cell>) -> Vec<[u8; 4]> {
    let mut shown = vec![[0; 4]; (CELL_SIDE * CELL_SIDE) as usize];
    for ([left, top], rgba) in cells {
        for (index, pixel) in (0..).zip(rgba.as_chunks::<4>().0) {
            let (x, y) = (left + index % CELL_SIDE, top + index / CELL_SIDE);
            let inside = (0..CELL_SIDE).contains(&x) && (0..CELL_SIDE).contains(&y);
            if inside && pixel[3] != 0 {
                shown[(y * CELL_SIDE + x) as usize] = *pixel;
            }
        }
    }
    shown
}

/// The live map is drawn with the real artwork only in a process with the asset directory. Runs
/// the calling test in one; `false` in that process itself.
fn in_child_with_artwork() -> Result<bool, Failure> {
    let root = asset_root();
    if std::env::var_os(crate::map::ASSET_DIR_ENV).as_deref() == Some(root.as_os_str()) {
        return Ok(false);
    }
    let fixture = crate::play::screenshot::TestDir::new()?;
    let output = std::process::Command::new(std::env::current_exe()?)
        .env("TMPDIR", fixture.path())
        .env(crate::map::ASSET_DIR_ENV, &root)
        .arg(std::thread::current().name().ok_or("test thread")?)
        .args(["--exact", "--nocapture"])
        .output()?;
    crate::play::screenshot::assert_one_test_passed(&output);
    Ok(true)
}

fn asset_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The cells of each of `items` on the creature's tile. Also makes the client load its artwork
/// for `map`, before the connection, whose silence deadline runs in real time.
fn cells_of(items: &'static [u16], map: WorldMapViewSnapshot) -> Result<Vec<Vec<Cell>>, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<_, Failure> {
            crate::map::World::resolve_live_map(&asset_root(), &map)?;
            let (index, mut sheets) = assets()?;
            items
                .iter()
                .map(|item| item_cells(&index, &mut sheets, *item, RAT_TILE))
                .collect()
        })?
        .join()
        .map_err(|_| "item artwork thread panicked")?
}

/// The server's order of the things on the tile is not the order they are painted in.
#[test]
fn a_tile_is_painted_ground_border_bottom_creature_arch() -> TestResult {
    async fn scenario(mut client: Client, rat: Remote, items: Vec<Vec<Cell>>) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        // The creature stands, facing west.
        let creature = &rat
            .art
            .iter()
            .find(|art| art.direction == 3)
            .ok_or("standing creature")?
            .cells;
        let mut layers: Vec<&Vec<Cell>> = items.iter().collect();
        layers.insert(2, creature);
        let expected = flatten(layers.iter().copied().flatten());
        assert!(
            expected.iter().all(|pixel| pixel[3] == 255),
            "the four things cover the ground"
        );
        // Any two neighbours the other way round show another picture.
        for first in 0..3 {
            let mut swapped = layers.clone();
            swapped.swap(first, first + 1);
            assert_ne!(flatten(swapped.iter().copied().flatten()), expected);
        }

        let place = client.tile(&rat);
        let drawn: Vec<Cell> = client
            .painted()
            .into_iter()
            .map(|(at, rgba)| (client.unscaled(at, place), rgba))
            .collect();
        let drawn = flatten(&drawn);
        let wrong = (0..CELL_SIDE * CELL_SIDE)
            .zip(drawn.iter().zip(&expected))
            .find(|(_, (drawn, expected))| drawn != expected)
            .map(|(index, colours)| ([index % CELL_SIDE, index / CELL_SIDE], colours));
        assert_eq!(wrong, None, "a pixel of the tile, drawn and expected");
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = joined_map(&tile(RAT_TILE, &[ARCH, BOTTOM, BORDER]));
    let items = cells_of(&[BORDER, BOTTOM, ARCH], map.clone())?;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, [rat, _]| scenario(client, rat, items))
}

/// Parcels pile up under a creature and under the player. The lift ends at 24 pixels.
#[test]
fn a_pile_of_parcels_lifts_what_stands_on_it_up_to_the_cap() -> TestResult {
    async fn scenario(
        mut client: Client,
        mut rat: Remote,
        parcel: Cell,
        own_art: Vec<Art>,
        mut header: MapViewHeader,
    ) -> TestResult {
        let (offset, rgba) = parcel;
        let own = client
            .view
            .appearances
            .iter()
            .find(|entry| entry.entity.entity.identity == id(4))
            .ok_or("own entry")?
            .entity;
        let own = Remote {
            entity: own,
            look_type: 128,
            art: own_art,
        };
        let scale = client.view.scene().view().tile_px() as f32 / CELL_SIDE as f32;
        for (height, (facing, _)) in (0..=5).zip([WEST, NORTH].into_iter().cycle()) {
            if height > 0 {
                let pile = vec![PARCEL; height];
                let piles = [own.entity.position, RAT_TILE].map(|at| tile(at, &pile));
                client.send_map(&mut header, OWN, piles.into()).await?;
                // The turn follows the map, so the map is there once the turn is.
                rat.turn(facing);
                client.receive(&rat).await?;
            }
            client.view.advance_presentation(Instant::now())?;

            let lift = |below: usize| (below as i32 * PARCEL_HEIGHT).min(24);
            for (who, name) in [(&own, "the player"), (&rat, "the creature")] {
                let place = client.tile(who);
                let raised = place.map(|v| v - lift(height) as f32 * scale);
                let (_, at) = who.drawn(&client.view)?;
                assert!(
                    near(at, raised),
                    "on {height} parcels {name} is at {at:?}, not at {raised:?}"
                );
                let parcels: Vec<_> = client
                    .painted()
                    .into_iter()
                    .filter(|(_, drawn)| *drawn == rgba)
                    .map(|(at, _)| client.unscaled(at, place))
                    .filter(|at| at.iter().all(|v| v.abs() < 2 * CELL_SIDE))
                    .collect();
                let expected: Vec<_> = (0..height)
                    .map(|below| offset.map(|v| v - lift(below)))
                    .collect();
                assert_eq!(parcels, expected, "the {height} parcels under {name}");
            }
        }
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = joined_map(&tile(RAT_TILE, &[]));
    let header = map.header;
    let parcel = cells_of(&[PARCEL], joined_map(&tile(RAT_TILE, &[PARCEL])))?;
    let [parcel]: [Cell; 1] = parcel
        .concat()
        .try_into()
        .map_err(|_| "a parcel is one cell")?;
    let (own_art, _) = citizen()?;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, [rat, _]| {
        scenario(client, rat, parcel, own_art, header)
    })
}
