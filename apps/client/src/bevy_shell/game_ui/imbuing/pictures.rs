//! Which picture of the player's own folder stands for a state of the shrine window.
use super::{
    super::parts::{self, LocalPicture, Symbol},
    *,
};
use crate::bevy_shell::local_art::Art;

const EMPTY: LocalPicture = LocalPicture::whole("images/imbuing/imbuing-slot-empty.png", 64, 64);
const CROSSHAIR: LocalPicture = LocalPicture::whole("cursors/cursor-crosshair.png", 23, 23);

/// The place of an imbuement in the strip: `iconid` of the imported
/// `imports/canary/imbuements-xml/imbuements.xml`, with one cell for each tier.
fn imbuement(family: u8, tier: u8) -> Option<LocalPicture> {
    let first = match family {
        1 => 1,        // Strike
        3 => 25,       // Lich Shroud
        4 => 28,       // Snake Skin
        5 => 31,       // Cloud Fabric
        6 => 34,       // Dragon Hide
        7 => 37,       // Demon Presence
        8 => 40,       // Quara Scale
        9 => 76,       // Featherweight
        10 => 73,      // Swiftness
        11 => 46,      // Vampirism
        12 => 49,      // Void
        13 | 26 => 79, // Vibrancy
        14 => 52,      // Chop
        15 => 55,      // Bash
        16 => 58,      // Precision
        17 => 61,      // Punch
        18 => 64,      // Epiphany
        19 => 67,      // Blockade
        20 => 70,      // Slash
        21 => 13,      // Scorch
        22 => 7,       // Venom
        23 => 19,      // Frost
        24 => 10,      // Electrify
        25 => 4,       // Reap
        _ => return None,
    };
    let step = u32::from(tier.checked_sub(1).filter(|step| *step < 3)?);
    Some(LocalPicture {
        cell: Some([(first + step) * 64, 0, 64, 64]),
        ..LocalPicture::whole("images/imbuing/imbuement-icons.png", 5248, 64)
    })
}

fn level(tier: u8) -> Option<LocalPicture> {
    Some(match tier {
        1 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-basic.png", 8, 9),
        2 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-intricate.png", 18, 9),
        3 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-powerful.png", 28, 9),
        _ => return None,
    })
}

/// The picture before the words of a slot, a tier or an imbuement, and its size.
fn before(panel: &ImbuePanel, kind: Kind) -> Option<(LocalPicture, f32)> {
    let window = panel.window.as_ref()?;
    match kind {
        Kind::Slot(slot) => {
            let applied = window.applied.iter().find(|applied| applied.slot == slot);
            let picture = applied.map_or(Some(EMPTY), |applied| {
                imbuement(applied.family, applied.tier)
            });
            Some((picture?, 32.))
        }
        Kind::BaseType(tier) => Some((level(tier)?, 28.)),
        Kind::Offer(index) => {
            let offer = window.offers.get(index)?;
            Some((imbuement(offer.family, offer.tier)?, 32.))
        }
        _ => None,
    }
}

const fn action(on: &'static str, off: &'static str, [width, height]: [u32; 2]) -> [Art; 2] {
    [Art::new(on, width, height), Art::new(off, width, height)]
}

/// Called before the caption is added, so that the picture stands in front of it.
pub(super) fn dress(
    commands: &mut Commands,
    skins: &Skins,
    button: Entity,
    panel: &ImbuePanel,
    (kind, label): (Kind, &str),
) {
    if let Some((picture, size)) = before(panel, kind) {
        parts::icon(commands, skins, button, picture, size);
    }
    let pictures = match kind {
        Kind::Apply => action(
            "images/imbuing/imbuing-icon-imbue-active.png",
            "images/imbuing/imbuing-icon-imbue-disabled.png",
            [61, 60],
        ),
        Kind::Clear => action(
            "images/imbuing/imbuing-icon-remove-active.png",
            "images/imbuing/imbuing-icon-remove-disabled.png",
            [61, 60],
        ),
        Kind::RequestProtection => action(
            "images/imbuing/imbuing-icon-useprotection-active.png",
            "images/imbuing/imbuing-icon-useprotection-disabled.png",
            [62, 53],
        ),
        _ => return,
    };
    commands.entity(button).try_insert(Symbol {
        pictures,
        size: [128., 66.],
        hover: label.to_owned(),
    });
}

/// The crosshair on the button that picks an item, in place of the drawn one.
pub(super) fn crosshair(commands: &mut Commands, button: Entity, drawn: Entity) {
    let mark = parts::over(commands, button, CROSSHAIR, drawn, 23.);
    commands
        .entity(mark)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(40.);
            node.top = px(16.);
        });
}

/// The coin after the gold balance.
pub(super) fn coin(commands: &mut Commands, skins: &Skins, balance: Entity) {
    let coin = LocalPicture::whole("images/icon-goldcoin.png", 9, 9);
    let coin = parts::icon(commands, skins, balance, coin, 9.);
    commands
        .entity(coin)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = UiRect::left(px(3.)));
}
