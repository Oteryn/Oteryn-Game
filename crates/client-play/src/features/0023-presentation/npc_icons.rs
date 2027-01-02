//! The speech bubbles over an NPC: one for its quest, and one for each of its services.
use crate::scene::paint_picture;
use oteryn_renderer::{AtlasImage, BatchError, QuadInstance, SpriteBatch};
use oteryn_session::NpcServiceIcon;

/// A set of services, one bit for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Services(u8);

impl Services {
    pub(super) const TRADE: Self = Self(1);
    pub(super) const TRAVEL: Self = Self(2);
    pub(super) const BANK: Self = Self(4);
    pub(super) const HIRELING: Self = Self(8);
    /// Passage by ship or over water, apart from every other way to travel.
    pub(super) const SHIP: Self = Self(16);
    /// Every service, in the order of the row.
    const ALL: [Self; 5] = [
        Self::TRADE,
        Self::TRAVEL,
        Self::SHIP,
        Self::BANK,
        Self::HIRELING,
    ];

    /// What the server names today: no service, or a single one.
    // PARTIAL: it does not tell a ship from other travel, and does not name banks.
    pub(super) fn of(service: Option<NpcServiceIcon>) -> Self {
        match service {
            None => Self(0),
            Some(NpcServiceIcon::Trade) => Self::TRADE,
            Some(NpcServiceIcon::Travel) => Self::TRAVEL,
            Some(NpcServiceIcon::Hireling) => Self::HIRELING,
        }
    }

    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    fn each(self) -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .filter(move |service| self.0 & service.0 != 0)
    }
}

/// What an NPC has to say about a quest.
// PARTIAL: the server does not name quests of an NPC yet, so that only the tests build these.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuestMark {
    /// It has a quest for the player.
    Offer,
    /// It waits for the player to hand a quest in.
    HandIn,
}

/// The side of a speech bubble, and the size and place of the picture in it.
const BUBBLE_PX: usize = 18;
const PICTURE_PX: [usize; 2] = [12, 11];
const PICTURE_AT: [usize; 2] = [3, 2];
type Picture = [&'static [u8; PICTURE_PX[0]]; PICTURE_PX[1]];

/// The row of bubbles from the upper left corner of the bar, and the way from one to the next, in
/// interface pixels.
const ROW_AT: [f32; 2] = [27., 5.];
const ROW_STEP: f32 = 19.;

/// The empty speech bubble.
const BUBBLE: [&[u8; BUBBLE_PX]; BUBBLE_PX] = [
    b"....kkkkkkkkkk....",
    b"..kkgwwwwwwwwgkk..",
    b".kgwwwwwwwwwwwwgk.",
    b".kwwwwwwwwwwwwwwk.",
    b"kgwwwwwwwwwwwwwwgk",
    b"kwwwwwwwwwwwwwwwwk",
    b"kwwwwwwwwwwwwwwwwk",
    b"kwwwwwwwwwwwwwwwwk",
    b"kwwwwwwwwwwwwwwwwk",
    b"kgwwwwwwwwwwwwwwgk",
    b".kwwwwwwwwwwwwwwk.",
    b".kgwwwwwwwwwwwwgk.",
    b".kwwwwwwwwwwwwgk..",
    b".kwwwgwwwwwwgkk...",
    b".kwwgkkkkkkkk.....",
    b"kgwkk.............",
    b"kwk...............",
    b"kk................",
];
/// A purse with a coin on it.
const TRADE: Picture = [
    b"...kkkkkk...",
    b"...kbnnbk...",
    b"....krrk....",
    b"...kbnnbk...",
    b"..kbnnnnbk..",
    b".kbnkyykbbk.",
    b".kbnyhayabk.",
    b".kbnyaayabk.",
    b".kbbkyykbbk.",
    b"..kbbbbbbk..",
    b"...kkkkkk...",
];
/// A compass rose.
const TRAVEL: Picture = [
    b".....kk.....",
    b"....krrk....",
    b"....krdk....",
    b"...kkrdkk...",
    b".kktthwnnkk.",
    b"ktttthwnnnnk",
    b".kktttnnnkk.",
    b"...kktnkk...",
    b"....ktnk....",
    b"....ktnk....",
    b".....kk.....",
];
/// An anchor.
const SHIP: Picture = [
    b"....kkkk....",
    b"....kulk....",
    b"....kkkk....",
    b"..kkkulkkk..",
    b"..kuuuluuk..",
    b"..kkkulkkk..",
    b".k..kulk..k.",
    b"kukkkulkkkuk",
    b"kluukuukuuuk",
    b".kkuuuuuukk.",
    b"...kkkkkk...",
];
/// Three bars of gold.
const BANK: Picture = [
    b"............",
    b"....kkkk....",
    b"...khyyak...",
    b"..khyyyyak..",
    b"..kkkkkkkk..",
    b".kkkkkkkkkk.",
    b"khyakkkhyaak",
    b"khyyakkhyyak",
    b"kyyyakkyyyak",
    b"kkkkkkkkkkkk",
    b"............",
];
/// A house with a light in its door.
const HIRELING: Picture = [
    b".....kk.....",
    b"....krrk....",
    b"...krrddk...",
    b"..krrttddk..",
    b".krrttttddk.",
    b".kkttttttkk.",
    b"..kttaattk..",
    b"..ktayyatk..",
    b"..ktayyatk..",
    b"..kkkkkkkk..",
    b"............",
];
/// An exclamation mark.
const OFFER: Picture = [
    b"....kkkk....",
    b"...khyyak...",
    b"...khyyak...",
    b"...khyyak...",
    b"...khyyak...",
    b"....kyak....",
    b"....kyak....",
    b".....kk.....",
    b"....kyak....",
    b"....kyak....",
    b".....kk.....",
];
/// A question mark.
const HAND_IN: Picture = [
    b"...kkkkkk...",
    b"..khyyyyak..",
    b"..kyakkyak..",
    b"..kkk.kyak..",
    b".....kyak...",
    b"....kyak....",
    b"....kyak....",
    b".....kk.....",
    b"....kyak....",
    b"....kyak....",
    b".....kk.....",
];

/// The colour of a picture's letter in palette levels.
fn levels(texel: u8) -> Option<[u8; 3]> {
    Some(match texel {
        b'a' => [4, 2, 0],
        b'b' => [2, 1, 0],
        b'd' => [3, 0, 0],
        b'g' => [4; 3],
        b'h' => [5, 5, 3],
        b'k' => [0; 3],
        b'l' => [4, 4, 5],
        b'n' => [3, 2, 1],
        b'r' => [5, 1, 0],
        b't' => [4, 3, 2],
        b'u' => [2, 2, 3],
        b'w' => [5; 3],
        b'y' => [5, 4, 0],
        _ => return None,
    })
}

/// The picture of a service, and where the player's own pictures have a bubble for it.
const fn service_picture(service: Services) -> (&'static Picture, Option<usize>) {
    match service {
        Services::TRADE => (&TRADE, Some(1)),
        Services::TRAVEL => (&TRAVEL, Some(2)),
        Services::SHIP => (&SHIP, None),
        Services::BANK => (&BANK, None),
        _ => (&HIRELING, Some(3)),
    }
}

const fn quest_picture(quest: QuestMark) -> &'static Picture {
    match quest {
        QuestMark::Offer => &OFFER,
        QuestMark::HandIn => &HAND_IN,
    }
}

/// The letter of a bubble with a picture in it.
fn letter(picture: &Picture, x: usize, y: usize) -> u8 {
    let inside = x
        .checked_sub(PICTURE_AT[0])
        .zip(y.checked_sub(PICTURE_AT[1]))
        .and_then(|(x, y)| picture.get(y)?.get(x).copied())
        .filter(|texel| *texel != b'.');
    inside.unwrap_or(BUBBLE[y][x])
}

/// Draws the 32x32 cell of one of the player's own pictures; `false` without a usable one.
pub(super) fn own_picture(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    cell: Option<u16>,
    position: [f32; 2],
    scale: f32,
) -> Result<bool, BatchError> {
    let Some(cell) = cell.filter(|cell| u32::from(*cell) < atlas.cell_count()) else {
        return Ok(false);
    };
    if batch.len() < oteryn_renderer::MAX_BATCH_QUADS {
        batch.push_quad(QuadInstance {
            position,
            size: [32. * scale; 2],
            uv: atlas.uv_rect(cell)?,
        })?;
    }
    Ok(true)
}

/// Draws the bubbles in one row right of the bar, the one of the quest first. `own` holds the
/// cells of the player's own pictures, which are drawn in place of the built-in ones.
pub(super) fn draw(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    services: Services,
    quest: Option<QuestMark>,
    own: &[Option<u16>; 4],
    bar: [f32; 2],
    scale: f32,
) -> Result<(), BatchError> {
    let bubbles = quest
        .map(|quest| (quest_picture(quest), None))
        .into_iter()
        .chain(services.each().map(service_picture));
    for (index, (picture, own_index)) in bubbles.enumerate() {
        let left = ROW_AT[0] + ROW_STEP * index as f32;
        let place = [bar[0] + left * scale, bar[1] + ROW_AT[1] * scale];
        let cell = own_index.and_then(|index| own[index]);
        if !own_picture(batch, atlas, cell, place, scale)? {
            let texel = |x: usize, y: usize| levels(letter(picture, x, y));
            paint_picture(batch, atlas, [BUBBLE_PX; 2], texel, place, scale)?;
        }
    }
    Ok(())
}

/// Which pixels the picture in each drawn bubble covers, whatever their colour.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn shapes(services: Services, quest: Option<QuestMark>) -> Vec<Vec<bool>> {
    quest
        .map(quest_picture)
        .into_iter()
        .chain(services.each().map(|service| service_picture(service).0))
        .map(|picture| {
            picture
                .iter()
                .flat_map(|row| row.iter().map(|texel| *texel != b'.'))
                .collect()
        })
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const EVERY: Services = Services(31);
    const BAR: [f32; 2] = [100., 60.];

    /// The left, upper, right and lower edge of what is drawn, after checking that no two parts
    /// of it overlap.
    fn bounds(
        services: Services,
        quest: Option<QuestMark>,
        scale: f32,
    ) -> Result<[f32; 4], Box<dyn std::error::Error>> {
        let world = crate::map::World::builtin()?;
        let mut batch = SpriteBatch::new();
        draw(&mut batch, world.atlas(), services, quest, &[None; 4], BAR, scale)?;
        let edges: Vec<[f32; 4]> = batch
            .instances()
            .iter()
            .map(|quad| {
                let ([x, y], [width, height]) = (quad.position, quad.size);
                [x, y, x + width, y + height]
            })
            .collect();
        for (index, one) in edges.iter().enumerate() {
            assert!(
                edges[..index].iter().all(|other| apart(*one, *other)),
                "{one:?} is over another part"
            );
        }
        edges
            .into_iter()
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .ok_or_else(|| "nothing drawn".into())
    }

    fn apart(one: [f32; 4], other: [f32; 4]) -> bool {
        one[2] <= other[0] || other[2] <= one[0] || one[3] <= other[1] || other[3] <= one[1]
    }

    #[test]
    fn every_icon_has_a_shape_of_its_own_and_only_known_colours() {
        let mut shapes = shapes(EVERY, Some(QuestMark::Offer));
        shapes.extend(super::shapes(Services(0), Some(QuestMark::HandIn)));
        assert_eq!(shapes.len(), 7);
        for (index, shape) in shapes.iter().enumerate() {
            assert!(!shapes[..index].contains(shape), "{index}");
        }
        for texel in Services::ALL
            .into_iter()
            .map(|service| service_picture(service).0)
            .chain([&OFFER, &HAND_IN])
            .flat_map(|picture| picture.iter().flat_map(|row| row.iter()))
            .chain(BUBBLE.iter().flat_map(|row| row.iter()))
        {
            assert!(*texel == b'.' || levels(*texel).is_some(), "{texel}");
        }
    }

    #[test]
    fn several_bubbles_stand_in_one_row_clear_of_the_bar_and_the_name() -> TestResult {
        for scale in [1., 2.] {
            let mut right = f32::MIN;
            // One more bubble each time: the row grows to the right only.
            let rows = [
                (Services(1), None),
                (Services(3), None),
                (Services(7), None),
                (Services(15), None),
                (EVERY, None),
                (EVERY, Some(QuestMark::Offer)),
            ];
            for (services, quest) in rows {
                let edges = bounds(services, quest, scale)?;
                assert!(edges[2] > right);
                right = edges[2];
                assert_eq!(edges[0], BAR[0] + ROW_AT[0] * scale);
                // The bar is four pixels high and the name is above it.
                assert!(edges[1] >= BAR[1] + 4. * scale);
                assert_eq!(edges[3], BAR[1] + (ROW_AT[1] + BUBBLE_PX as f32) * scale);
            }
        }
        Ok(())
    }

    #[test]
    fn the_players_own_bubbles_take_the_places_of_the_built_in_ones() -> TestResult {
        let world = crate::map::World::builtin()?;
        let atlas = world.atlas();
        // The built-in atlas has a cell 0 for sure.
        for (index, service) in [
            (1, Services::TRADE),
            (2, Services::TRAVEL),
            (3, Services::HIRELING),
        ] {
            let mut own = [None; 4];
            own[index] = Some(0);
            let mut batch = SpriteBatch::new();
            draw(&mut batch, atlas, service, None, &own, BAR, 1.)?;
            let drawn: Vec<_> = batch
                .instances()
                .iter()
                .map(|quad| (quad.position, quad.uv))
                .collect();
            let place = [BAR[0] + ROW_AT[0], BAR[1] + ROW_AT[1]];
            assert_eq!(drawn, [(place, atlas.uv_rect(0)?)]);
        }
        let own = [Some(0); 4];
        // The player's own pictures have no ship, bank or quest: the built-in ones stay.
        for (services, quest) in [
            (Services::SHIP, None),
            (Services::BANK, None),
            (Services(0), Some(QuestMark::Offer)),
            (Services(0), Some(QuestMark::HandIn)),
        ] {
            let [mut with, mut without] = [SpriteBatch::new(), SpriteBatch::new()];
            draw(&mut with, atlas, services, quest, &own, BAR, 1.)?;
            draw(&mut without, atlas, services, quest, &[None; 4], BAR, 1.)?;
            assert!(with.len() > 1);
            assert_eq!(with.instances(), without.instances());
        }
        Ok(())
    }
}
