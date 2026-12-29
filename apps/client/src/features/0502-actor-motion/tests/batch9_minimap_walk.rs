//! The minimap while the player walks: what the server's map uncovers, in the colours of the
//! asset files, read from the pixels on the screen.
use super::*;
use std::collections::BTreeSet;

/// Ground with map colours 24, 207, 121, 210 and 114 in the asset files.
const GROUNDS: [u16; 5] = [106, 231, 351, 369, 356];
/// A wall, whose map colour covers that of the ground.
const WALL: u16 = 1_081;
/// A movable thing with map colour 129, which the minimap does not show.
const MOVABLE: u16 = 571;
/// The minimap at its first zoom: 31 x 25 tiles of 4 pixels with the player in the middle.
const CELLS: [i32; 2] = [31, 25];
const MIDDLE: [i32; 2] = [15, 12];
const CELL_PX: f32 = 4.;
const BLACK: [u8; 3] = [0; 3];

/// The things on the tile at `position`, from the ground up. No two neighbours look alike.
fn things(position: ActorPosition) -> Vec<u16> {
    let mut ground = GROUNDS;
    ground.rotate_left(((position.x + 2 * position.y).rem_euclid(5)) as usize);
    let [ground, ..] = ground;
    if position.y % 4 == 0 && position.x % 2 == 0 {
        vec![ground, WALL]
    } else if position.y % 4 == 2 && position.x % 3 == 0 {
        vec![ground, MOVABLE]
    } else {
        vec![ground]
    }
}

fn painted_tile(position: ActorPosition) -> MapTile {
    let things = things(position);
    let mut tile = tile(position, &things[1..]);
    for (item, appearance_id) in tile.items.iter_mut().zip(things) {
        item.appearance_id = appearance_id;
    }
    tile
}

/// The map colours in the asset files.
fn map_colours() -> Result<BTreeMap<u16, u8>, Failure> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<_, Failure> {
            let (index, _) = assets()?;
            GROUNDS
                .into_iter()
                .chain([WALL])
                .map(|item| {
                    let colour = index
                        .get(u32::from(item))
                        .and_then(|appearance| appearance.minimap_color)
                        .filter(|colour| *colour != 0)
                        .ok_or_else(|| format!("{item} has no map colour"))?;
                    Ok((item, colour))
                })
                .collect()
        })?
        .join()
        .map_err(|_| "map colour thread panicked")?
}

/// OTClient's `Color::from8bit`.
fn from8bit(code: u8) -> [u8; 3] {
    [code / 36 % 6 * 51, code / 6 % 6 * 51, code % 6 * 51]
}

/// OTClient's `Tile::getMinimapColorByte`: the topmost fixed thing that has a map colour.
fn colour_of(colours: &BTreeMap<u16, u8>, position: ActorPosition) -> Result<[u8; 3], Failure> {
    let code = things(position)
        .iter()
        .rev()
        .find_map(|item| colours.get(item))
        .ok_or("a tile without a map colour")?;
    Ok(from8bit(*code))
}

impl Client {
    /// The colour on the screen of every minimap cell.
    fn minimap(&self) -> BTreeMap<[i32; 2], [u8; 3]> {
        let scene = self.view.scene();
        let atlas = scene.atlas();
        let mut cells = BTreeMap::new();
        for quad in &scene.sprites().instances()[scene.minimap_quad_range()] {
            if quad.size != [CELL_PX; 2] {
                continue;
            }
            let middle = |from: f32, to: f32, size: u32| ((from + to) / 2. * size as f32) as usize;
            let x = middle(quad.uv[0], quad.uv[2], atlas.width());
            let y = middle(quad.uv[1], quad.uv[3], atlas.height());
            let at = (y * atlas.width() as usize + x) * 4;
            let rgba = &atlas.rgba()[at..at + 4];
            if rgba[3] != 0 {
                let cell = quad.position.map(|v| (v / CELL_PX).round() as i32);
                cells.insert(cell, [rgba[0], rgba[1], rgba[2]]);
            }
        }
        cells
    }

    /// Every cell shows its tile's map colour if the player saw the tile, and black if not.
    fn assert_minimap(
        &self,
        own: ActorPosition,
        seen: &BTreeSet<(i32, i32)>,
        colours: &BTreeMap<u16, u8>,
        when: &str,
    ) -> TestResult {
        let drawn = self.minimap();
        for y in 0..CELLS[1] {
            for x in 0..CELLS[0] {
                let [dx, dy] = [x - MIDDLE[0], y - MIDDLE[1]];
                let position = ActorPosition {
                    x: own.x + dx,
                    y: own.y + dy,
                    ..own
                };
                // The marks of the player and of the two others hide these cells.
                let marked = [(RAT_TILE.x, RAT_TILE.y), (102, 101)];
                if (dx.abs() <= 1 && dy.abs() <= 1) || marked.contains(&(position.x, position.y)) {
                    continue;
                }
                let expected = if seen.contains(&(position.x, position.y)) {
                    colour_of(colours, position)?
                } else {
                    BLACK
                };
                assert_eq!(
                    drawn.get(&[x, y]),
                    Some(&expected),
                    "{position:?} on the minimap {when}"
                );
            }
        }
        Ok(())
    }

    /// The server moves the player one tile east: first the rest of the window it now sees.
    async fn walk_east(&mut self, header: &mut MapViewHeader) -> Result<ActorPosition, Failure> {
        let from = header.origin;
        let to = ActorPosition {
            x: from.x + 1,
            ..from
        };
        let uncovered = window(to)
            .filter(|position| !world_map::in_window(from, *position))
            .map(painted_tile)
            .collect();
        self.send_map(header, to, uncovered).await?;
        let mut own = self.own_entry()?;
        let motion = own.motion.unwrap_or_default();
        own.position = to;
        own.motion = Some(ActorMotion {
            translation_revision: motion.translation_revision + 1,
            step_duration_ms: 200,
            ..motion
        });
        self.push_own(own).await?;
        self.view.advance_presentation(Instant::now())?;
        Ok(to)
    }
}

#[test]
fn a_walk_of_ten_tiles_uncovers_the_minimap_in_the_colours_of_the_tiles() -> TestResult {
    async fn scenario(
        mut client: Client,
        mut header: MapViewHeader,
        colours: BTreeMap<u16, u8>,
    ) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        let mut seen: BTreeSet<_> = window(OWN).map(|at| (at.x, at.y)).collect();
        client.assert_minimap(OWN, &seen, &colours, "after the join")?;
        for step in 1..=10 {
            let own = client.walk_east(&mut header).await?;
            seen.extend(window(own).map(|at| (at.x, at.y)));
            client.assert_minimap(own, &seen, &colours, &format!("after step {step}"))?;
        }
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let mut map = joined_map(&painted_tile(OWN));
    map.tiles = window(OWN).map(painted_tile).collect();
    let header = map.header;
    cells_of(&[], map.clone())?;
    let colours = map_colours()?;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, _| scenario(client, header, colours))
}
