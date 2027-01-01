//! Which picture of the player's own folder stands for a state of the shrine window.
use super::{
    super::parts::{self, LocalPicture, Pictured, Symbol},
    *,
};
use crate::bevy_shell::local_art::Art;
pub use parts::imbuements::{EMPTY, effect, imbuement};

const CROSSHAIR: LocalPicture = LocalPicture::whole("cursors/cursor-crosshair.png", 23, 23);

fn level(tier: u8) -> Option<LocalPicture> {
    Some(match tier {
        1 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-basic.png", 8, 9),
        2 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-intricate.png", 18, 9),
        3 => LocalPicture::whole("images/imbuing/icon-imbuementlevel-powerful.png", 28, 9),
        _ => return None,
    })
}

/// The picture that stands for a slot or an imbuement.
fn tile(panel: &ImbuePanel, kind: Kind) -> Option<LocalPicture> {
    let window = panel.window.as_ref()?;
    match kind {
        Kind::Slot(slot) => {
            let applied = window.applied.iter().find(|applied| applied.slot == slot);
            applied.map_or(Some(EMPTY), |applied| {
                imbuement(applied.family, applied.tier)
            })
        }
        Kind::Offer(index) => {
            let offer = window.offers.get(index)?;
            imbuement(offer.family, offer.tier)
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
    if let Some(picture) = tile(panel, kind) {
        commands.entity(button).try_insert(Pictured {
            picture,
            side: 66.,
            middle: matches!(kind, Kind::Offer(_)),
            hover: label.trim_start_matches("> ").to_owned(),
        });
    }
    if let Kind::BaseType(tier) = kind
        && let Some(picture) = level(tier)
    {
        // The dots stand at the left end, the name stays in the middle.
        let dots = parts::exact(commands, skins, button, picture);
        commands
            .entity(dots)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.position_type = PositionType::Absolute;
                node.left = px(6.);
            });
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
    // `imbuementitem.lua` says under the pointer what the button does.
    let hover = match kind {
        Kind::Apply => localized(
            "Apply the selected imbuement. This will consume the required astral sources and gold.",
            "Nałóż wybrane nasycenie. Zużyje to wymagane materiały i złoto.",
        ),
        Kind::Clear => localized(
            "Your needs have changed? Click here to clear the imbuement from your item for a fee.",
            "Potrzebujesz czegoś innego? Kliknij, aby za opłatą usunąć nasycenie z przedmiotu.",
        ),
        _ => label,
    };
    commands.entity(button).try_insert((
        parts::HoverText(hover.to_owned()),
        Symbol {
            pictures,
            size: [128., 66.],
            hover: hover.to_owned(),
        },
    ));
}

/// The crown in the corner of an imbuement for premium players only.
pub(super) fn crown(commands: &mut Commands, skins: &Skins, offer: Entity) {
    let crown = LocalPicture::whole("images/premium/icon-banner-premium-16x16.png", 16, 16);
    let crown = parts::icon(commands, skins, offer, crown, 16.);
    commands
        .entity(crown)
        .try_insert((Name::new("imbuing.premium"), ZIndex(1), Pickable::IGNORE))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.margin = UiRect::ZERO;
            node.top = px(2.);
            node.right = px(2.);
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

/// The arrow from the materials to the button that uses them.
pub(super) fn arrow(commands: &mut Commands, skins: &Skins, content: Entity) {
    let arrow = LocalPicture::whole("images/icon-arrow-rightlarge.png", 14, 25);
    let arrow = parts::exact(commands, skins, content, arrow);
    commands
        .entity(arrow)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(318.);
            node.top = px(33.);
        });
}

/// The coin after a price.
pub(super) fn coin(commands: &mut Commands, skins: &Skins, balance: Entity) {
    let coin = LocalPicture::whole("images/icon-goldcoin.png", 9, 9);
    let coin = parts::icon(commands, skins, balance, coin, 9.);
    commands
        .entity(coin)
        .entry::<Node>()
        .and_modify(|mut node| node.margin = UiRect::left(px(3.)));
}
