//! The HUD's icons from the player's own pictures, put into the sheets the HUD already draws.
//! Each control changes by itself; one whose picture is absent keeps its present icon.
use super::local_icons::{Icons, MapStrips};
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::prelude::*;

/// The key under which the strip of character states is kept.
pub const STATES: &str = "player-state-flags";

macro_rules! up_down {
    ($file:literal) => {
        [
            concat!("images/", $file, "-up.png"),
            concat!("images/", $file, "-down.png"),
        ]
    };
}

/// Slot key and the released and the pressed picture.
pub type Pair = (&'static str, [&'static str; 2]);
pub const BUTTONS: &[Pair] = &[
    ("combat-chase", up_down!("button-follow")),
    ("combat-pvp-dove", up_down!("button-combat-dovemode")),
    ("combat-pvp-redfist", up_down!("button-combat-redfistmode")),
    (
        "combat-pvp-whitehand",
        up_down!("button-combat-whitehandmode"),
    ),
    (
        "combat-pvp-yellowhand",
        up_down!("button-combat-yellowhandmode"),
    ),
    ("combat-stand", up_down!("button-stand")),
    ("control-analysers", up_down!("button-analyticsselector")),
    ("control-battle", up_down!("button-battlelist")),
    ("control-boss-slots", up_down!("button-bossslots")),
    ("control-bosstiary", up_down!("button-bosstiary")),
    ("control-cyclopedia", up_down!("button-cyclopedia")),
    ("control-daily-rewards", up_down!("button-rewardwall")),
    ("control-forge", up_down!("button-exaltation-forge")),
    ("control-highscores", up_down!("button-highscores")),
    ("control-kill-tracker", up_down!("button-killtracker")),
    ("control-logout", up_down!("button-logout")),
    ("control-options", up_down!("button-options")),
    ("control-quest-log", up_down!("button-questlog")),
    ("control-skills", up_down!("button-skills")),
    ("control-social", up_down!("button-social")),
    ("control-spellbook", up_down!("button-spelllistwidget")),
    (
        "control-unjustified-points",
        up_down!("button-unjustpoints"),
    ),
    ("control-vip", up_down!("button-viplist")),
    ("minimap-floor-down", up_down!("automap-button-movedown")),
    ("minimap-floor-up", up_down!("automap-button-moveup")),
    ("minimap-full-map", up_down!("automap-button-cyclopediamap")),
    ("minimap-zoom-in", up_down!("automap-button-zoomin")),
    ("minimap-zoom-out", up_down!("automap-button-zoomout")),
];
pub const SMALL_BUTTONS: &[Pair] = &[
    (
        "inventory-blessings",
        [
            "images/blessings/button-blessings-grey-idle.png",
            "images/blessings/button-blessings-grey-pressed.png",
        ],
    ),
    (
        "inventory-maximise",
        up_down!("skin/classic/max-button-small"),
    ),
    (
        "inventory-minimise",
        up_down!("skin/classic/min-button-small"),
    ),
    ("widget-close", up_down!("skin/classic/exit-button-small")),
    ("widget-maximise", up_down!("skin/classic/max-button-small")),
    (
        "widget-menu",
        [
            "images/skin/classic/button-contextmenu-12x12-idle.png",
            "images/skin/classic/button-contextmenu-12x12-pressed.png",
        ],
    ),
    ("widget-minimise", up_down!("skin/classic/min-button-small")),
    ("widget-up", up_down!("skin/classic/container-level-up")),
];
/// Toolbar buttons of which the player has only the symbol: it is laid on the grey button.
pub const SYMBOLS: &[(&str, Art)] = &[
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
/// The released and the pressed grey button from its corners, with the symbol in the middle.
fn symbol(local: &LocalArt, art: Art) -> Option<Image> {
    let [left, top] = [(20 - art.width) / 2, (20 - art.height) / 2];
    let mut parts = Vec::new();
    for (button, down) in GREY.into_iter().zip([0, 1]) {
        let x = 20 * down;
        for (from, to) in [
            ([0, 0], [0, 0]),
            ([button.width - 10, 0], [10, 0]),
            ([0, button.height - 10], [0, 10]),
            ([button.width - 10, button.height - 10], [10, 10]),
        ] {
            parts.push((button, [from[0], from[1], 10, 10], [x + to[0], to[1]]));
        }
        parts.push((
            art,
            [0, 0, art.width, art.height],
            [x + left + down, top + down],
        ));
    }
    local.sheet([40, 20], &parts)
}

/// The marks of a creature by their number on the wire, from one: the strips hold them in the
/// order that `tibia_graphics` reads.
const SKULLS: [&str; 6] = [
    "skull-1", "skull-2", "skull-3", "skull-4", "skull-5", "skull-6",
];
const SHIELDS: [&str; 11] = [
    "shield-1",
    "shield-2",
    "shield-3",
    "shield-4",
    "shield-5",
    "shield-6",
    "shield-7",
    "shield-8",
    "shield-9",
    "shield-10",
    "shield-11",
];
pub const SKULL_STRIP: Art = Art::new("images/creatures/hud/flags/playerkiller.png", 66, 11);
pub const SHIELD_STRIP: Art = Art::new("images/creatures/hud/flags/party.png", 121, 11);
fn marks(shield: bool) -> &'static [&'static str] {
    if shield { &SHIELDS } else { &SKULLS }
}
/// The player's own picture of a skull or of a party shield.
pub fn mark(icons: Option<&Icons>, shield: bool, value: u8) -> Option<Handle<Image>> {
    let key = marks(shield).get(usize::from(value).checked_sub(1)?)?;
    icons?.get(key).map(|(image, _)| image.clone())
}
pub const PURSE: &[Pair] = &[("inventory-purse", up_down!("button-store-inbox"))];
pub const SIDEBAR: &[Pair] = &[
    ("sidebar-add", up_down!("button-sidebar-left-add")),
    ("sidebar-remove", up_down!("button-sidebar-left-remove")),
];

pub const BOOST: &[Pair] = &[(
    "status-xp-boost",
    [
        "images/button-storexp-noborder-idle.png",
        "images/button-storexp-noborder-pressed.png",
    ],
)];

/// Pictures without a pressed state.
pub const WHOLE: &[(&str, Art)] = &[
    ("bar-locked", Art::new("images/icon-locked.png", 8, 12)),
    ("bar-unlocked", Art::new("images/icon-unlocked.png", 8, 12)),
    (
        "battle-filter-druid",
        Art::new("images/skin/classic/icon-battlelist-druid.png", 16, 16),
    ),
    (
        "battle-filter-guild",
        Art::new("images/skin/classic/icon-battlelist-own-guild.png", 20, 20),
    ),
    (
        "battle-filter-knight",
        Art::new("images/skin/classic/icon-battlelist-knight.png", 16, 16),
    ),
    (
        "battle-filter-monk",
        Art::new("images/skin/classic/icon-battlelist-monk.png", 20, 20),
    ),
    (
        "battle-filter-monsters",
        Art::new("images/skin/classic/icon-battlelist-monster.png", 15, 14),
    ),
    (
        "battle-filter-non-skull",
        Art::new("images/skin/classic/icon-battlelist-skull.png", 16, 16),
    ),
    (
        "battle-filter-npcs",
        Art::new("images/skin/classic/icon-battlelist-npc.png", 16, 14),
    ),
    (
        "battle-filter-paladin",
        Art::new("images/skin/classic/icon-battlelist-paladin.png", 13, 16),
    ),
    (
        "battle-filter-party",
        Art::new("images/skin/classic/icon-battlelist-party.png", 15, 16),
    ),
    (
        "battle-filter-players",
        Art::new("images/skin/classic/icon-battlelist-players.png", 15, 16),
    ),
    (
        "battle-filter-sorcerer",
        Art::new("images/skin/classic/icon-battlelist-sorcerer.png", 16, 16),
    ),
    (
        "battle-filter-summons",
        Art::new("images/skin/classic/icon-battlelist-summon.png", 16, 16),
    ),
    (
        "minimap-rose",
        Art::new("images/automap-rose-idle.png", 43, 43),
    ),
    (
        "report-boss",
        Art::new("images/skin/classic/icon-bosstracker-widget.png", 12, 12),
    ),
    (
        "report-chart",
        Art::new(
            "images/skin/classic/icon-analyticsselector-widget.png",
            12,
            12,
        ),
    ),
    (
        "report-coins",
        Art::new("images/skin/classic/icon-lootanalyser-widget.png", 12, 12),
    ),
    (
        "report-drop",
        Art::new("images/skin/classic/icon-loottracker-widget.png", 12, 12),
    ),
    (
        "report-hunt",
        Art::new(
            "images/skin/classic/icon-huntingsessionanalyser-widget.png",
            12,
            12,
        ),
    ),
    (
        "report-impact",
        Art::new("images/skin/classic/icon-impactanalyser-widget.png", 12, 12),
    ),
    (
        "report-party",
        Art::new("images/skin/classic/icon-partyhunt-widget.png", 12, 12),
    ),
    (
        "report-potion",
        Art::new("images/skin/classic/icon-wasteanalyser-widget.png", 12, 12),
    ),
    (
        "report-shield",
        Art::new(
            "images/skin/classic/icon-defensiveanalyser-widget.png",
            12,
            12,
        ),
    ),
    (
        "report-xp",
        Art::new(
            "images/skin/classic/icon-progressanalyser-widget.png",
            12,
            12,
        ),
    ),
    ("slot-ammo", slot("images/inventory-hip.png")),
    ("slot-armor", slot("images/inventory-torso.png")),
    ("slot-backpack", slot("images/inventory-back.png")),
    ("slot-feet", slot("images/inventory-feet.png")),
    ("slot-head", slot("images/inventory-head.png")),
    ("slot-left-hand", slot("images/inventory-left-hand.png")),
    ("slot-legs", slot("images/inventory-legs.png")),
    ("slot-necklace", slot("images/inventory-neck.png")),
    ("slot-right-hand", slot("images/inventory-right-hand.png")),
    ("slot-ring", slot("images/inventory-finger.png")),
    (
        "small-control-analysers",
        Art::new(
            "images/skin/classic/icon-analyticsselector-widget.png",
            12,
            12,
        ),
    ),
    (
        "small-control-spellbook",
        Art::new("images/skin/classic/icon-spell-list-widget.png", 12, 12),
    ),
    (
        "small-control-vip",
        Art::new("images/skin/classic/icon-vip-widget.png", 12, 12),
    ),
    (
        "status-harmony",
        Art::new("images/icon-combopoint-filled.png", 13, 13),
    ),
    (
        "status-health",
        Art::new("images/hitpoints-symbol.png", 12, 11),
    ),
    ("status-mana", Art::new("images/mana-symbol.png", 12, 11)),
    (
        "status-serene",
        Art::new("images/icon-serene-on.png", 13, 13),
    ),
    (
        "widget-battle",
        Art::new("images/skin/classic/icon-battlelist.png", 12, 12),
    ),
    (
        "widget-skills",
        Art::new("images/skin/classic/icon-skills-widget.png", 12, 12),
    ),
];
pub const fn slot(file: &'static str) -> Art {
    Art::new(file, 32, 32)
}

pub type Part = (Art, [u32; 4], [u32; 2]);
const fn part(file: &'static str, width: u32, height: u32, to: [u32; 2]) -> Part {
    (Art::new(file, width, height), [0, 0, width, height], to)
}
/// The sheets of the chat window: the released picture at the left, the pressed one after it.
pub const SHEETS: &[(&str, [u32; 2], &[Part])] = &[
    (
        "console_buttons",
        [48, 111],
        &[
            part("images/console-buttonnew-up.png", 16, 16, [0, 0]),
            part("images/console-buttonnew-down.png", 16, 16, [16, 0]),
            part("images/console-buttonignore-up.png", 16, 16, [0, 32]),
            part("images/console-buttonignore-down.png", 16, 16, [16, 32]),
            part("images/console-buttonclose-up.png", 16, 16, [0, 48]),
            part("images/console-buttonclose-down.png", 16, 16, [16, 48]),
        ],
    ),
    (
        "console_messages",
        [32, 16],
        &[
            part("images/console-buttonmessages-up.png", 16, 16, [0, 0]),
            part("images/console-buttonmessages-down.png", 16, 16, [16, 0]),
        ],
    ),
    (
        "console_flash_left",
        [54, 18],
        &[
            part("images/console-buttonleft-up.png", 18, 16, [0, 1]),
            part("images/console-buttonleft-down.png", 18, 16, [18, 1]),
        ],
    ),
    (
        "console_flash_right",
        [54, 18],
        &[
            part("images/console-buttonright-up.png", 18, 16, [0, 1]),
            part("images/console-buttonright-down.png", 18, 16, [18, 1]),
        ],
    ),
    // An arrow that leads to a tab with something new.
    (
        "console_update_left",
        [18, 18],
        &[part(
            "images/console-buttonleft-update-up.png",
            18,
            16,
            [0, 1],
        )],
    ),
    (
        "console_update_right",
        [18, 18],
        &[part(
            "images/console-buttonright-update-up.png",
            18,
            16,
            [0, 1],
        )],
    ),
    (
        "console_say",
        [36, 18],
        &[
            part("images/icon-speech-say.png", 8, 4, [5, 7]),
            part("images/icon-speech-say.png", 8, 4, [24, 8]),
        ],
    ),
    (
        "console_whisper",
        [36, 18],
        &[
            part("images/icon-speech-whisper.png", 8, 2, [5, 8]),
            part("images/icon-speech-whisper.png", 8, 2, [24, 9]),
        ],
    ),
    (
        "console_yell",
        [36, 18],
        &[
            part("images/icon-speech-yell.png", 8, 7, [5, 5]),
            part("images/icon-speech-yell.png", 8, 7, [24, 6]),
        ],
    ),
    // The 41 cells of the strip that condition_art.rs cuts.
    (
        STATES,
        [369, 9],
        &[
            part("images/creatures/player-state-flags.png", 279, 9, [0, 0]),
            (
                Art::new("images/creatures/player-state-flags-client.png", 18, 9),
                [9, 0, 9, 9],
                [279, 0],
            ),
            part(
                "images/creatures/player-state-flags-rotten-blood.png",
                81,
                9,
                [288, 0],
            ),
        ],
    ),
];
pub const TIME: Art = Art::new("images/timedisplay-scroll.png", 124, 31);
pub const FLOORS: Art = Art::new("images/automap-indicator-maplayers.png", 224, 67);

pub fn fill(
    local: &mut LocalArt,
    images: &mut Assets<Image>,
    icons: &mut Icons,
    strips: &mut MapStrips,
) {
    for (pairs, [w, h], mode) in [
        (BUTTONS, [20, 20], 1),
        (SMALL_BUTTONS, [12, 12], 6),
        (PURSE, [34, 12], 9),
        (SIDEBAR, [9, 27], 10),
        (BOOST, [76, 14], 11),
    ] {
        for (key, [up, down]) in pairs {
            let sheet = local.made(images, key, |art| {
                art.sheet(
                    [2 * w, h],
                    &[part(up, w, h, [0, 0]), part(down, w, h, [w, 0])],
                )
            });
            if let Some(sheet) = sheet {
                icons.set(key, sheet, mode);
            }
        }
    }
    for (key, art) in SYMBOLS {
        if let Some(sheet) = local.made(images, key, |local| symbol(local, *art)) {
            icons.set(key, sheet, 1);
        }
    }
    for (strip, shield) in [(SKULL_STRIP, false), (SHIELD_STRIP, true)] {
        for (key, x) in marks(shield).iter().zip((0..).step_by(11)) {
            let cell = local.made(images, key, |art| {
                art.sheet([11, 11], &[(strip, [x, 0, 11, 11], [0, 0])])
            });
            if let Some(cell) = cell {
                icons.set(key, cell, 0);
            }
        }
    }
    for (key, art) in WHOLE {
        if let Some(image) = local.get(images, *art) {
            icons.set(key, image, 0);
        }
    }
    for (key, size, parts) in SHEETS {
        if let Some(sheet) = local.made(images, key, |art| art.sheet(*size, parts)) {
            icons.set(key, sheet, 0);
        }
    }
    if let Some(time) = local.get(images, TIME) {
        strips.time = Some(time);
    }
    if let Some(floors) = local.get(images, FLOORS) {
        strips.floors = Some(floors);
    }
}

/// The player's monk symbols and boost button are larger than the place of the built-in ones.
pub(super) fn fit(
    icons: Option<Res<Icons>>,
    mut slots: Query<(&super::ArtSlot, &mut Node), Added<super::ArtSlot>>,
) {
    let Some(icons) = icons else { return };
    for (slot, mut node) in &mut slots {
        let [width, height] = match slot.key.as_str() {
            "status-harmony" | "status-serene" => [13., 13.],
            "status-xp-boost" => [76., 14.],
            _ => continue,
        };
        if icons.get(&slot.key).is_some() {
            node.width = px(width);
            node.height = px(height);
        }
    }
}
