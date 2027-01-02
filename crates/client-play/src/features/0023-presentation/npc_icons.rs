//! The small pictures over an NPC: one for each of its services, and the mark of its quest.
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
    /// Every service, in the order of the row.
    const ALL: [Self; 4] = [Self::TRADE, Self::TRAVEL, Self::BANK, Self::HIRELING];

    /// What the server names today: no service, or a single one.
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

const SERVICE_PX: usize = 16;
const QUEST_PX: [usize; 2] = [13, 22];
type ServicePicture = [&'static [u8; SERVICE_PX]; SERVICE_PX];
type QuestPicture = [&'static [u8; QUEST_PX[0]]; QUEST_PX[1]];

/// The row of services from the upper left corner of the bar, where the speech bubble is, and the
/// way from one to the next, in interface pixels.
const SERVICES_AT: [f32; 2] = [27., 5.];
const SERVICE_STEP: f32 = 19.;
/// The quest mark is over the middle of the bar, above the line of the name.
const QUEST_AT: [f32; 2] = [9., -36.];
/// At the upper edge of the map the quest mark has no room there, and is left of the bar.
const QUEST_BESIDE: [f32; 2] = [-15., 5.];

/// A purse with a coin on it.
const TRADE: ServicePicture = [
    b"....kkk.kkk.....",
    b"...kttnktnbk....",
    b"...kntttnnbk....",
    b"....kntnnbk.....",
    b"....krrrrdk.....",
    b"...kkttnnbkk....",
    b"..kttttnnnnbk...",
    b".kttttkkkknnbk..",
    b".ktttkhhyykbbk..",
    b"kttnkhyaayakbbk.",
    b"kttnkhyayyakbbk.",
    b"ktnnkyyaayakbbk.",
    b"kntnnkyyaaknbbk.",
    b".knnnnkkkknbbk..",
    b"..kkbbbbbbbkk...",
    b"....kkkkkkk.....",
];
/// A boat under sail.
const TRAVEL: ServicePicture = [
    b".......kk.......",
    b"......kbkk......",
    b".....kkbkwkk....",
    b"....kwkbkwwwk...",
    b"...kwwkbkwwwwk..",
    b"..kwwwkbkwwwlk..",
    b"..kwwlkbkwwllk..",
    b".kwwllkbkllkk...",
    b".kkkkkkbkkk.....",
    b"kkkkkkkbkkkkkkkk",
    b"knttttttttttttnk",
    b".knnnnnnnnnnnbk.",
    b"..kbbbbbbbbbbk..",
    b"kcckkkkkkkkkkcck",
    b".kkccuccuccucckk",
    b"...kkkkkkkkkkk..",
];
/// Three bars of gold.
const BANK: ServicePicture = [
    b"................",
    b"................",
    b"....kkkkkkkk....",
    b"....khhhhhhk....",
    b"...khhyyyyyak...",
    b"...kyyyyyyaak...",
    b"..kyyyyyyyyaak..",
    b"..kaaaaaaaaaak..",
    b".kkkkkkkkkkkkkk.",
    b".khhhhhkkhhhhhk.",
    b".khyyyakkhyyyak.",
    b"khyyyyakkhyyyyak",
    b"kyyyyyaakyyyyyak",
    b"kyyyyaaakyyyyaak",
    b"kaaaaaaakaaaaaak",
    b"kkkkkkkkkkkkkkkk",
];
/// The magic lamp of a hireling.
const HIRELING: ServicePicture = [
    b"............kkk.",
    b".....kk....kcck.",
    b"....kppk...kcck.",
    b"....kppk..kcck..",
    b"...kkkkkk.kck...",
    b"..khhyyyak.kk...",
    b"kkkkkkkkkkkkkkk.",
    b"kyykhhyyyyyyyyyk",
    b"kykhhyyyyyyyyak.",
    b"kykhyyyyyyyaak..",
    b"kyykyyyyyyaak...",
    b".kkkkyyyaakk....",
    b"....kkyakk......",
    b"....kkyakk......",
    b"...khyyyyak.....",
    b"...kkkkkkkk.....",
];
const OFFER: QuestPicture = [
    b"...kkkkkkk...",
    b"..khhhyyyak..",
    b".khhhyyyyyak.",
    b".khhyyyyyyak.",
    b".khhyyyyyyak.",
    b".khhyyyyyyak.",
    b".khhyyyyyyak.",
    b"..khyyyyyak..",
    b"..khyyyyyak..",
    b"..khyyyyyak..",
    b"...khyyyak...",
    b"...khyyyak...",
    b"...khyyyak...",
    b"....kyyak....",
    b"....kkkkk....",
    b"....kkkkk....",
    b"...khhyyak...",
    b"..khhyyyyak..",
    b"..khyyyyyak..",
    b"..kyyyyyaak..",
    b"...kyyaaak...",
    b"....kkkkk....",
];
const HAND_IN: QuestPicture = [
    b"...kkkkkkk...",
    b"..khhhhyyyk..",
    b".khhhyyyyyyk.",
    b"khhhyyyyyyyak",
    b"khhyyykyyyyak",
    b"khyyyk.kyyyak",
    b"khyyak.kyyyak",
    b"kyyaak.kyyyak",
    b".kkkk.kyyyyak",
    b".....kyyyyak.",
    b"....kyyyyak..",
    b"...khyyyak...",
    b"...khyyak....",
    b"...khyyak....",
    b"...kyyaak....",
    b"...kkkkkk....",
    b"...khhyak....",
    b"..khhyyyak...",
    b"..khyyyyak...",
    b"..kyyyyaak...",
    b"...kyaaak....",
    b"....kkkk.....",
];

/// The colour of a picture's letter in palette levels.
fn levels(texel: u8) -> Option<[u8; 3]> {
    Some(match texel {
        b'k' => [0; 3],
        b'w' => [5; 3],
        b'l' => [3, 4, 4],
        b'h' => [5, 5, 3],
        b'y' => [5, 4, 0],
        b'a' => [4, 2, 0],
        b't' => [4, 3, 2],
        b'n' => [3, 2, 1],
        b'b' => [2, 1, 0],
        b'r' => [5, 1, 0],
        b'd' => [3, 0, 0],
        b'c' => [2, 4, 5],
        b'u' => [1, 2, 4],
        b'p' => [4, 1, 5],
        _ => return None,
    })
}

const fn service_picture(service: Services) -> &'static ServicePicture {
    match service {
        Services::TRADE => &TRADE,
        Services::TRAVEL => &TRAVEL,
        Services::BANK => &BANK,
        _ => &HIRELING,
    }
}

/// Where the player's own pictures have a service: a speech bubble for it, and none for a bank.
const fn own_service(service: Services) -> Option<usize> {
    match service {
        Services::TRADE => Some(1),
        Services::TRAVEL => Some(2),
        Services::HIRELING => Some(3),
        _ => None,
    }
}

const fn own_quest(quest: QuestMark) -> usize {
    match quest {
        QuestMark::Offer => 4,
        QuestMark::HandIn => 5,
    }
}

/// Draws the 32x32 cell of one of the player's own pictures; `false` without a usable one.
pub(super) fn own_picture(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    cell: Option<u16>,
    position: [f32; 2],
    side: f32,
) -> Result<bool, BatchError> {
    let Some(cell) = cell.filter(|cell| u32::from(*cell) < atlas.cell_count()) else {
        return Ok(false);
    };
    if batch.len() < oteryn_renderer::MAX_BATCH_QUADS {
        batch.push_quad(QuadInstance {
            position,
            size: [side; 2],
            uv: atlas.uv_rect(cell)?,
        })?;
    }
    Ok(true)
}

const fn quest_picture(quest: QuestMark) -> &'static QuestPicture {
    match quest {
        QuestMark::Offer => &OFFER,
        QuestMark::HandIn => &HAND_IN,
    }
}

/// Draws the services in one row right of the bar, and the quest mark above the name. `own` holds
/// the cells of the player's own pictures, which are drawn in place of the built-in ones.
pub(super) fn draw(
    batch: &mut SpriteBatch,
    atlas: &AtlasImage,
    services: Services,
    quest: Option<QuestMark>,
    own: &[Option<u16>; 6],
    bar: [f32; 2],
    scale: f32,
) -> Result<(), BatchError> {
    let at = |[left, top]: [f32; 2]| [bar[0] + left * scale, bar[1] + top * scale];
    for (index, service) in services.each().enumerate() {
        let rows = service_picture(service);
        let place = at([SERVICES_AT[0] + SERVICE_STEP * index as f32, SERVICES_AT[1]]);
        let cell = own_service(service).and_then(|index| own[index]);
        if own_picture(batch, atlas, cell, place, 32. * scale)? {
            continue;
        }
        let texel = |x: usize, y: usize| levels(rows[y][x]);
        paint_picture(batch, atlas, [SERVICE_PX; 2], texel, place, scale)?;
    }
    if let Some(quest) = quest {
        let rows = quest_picture(quest);
        let above = at(QUEST_AT);
        let place = if above[1] < 0. {
            at(QUEST_BESIDE)
        } else {
            above
        };
        // The player's own quest marks are eleven pixels large, and are drawn twice as large.
        if own_picture(batch, atlas, own[own_quest(quest)], place, 64. * scale)? {
            return Ok(());
        }
        let texel = |x: usize, y: usize| levels(rows[y][x]);
        paint_picture(batch, atlas, QUEST_PX, texel, place, scale)?;
    }
    Ok(())
}

/// Which pixels each drawn picture covers, whatever their colour.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn shapes(services: Services, quest: Option<QuestMark>) -> Vec<Vec<bool>> {
    fn covered<const W: usize>(rows: &[&[u8; W]]) -> Vec<bool> {
        rows.iter()
            .flat_map(|row| row.iter().map(|texel| levels(*texel).is_some()))
            .collect()
    }
    services
        .each()
        .map(|service| covered(service_picture(service)))
        .chain(quest.map(|quest| covered(quest_picture(quest))))
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;

    const EVERY: Services = Services(15);
    const BAR: [f32; 2] = [100., 60.];

    /// The left, upper, right and lower edge of what is drawn, after checking that no two parts
    /// of it overlap.
    fn bounds(
        services: Services,
        quest: Option<QuestMark>,
        bar: [f32; 2],
        scale: f32,
    ) -> Result<[f32; 4], Box<dyn std::error::Error>> {
        let world = crate::map::World::builtin()?;
        let mut batch = SpriteBatch::new();
        draw(&mut batch, world.atlas(), services, quest, &[None; 6], bar, scale)?;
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
        assert_eq!(shapes.len(), 6);
        for (index, shape) in shapes.iter().enumerate() {
            assert!(!shapes[..index].contains(shape), "{index}");
        }
        for texel in Services::ALL
            .into_iter()
            .flat_map(|service| service_picture(service).iter().flat_map(|row| row.iter()))
            .chain([OFFER, HAND_IN].iter().flatten().flat_map(|row| row.iter()))
        {
            assert!(*texel == b'.' || levels(*texel).is_some(), "{texel}");
        }
    }

    #[test]
    fn several_services_stand_in_one_row_clear_of_the_bar_and_the_name()
    -> Result<(), Box<dyn std::error::Error>> {
        for scale in [1., 2.] {
            let mut left = f32::MIN;
            // One more service each time: the row grows to the right only.
            for services in [Services(1), Services(3), Services(7), EVERY] {
                let edges = bounds(services, None, BAR, scale)?;
                assert!(edges[2] > left);
                left = edges[2];
                // The bar is four pixels high and the name is above it.
                assert!(edges[1] >= BAR[1] + 4. * scale);
                assert!(edges[3] <= BAR[1] + (SERVICES_AT[1] + SERVICE_PX as f32) * scale);
            }
        }
        // Without the services before it, a service takes the first place.
        assert!(bounds(Services::HIRELING, None, BAR, 1.)?[2] <= BAR[0] + 27. + 16.);
        Ok(())
    }

    #[test]
    fn the_quest_mark_is_larger_and_above_the_services_and_the_name()
    -> Result<(), Box<dyn std::error::Error>> {
        for quest in [QuestMark::Offer, QuestMark::HandIn] {
            for scale in [1., 1.5] {
                let row = bounds(EVERY, None, BAR, scale)?;
                let mark = bounds(Services(0), Some(quest), BAR, scale)?;
                assert!(mark[3] - mark[1] > row[3] - row[1]);
                // A line of the name is twelve pixels high.
                assert!(mark[3] <= BAR[1] - 12. * scale);
                assert!(mark[1] >= 0.);
                bounds(EVERY, Some(quest), BAR, scale)?;
            }
            // Under the upper edge of the map the name is at the edge, and the bar below it.
            let bar = [BAR[0], 12.];
            let mark = bounds(Services(0), Some(quest), bar, 1.)?;
            assert!(mark[1] >= bar[1] + 4. && mark[2] <= bar[0]);
            bounds(EVERY, Some(quest), bar, 1.)?;
        }
        Ok(())
    }

    #[test]
    fn the_players_own_pictures_take_the_places_of_the_built_in_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        let world = crate::map::World::builtin()?;
        let atlas = world.atlas();
        let own = [0, 1, 2, 3, 4, 5].map(Some);
        let services = Services(Services::TRADE.0 | Services::TRAVEL.0 | Services::HIRELING.0);
        let mut batch = SpriteBatch::new();
        draw(&mut batch, atlas, services, Some(QuestMark::HandIn), &own, BAR, 1.)?;
        let drawn: Vec<_> = batch.instances().iter().map(|quad| (quad.position, quad.uv)).collect();
        let left = BAR[0] + SERVICES_AT[0];
        let top = BAR[1] + SERVICES_AT[1];
        let expected = [
            ([left, top], 1),
            ([left + SERVICE_STEP, top], 2),
            ([left + 2. * SERVICE_STEP, top], 3),
            ([BAR[0] + QUEST_AT[0], BAR[1] + QUEST_AT[1]], 5),
        ];
        assert_eq!(drawn.len(), expected.len());
        for (drawn, (place, cell)) in drawn.into_iter().zip(expected) {
            assert_eq!(drawn, (place, atlas.uv_rect(cell)?));
        }
        // A bank has no picture of the player's own.
        let mut bank = SpriteBatch::new();
        draw(&mut bank, atlas, Services::BANK, None, &own, BAR, 1.)?;
        assert!(bank.len() > 1);
        Ok(())
    }
}
