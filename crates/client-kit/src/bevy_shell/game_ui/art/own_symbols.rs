//! Toolbar buttons made of the player's own grey button and one symbol.
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::prelude::*;

/// Toolbar buttons of which the player has only the symbol: it is laid on the grey button, a
/// symbol above [`LARGEST`] made smaller.
pub const SYMBOLS: &[(&str, Art)] = &[
    (
        "control-manage",
        Art::new("images/skin/classic/icon-add.png", 12, 12),
    ),
    (
        "control-manage-shortcuts",
        Art::new("images/skin/classic/icon-add.png", 12, 12),
    ),
    (
        "control-achievements",
        Art::new("images/icon-achievement.png", 11, 11),
    ),
    (
        "control-boss-cooldowns",
        Art::new("images/icon-cooldown-running.png", 10, 15),
    ),
    (
        "control-cast-chat",
        Art::new("images/icon-viewers.png", 11, 7),
    ),
    (
        "control-cast-settings",
        Art::new("images/icon-streamers.png", 11, 7),
    ),
    (
        "control-character-effects",
        Art::new("images/icon-character-generalstats-misc.png", 13, 13),
    ),
    (
        "control-conditions",
        Art::new("images/icon-character-generalstats-overview.png", 13, 13),
    ),
    (
        "control-arenas",
        Art::new("images/icon-character-battleresults.png", 13, 13),
    ),
    (
        "control-battle-instinct",
        Art::new("images/skin/classic/icon-damage.png", 11, 11),
    ),
    (
        "control-daily-boost",
        Art::new("images/icon-star-gold.png", 9, 10),
    ),
    (
        "control-exiva-lists",
        Art::new("images/icon-exiva.png", 12, 12),
    ),
    (
        "control-guild-bank",
        Art::new("images/icon-guildaccount.png", 12, 12),
    ),
    (
        "control-guild-wars",
        Art::new("images/creatures/player-state-guildwar-flag.png", 9, 9),
    ),
    (
        "control-guildhall",
        Art::new("images/icon-map-house.png", 12, 12),
    ),
    (
        "control-house-move-out",
        Art::new("images/icon-arrowskiptoend.png", 8, 9),
    ),
    (
        "control-house-podium",
        Art::new("store/Product_HouseEquipment_PodiumOfTenacity.png", 64, 64),
    ),
    (
        "control-house-transfer",
        Art::new("images/icon-charactertrade.png", 15, 15),
    ),
    (
        "control-hireling",
        Art::new("images/skin/classic/icon-battlelist-npc.png", 16, 14),
    ),
    (
        "control-party-effects",
        Art::new("images/skin/classic/icon-partyhunt-widget.png", 12, 12),
    ),
    (
        "control-item-hotkeys",
        Art::new("images/icon-equipmentdetails.png", 32, 28),
    ),
    (
        "control-potion-durations",
        Art::new("images/skin/classic/icon-wasteanalyser-widget.png", 12, 12),
    ),
    (
        "control-raid-schedule",
        Art::new("images/icon-raid.png", 16, 16),
    ),
    (
        "control-world-events",
        Art::new("images/news/icon-seasonalevent.png", 11, 11),
    ),
    (
        "control-rest-status",
        Art::new("images/icon-star-silver.png", 9, 10),
    ),
    (
        "control-change-channel",
        Art::new("images/icon-refresh.png", 13, 13),
    ),
    (
        "control-toggle-top-menu",
        Art::new("images/icon-interface.png", 13, 10),
    ),
    (
        "control-chat",
        Art::new("images/icon-resize-chat.png", 13, 13),
    ),
    (
        "control-imbuing",
        Art::new(
            "images/skin/classic/icon-imbuementtracker-widget.png",
            12,
            12,
        ),
    ),
    (
        "control-imbuements",
        Art::new(
            "images/skin/classic/icon-imbuementtracker-widget.png",
            12,
            12,
        ),
    ),
    (
        "control-inspection",
        Art::new("images/icon-search.png", 13, 13),
    ),
    (
        "control-loot-containers",
        Art::new("images/icon-loot-container.png", 7, 9),
    ),
    (
        "control-map-overview",
        Art::new("images/icon-map-pointofinterest.png", 16, 16),
    ),
    (
        "control-minimap",
        Art::new("images/icon-resize-mapwindow.png", 13, 13),
    ),
    (
        "control-npc-trade",
        Art::new("images/skin/classic/icon-trade.png", 12, 12),
    ),
    (
        "control-outfit",
        Art::new("images/icon-character-outfitsmounts.png", 13, 13),
    ),
    (
        "control-premium",
        Art::new("images/premium/icon-banner-premium-16x16.png", 16, 16),
    ),
    (
        "control-private-channels",
        Art::new("images/icon-invite.png", 11, 13),
    ),
    (
        "control-report-bug",
        Art::new("images/icon-exclamationmark.png", 4, 9),
    ),
    (
        "control-report-player",
        Art::new("images/icon-mute-idle.png", 12, 13),
    ),
    (
        "control-rule-violation-record",
        Art::new("images/icon-summary.png", 6, 8),
    ),
    (
        "control-welcome-back",
        Art::new("images/icon-store-home.png", 13, 13),
    ),
    (
        "control-action-bars",
        Art::new("images/icon-controls.png", 13, 9),
    ),
    (
        "control-prey-widget",
        Art::new("images/icon-prey-preycreature.png", 29, 29),
    ),
    (
        "control-weapon-proficiency",
        Art::new("images/icon-proficiencytree-open-button.png", 15, 12),
    ),
    (
        "control-guild",
        Art::new("images/skin/classic/icon-battlelist-own-guild.png", 20, 20),
    ),
    (
        "control-boss-rewards",
        Art::new("images/icon-cyclopedia-bossslots.png", 32, 32),
    ),
    (
        "control-character-information",
        Art::new("images/icon-playerdetails.png", 30, 28),
    ),
    (
        "control-bestiary",
        Art::new("images/icon-cyclopedia-monsterinfo.png", 32, 32),
    ),
    (
        "control-cyclopedia-map",
        Art::new("images/icon-cyclopedia-map.png", 31, 30),
    ),
    ("control-depot", Art::new("images/icon-depot.png", 31, 24)),
    (
        "control-houses",
        Art::new("images/icon-cyclopedia-houses.png", 23, 29),
    ),
    (
        "control-inventory",
        Art::new("images/inventory-back.png", 32, 32),
    ),
    (
        "control-market",
        Art::new("images/icon-marketchest.png", 29, 30),
    ),
    (
        "control-outfit-memorial",
        Art::new("images/skin/classic/icon-goldenoutfit.png", 32, 32),
    ),
    (
        "control-stash",
        Art::new("images/icon-supplystash.png", 32, 32),
    ),
    (
        "control-store-inbox",
        Art::new("images/icon-inbox.png", 30, 25),
    ),
    (
        "control-animus-mastery",
        Art::new("images/indicator_soulcore.png", 20, 20),
    ),
    (
        "control-task-tracker",
        Art::new(
            "images/skin/classic/icon-bountytalisman-weekly-tasks.png",
            32,
            32,
        ),
    ),
    (
        "control-friends",
        Art::new("images/social/icon-friends-friendlist.png", 32, 32),
    ),
    (
        "combat-offensive",
        Art::new("images/monster-icon-melee.png", 9, 9),
    ),
    (
        "combat-defensive",
        Art::new("images/monster-icon-mitigation.png", 9, 9),
    ),
    (
        "combat-balanced",
        Art::new("images/skin/classic/icon-balance.png", 11, 11),
    ),
    (
        "control-bestiary-tracker",
        Art::new("images/skin/classic/icon-bestiarytracker.png", 15, 12),
    ),
    (
        "control-bosstiary-tracker",
        Art::new("images/skin/classic/icon-bosstiarytracker.png", 15, 14),
    ),
    (
        "control-imbuement-tracker",
        Art::new(
            "images/skin/classic/icon-imbuementtracker-button.png",
            15,
            14,
        ),
    ),
    (
        "control-lens-help",
        Art::new("images/skin/classic/icon-lenshelp.png", 8, 13),
    ),
    (
        "control-player-guide",
        Art::new(
            "images/skin/classic/icon-playerguidewidget-button.png",
            14,
            13,
        ),
    ),
    (
        "control-prey",
        Art::new("images/skin/classic/icon-preydialogue.png", 14, 13),
    ),
    (
        "control-quest-tracker",
        Art::new("images/skin/classic/icon-questtracker.png", 13, 14),
    ),
    (
        "control-task-board",
        Art::new("images/skin/classic/icon-taskboard-button.png", 13, 18),
    ),
    (
        "control-wheel",
        Art::new("images/skin/classic/icon-skillwheeldialog.png", 14, 14),
    ),
];
pub const GREY: [Art; 2] = [
    Art::new("images/skin/classic/button-grey-up.png", 98, 40),
    Art::new("images/skin/classic/button-grey-down.png", 98, 40),
];
/// The longest side of a symbol that is laid on its button as it is, and that of a reduced one.
const LARGEST: u32 = 18;
const REDUCED: u32 = 16;
/// The released and the pressed grey button from its corners, with the symbol in the middle.
pub(super) fn symbol(local: &LocalArt, art: Art) -> Option<Image> {
    let mut parts = Vec::new();
    for (button, x) in GREY.into_iter().zip([0, 20]) {
        for (from, to) in [
            ([0, 0], [0, 0]),
            ([button.width - 10, 0], [10, 0]),
            ([0, button.height - 10], [0, 10]),
            ([button.width - 10, button.height - 10], [10, 10]),
        ] {
            parts.push((button, [from[0], from[1], 10, 10], [x + to[0], to[1]]));
        }
    }
    let mut sheet = local.sheet([40, 20], &parts)?;
    let picture = local.read(art)?;
    let longest = art.width.max(art.height);
    let [width, height] = [art.width, art.height].map(|side| {
        if longest > LARGEST {
            (side * REDUCED / longest).max(1)
        } else {
            side
        }
    });
    let small = shrunk(
        picture.data.as_ref()?,
        [art.width, art.height],
        [width, height],
    )?;
    let [left, top] = [(20 - width) / 2, (20 - height) / 2];
    let pixels = sheet.data.as_mut()?;
    for down in [0, 1] {
        for (y, row) in (0..).zip(small.chunks_exact(width as usize)) {
            for (x, &colour) in (0..).zip(row) {
                let at = (top + down + y) * 40 + 20 * down + left + down + x;
                // The control buttons are grey: a reduced picture of another window loses its colours.
                let colour = if longest > LARGEST {
                    grey(colour)
                } else {
                    colour
                };
                lay(pixels, at as usize, colour)?;
            }
        }
    }
    Some(sheet)
}
/// The picture in `to` pixels, each the mean of those it covers.
fn shrunk(from: &[u8], [w, h]: [u32; 2], [to_w, to_h]: [u32; 2]) -> Option<Vec<[u8; 4]>> {
    let mut small = Vec::new();
    for y in 0..to_h {
        for x in 0..to_w {
            let (mut sum, mut alpha, mut count) = ([0_u32; 3], 0, 0);
            for from_y in y * h / to_h..((y + 1) * h).div_ceil(to_h) {
                for from_x in x * w / to_w..((x + 1) * w).div_ceil(to_w) {
                    let at = ((from_y * w + from_x) * 4) as usize;
                    let &[r, g, b, a] = from.get(at..at + 4)?.first_chunk()?;
                    for (sum, colour) in sum.iter_mut().zip([r, g, b]) {
                        *sum += u32::from(colour) * u32::from(a);
                    }
                    alpha += u32::from(a);
                    count += 1;
                }
            }
            let [r, g, b] = sum.map(|colour| (colour / alpha.max(1)) as u8);
            small.push([r, g, b, (alpha / count.max(1)) as u8]);
        }
    }
    Some(small)
}
/// The brightness of a colour.
fn grey([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    let light = (u32::from(r) * 30 + u32::from(g) * 59 + u32::from(b) * 11) / 100;
    // The symbols of the other buttons are light: 192 at their brightest.
    let light = (light * 3 / 2).min(192) as u8;
    [light, light, light, a]
}
/// Lays a colour over the pixel with this number.
fn lay(pixels: &mut [u8], at: usize, [r, g, b, a]: [u8; 4]) -> Option<()> {
    let under = pixels.get_mut(at * 4..at * 4 + 3)?;
    let a = u32::from(a);
    for (under, over) in under.iter_mut().zip([r, g, b]) {
        *under = ((u32::from(over) * a + u32::from(*under) * (255 - a)) / 255) as u8;
    }
    Some(())
}

#[test]
fn a_large_symbol_is_made_smaller_and_a_clear_one_shows_the_button() -> Result<(), &'static str> {
    let red = [200, 0, 0, 255].repeat(2);
    let clear = [0, 0, 0, 0].repeat(2);
    // Two rows of red over two clear ones become one of each.
    let small = shrunk(
        &[red.clone(), red, clear.clone(), clear].concat(),
        [2, 4],
        [1, 2],
    );
    assert_eq!(small, Some(vec![[200, 0, 0, 255], [0, 0, 0, 0]]));
    assert_eq!(grey([200, 0, 0, 255]), [90, 90, 90, 255]);
    assert_eq!(grey([255, 255, 255, 7]), [192, 192, 192, 7]);
    let mut pixels = vec![50, 60, 70, 255, 50, 60, 70, 255];
    lay(&mut pixels, 1, [250, 0, 0, 255]).ok_or("no pixel")?;
    lay(&mut pixels, 0, [250, 0, 0, 0]).ok_or("no pixel")?;
    assert_eq!(pixels, [50, 60, 70, 255, 250, 0, 0, 255]);
    Ok(())
}
