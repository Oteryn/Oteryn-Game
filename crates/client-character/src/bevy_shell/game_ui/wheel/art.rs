//! Which of the player's own pictures stands for a perk, a mod, a grade or a price. The cells of
//! the strips follow the numbers of the pinned catalogue; a name or number that has no certain
//! cell has no picture here.
use super::parts::LocalPicture;
use super::*;
use crate::bevy_shell::local_art::Art;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::wheel_presentation;

pub const MEDIUM: Art = Art::new(
    "images/skillwheel/icons-skillwheel-mediumperks.png",
    1860,
    30,
);
pub const LARGE: Art = Art::new("images/skillwheel/icons-skillwheel-largeperks.png", 544, 34);
const SMALL: Art = Art::new("images/skillwheel/icons-skillwheel-smallperks.png", 208, 16);
const BASIC: Art = Art::new("images/skillwheel/icons-skillwheel-basicmods.png", 1470, 30);
const SUPREME: Art = Art::new(
    "images/skillwheel/icons-skillwheel-suprememods.png",
    3990,
    35,
);

pub(super) const WHEEL_TAB: LocalPicture =
    LocalPicture::whole("images/icon-skillwheel-large.png", 26, 26);
pub(super) const GEMS_TAB: LocalPicture =
    LocalPicture::whole("images/skillwheel/icon-gematelier.png", 32, 32);
pub(super) const WORKSHOP_TAB: LocalPicture =
    LocalPicture::whole("images/skillwheel/icon-fragmentworkshop.png", 32, 32);
pub(super) const GOLD: LocalPicture = LocalPicture::whole("images/icon-goldcoin.png", 9, 9);
/// Lesser and greater fragments.
pub(super) const FRAGMENTS: [LocalPicture; 2] = [
    LocalPicture::whole("images/skillwheel/icon-fragments-lesser.png", 12, 12),
    LocalPicture::whole("images/skillwheel/icon-fragments-greater.png", 12, 12),
];
const MIDDLE: LocalPicture =
    LocalPicture::whole("images/skillwheel/backdrop_grades_circle_mid.png", 54, 54);
/// The circles of the grades I to IV in the Fragment Workshop.
pub(super) const CIRCLES: [LocalPicture; 4] = [
    LocalPicture::whole(
        "images/skillwheel/backdrop_grades_circle_bottom.png",
        54,
        54,
    ),
    MIDDLE,
    MIDDLE,
    LocalPicture::whole("images/skillwheel/backdrop_grades_circle_top.png", 54, 54),
];

/// The colours of the grades I to IV behind a mod.
const MOD_GRADES: Art = Art::new("images/skillwheel/backdrop_modgrades.png", 450, 50);

/// The revelation perks in the order of their strip.
const REVELATIONS: [&str; 16] = [
    "Gift of Life",
    "Executioner's Throw",
    "Combat Mastery",
    "Avatar of Steel",
    "Divine Grenade",
    "Divine Empowerment",
    "Avatar of Light",
    "Beam Mastery",
    "Lord of Destruction",
    "Avatar of Storm",
    "Twin Bursts",
    "Blessing of the Grove",
    "Avatar of Nature",
    "Spiritual Outburst",
    "Ascetic",
    "Avatar of Balance",
];
/// The conviction perks from cell 5 on; cell 37 is the Gem Vessel.
const CONVICTIONS: [&str; 41] = [
    "Mana Leech",
    "Life Leech",
    "Weapon Skill Boost",
    "Battle Instinct",
    "Battle Healing",
    "Augmented Fierce Berserk",
    "Augmented Intense Wound Cleansing",
    "Augmented Front Sweep",
    "Augmented Groundshaker",
    "Augmented Shield Slam",
    "Distance Skill Boost",
    "Ballistic Mastery",
    "Positional Tactics",
    "Augmented Divine Caldera",
    "Augmented Divine Barrage",
    "Augmented Divine Dazzle",
    "Augmented Strong Ethereal Spear",
    "Augmented Ethereal Barrage",
    "Focus Mastery",
    "Augmented Great Fire Wave",
    "Augmented Energy Wave",
    "Augmented Special Spells",
    "Augmented Focus Spells",
    "Healing Link",
    "Augmented Forked Spells",
    "Augmented Terra Wave",
    "Augmented Strong Ice Wave",
    "Augmented Mass Healing",
    "Augmented Heal Friend",
    "Magic Skill Boost",
    "Runic Mastery",
    "Augmented Death Echo",
    "Gem Vessel",
    "Sanctuary",
    "Guiding Presence",
    "Fist Fighting Skill Boost",
    "Augmented Thousand Fist Blows",
    "Augmented Mass Spirit Mend",
    "Augmented Mystic Repulse",
    "Augmented Chained Penance",
    "Augmented Flurry of Blows",
];
/// The first of the cells that show a revelation perk with a crown.
const CROWNED: usize = 46;

/// A square cell of a strip that is as high as its cells.
fn cell(strip: Art, index: usize) -> Option<LocalPicture> {
    let side = strip.height;
    let x = u32::try_from(index).ok()?.checked_mul(side)?;
    (x < strip.width).then_some(LocalPicture {
        art: strip,
        cell: Some([x, 0, side, side]),
    })
}
/// The perk whose name has the letters of this key of the server.
pub(super) fn perk_named(key: &str) -> Option<&'static str> {
    let plain = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|letter| letter.to_ascii_lowercase())
            .collect()
    };
    let key = plain(key);
    REVELATIONS
        .into_iter()
        .chain(CONVICTIONS)
        .find(|name| plain(name) == key)
}
fn place(names: &[&str], name: &str) -> Option<usize> {
    names.iter().position(|known| *known == name)
}

pub(super) fn revelation(name: &str) -> Option<LocalPicture> {
    cell(LARGE, place(&REVELATIONS, name)?)
}
/// The icon of a slice's conviction perk; `revelation` is the perk of the slice's corner.
fn conviction(name: &str, revelation: &str) -> Option<LocalPicture> {
    let index = if name == "Revelation Mastery" {
        CROWNED + place(&REVELATIONS, revelation)?
    } else {
        5 + place(&CONVICTIONS, name)?
    };
    cell(MEDIUM, index)
}
/// The icon of what each point gives.
fn dedication(lines: &[String]) -> Option<LocalPicture> {
    let has = |name: &str| lines.iter().any(|line| line.starts_with(name));
    let index = match (has("Maximum health"), has("Maximum mana")) {
        (true, true) => 2,
        (true, false) => 0,
        (false, true) => 1,
        _ if has("Capacity") => 3,
        _ if has("Mitigation") => 4,
        _ => return None,
    };
    cell(SMALL, index)
}
/// The icons of all slices: of the conviction perk and of what a point gives.
pub fn slices(reply: &wheel_presentation::Reply) -> Vec<[Option<LocalPicture>; 2]> {
    reply
        .nodes
        .iter()
        .map(|node| {
            let perk = reply.revelations.get(usize::from(node.domain));
            let name = if model::is_vessel_node(&node.name) {
                "Gem Vessel"
            } else {
                node.name.as_str()
            };
            [
                conviction(name, perk.map_or("", |perk| perk.name.as_str())),
                dedication(&node.per_point),
            ]
        })
        .collect()
}
/// The icon of a mod, by its number in the catalogue.
pub fn modifier((kind, id): Modifier) -> Option<LocalPicture> {
    let id = usize::from(id);
    match (kind, id) {
        (0, _) => cell(BASIC, id),
        // The server gives these two the other's effect; the arrow shows the effect.
        (1, 82) => cell(SUPREME, 83),
        (1, 83) => cell(SUPREME, 82),
        // The catalogue does not name the first two; the sign of the third is not its effect.
        (1, 94 | 95 | 105) => None,
        (1, _) => cell(SUPREME, id),
        _ => None,
    }
}

/// A picture beside or over what the window shows; without the file it is not there.
pub(super) fn optional(picture: LocalPicture) -> Picture {
    Picture::Local(picture, Box::default())
}

/// A small picture and a text in one line.
pub(super) fn priced(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    picture: LocalPicture,
) -> Entity {
    let line = shell::group(commands, parent, sheet::named("wheel.priced"));
    parts::icon(commands, skins, line, picture, 12.);
    line
}

/// Puts a picture at a fixed place of its parent, over what else is there.
pub(super) fn put(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    picture: LocalPicture,
    [left, top, size]: [f32; 3],
) {
    let entity = parts::picture(commands, skins, parent, &optional(picture), size);
    commands
        .entity(entity)
        .try_insert(ZIndex(1))
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(left);
            node.top = px(top);
        });
}

/// The picture of a mod on the colour of its grade.
pub fn graded(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    icon: LocalPicture,
    grade: u8,
) -> Entity {
    let ground = cell(MOD_GRADES, usize::from(grade)).map_or(Picture::None, optional);
    let ground = parts::picture(commands, skins, parent, &ground, GROUND);
    let [_, _, side, _] = icon.cell.unwrap_or_default();
    let side = side as f32;
    let at = ((GROUND - side) / 2.).floor();
    put(commands, skins, ground, icon, [at, at, side]);
    ground
}
/// The side of the colour behind a mod.
pub(super) const GROUND: f32 = 50.;

/// The icons of a slice: the conviction perk in its middle and what a point gives beside it.
pub fn slice(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    index: usize,
    [conviction, dedication]: [Option<LocalPicture>; 2],
) {
    let middle = round::slice_centre(index);
    let from = middle - Vec2::splat(round::SIZE as f32 / 2.);
    // The original moves the icons of the innermost ring two pixels outwards.
    let shift = if from.length() < 40. {
        from.normalize_or_zero() * 2.
    } else {
        Vec2::ZERO
    };
    let corner = (middle + shift - Vec2::splat(15.)).round();
    if let Some(picture) = conviction {
        put(commands, skins, parent, picture, [corner.x, corner.y, 30.]);
    }
    if let Some(picture) = dedication {
        put(
            commands,
            skins,
            parent,
            picture,
            [corner.x - 3., corner.y + 17., 16.],
        );
    }
}
