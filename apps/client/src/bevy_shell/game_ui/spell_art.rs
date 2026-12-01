//! Shared spell sheet rendering and vocation preview cells.
use bevy::prelude::*;

pub(super) const SHEET: &str = "images/game/spells/spell-icons-32x32.png";

pub(super) const fn vocation_spells(vocation: u8) -> Option<[(&'static str, u8); 2]> {
    Some(match vocation {
        1 => [("Fierce Berserk", 21), ("Front Sweep", 19)],
        2 => [("Great Fire Wave", 102), ("Great Energy Beam", 41)],
        3 => [("Terra Wave", 46), ("Ice Burst", 153)],
        4 => [("Divine Missile", 38), ("Divine Grenade", 155)],
        5 => [("Greater Flurry of Blows", 177), ("Focus Serenity", 169)],
        _ => return None,
    })
}

pub(super) fn cell_fits(image: &Image, cell: u8) -> bool {
    let rect = cell_rect(cell);
    rect.max.x <= image.width() as f32 && rect.max.y <= image.height() as f32
}

pub(super) fn image(assets: &AssetServer, cell: u8) -> ImageNode {
    ImageNode {
        image: assets.load(SHEET),
        rect: Some(cell_rect(cell)),
        ..default()
    }
}

fn cell_rect(cell: u8) -> Rect {
    let x = f32::from(cell) * 32.;
    Rect::new(x, 0., x + 32., 32.)
}
