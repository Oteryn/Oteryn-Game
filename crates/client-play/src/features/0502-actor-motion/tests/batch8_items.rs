//! Which picture of an item the client draws: by the hook of its tile, by the size of its stack
//! and by what is in it.
use super::*;

const PICTURE: u16 = 2_639;
/// Walls that give their tile a hook.
const SOUTH_WALL: u16 = 1_271;
const EAST_WALL: u16 = 1_270;
const GOLD_COIN: u16 = 3_031;
const SPLASH: u16 = 2_886;
const VIAL: u16 = 2_874;

/// An item on a tile and the place of its picture in the pattern of the asset files.
struct Case {
    name: String,
    /// Which of the listed items it is.
    item: usize,
    tile: MapTile,
    pattern: usize,
}

const fn at(x: i32) -> ActorPosition {
    ActorPosition { x, y: 97, floor: 7 }
}

fn shows(items: &'static [u16], cases: Vec<Case>) -> TestResult {
    async fn scenario(
        mut client: Client,
        cases: Vec<Case>,
        sprites: Vec<Vec<Sprite>>,
    ) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        for case in &cases {
            let look = &sprites[case.item];
            let expected = look.get(case.pattern).ok_or("pattern")?.id;
            assert_eq!(
                client.batch8_shown(look, case.tile.position),
                BTreeSet::from([expected]),
                "{}",
                case.name
            );
        }
        Ok(())
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let tiles: Vec<_> = cases.iter().map(|case| case.tile.clone()).collect();
    let map = batch8_map(&tiles);
    let sprites = batch8_sprites(items, map.clone())?;
    let setup = Setup {
        caps: WITH_MAP,
        map: Some(map),
        ..Setup::default()
    };
    run_with(setup, move |client, _| scenario(client, cases, sprites))
}

/// The picture hangs on the wall of its tile, or lies on the floor.
#[test]
fn a_hangable_item_follows_the_hook_of_its_tile() -> TestResult {
    let case = |name: &str, x, things: &[u16], pattern| Case {
        name: name.into(),
        item: 0,
        tile: tile(at(x), things),
        pattern,
    };
    shows(
        &[PICTURE],
        vec![
            case("on the floor", 95, &[PICTURE], 0),
            case("on a south wall", 99, &[SOUTH_WALL, PICTURE], 1),
            case("on an east wall", 103, &[EAST_WALL, PICTURE], 2),
        ],
    )
}

/// The pattern is four wide and two high: a single coin, small and larger stacks.
#[test]
fn a_stack_of_coins_grows_at_the_reference_counts() -> TestResult {
    let counts = [
        (1, [0, 0]),
        (4, [3, 0]),
        (5, [0, 1]),
        (10, [1, 1]),
        (25, [2, 1]),
        (50, [3, 1]),
    ];
    let cases = (94..)
        .zip(counts)
        .map(|(x, (count, [column, row]))| {
            let mut tile = tile(at(x), &[GOLD_COIN]);
            for item in tile.items.iter_mut().skip(1) {
                item.count = count;
            }
            Case {
                name: format!("{count} coins"),
                item: 0,
                tile,
                pattern: row * 4 + column,
            }
        })
        .collect();
    shows(&[GOLD_COIN], cases)
}

/// The fluid picks a colour, and the colour a cell of the pattern, four to a row.
#[test]
fn a_splash_and_a_vial_have_the_colour_of_their_fluid() -> TestResult {
    let (blue, purple, brown, red) = (1, 7, 3, 2);
    let fluids = [
        ("water", 1, blue),
        ("mana", 2, purple),
        ("beer", 3, brown),
        ("blood", 5, red),
    ];
    let cases = [SPLASH, VIAL]
        .into_iter()
        .enumerate()
        .flat_map(|(item, id)| fluids.map(|fluid| (item, id, fluid)))
        .zip(94..)
        .map(|((item, id, (fluid, sub_type, colour)), x)| {
            let mut tile = tile(at(x), &[id]);
            for item in tile.items.iter_mut().skip(1) {
                item.sub_type = sub_type;
            }
            Case {
                name: format!("item {id} with {fluid}"),
                item,
                tile,
                pattern: colour,
            }
        })
        .collect();
    shows(&[SPLASH, VIAL], cases)
}
