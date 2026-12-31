//! The HUD's icons from the player's own pictures, put into the sheets the HUD already draws.
//! Each control changes by itself; one whose picture is absent keeps its present icon.
use super::local_icons::{Icons, MapStrips};
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::prelude::*;

#[path = "own_symbols.rs"]
mod own_symbols;
use own_symbols::{SYMBOLS, symbol};

/// The key under which the strip of character states is kept.
pub(super) const STATES: &str = "player-state-flags";

macro_rules! up_down {
    ($file:literal) => {
        [
            concat!("images/", $file, "-up.png"),
            concat!("images/", $file, "-down.png"),
        ]
    };
}

/// Slot key and the released and the pressed picture.
type Pair = (&'static str, [&'static str; 2]);
const BUTTONS: &[Pair] = &[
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
    ("control-compendium", up_down!("button-news")),
    ("control-spells", up_down!("button-spelllistwidget")),
    ("control-spell-list", up_down!("button-spelllistwidget")),
    (
        "control-analytics-selector",
        up_down!("button-analyticsselector"),
    ),
    ("control-zoom-in", up_down!("automap-button-zoomin")),
    ("control-zoom-out", up_down!("automap-button-zoomout")),
    (
        "control-party",
        ["images/button-battlelist-party-up.png"; 2],
    ),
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
const SMALL_BUTTONS: &[Pair] = &[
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
    (
        "battle-sort",
        [
            "images/skin/classic/button-contextmenu-12x12-idle.png",
            "images/skin/classic/button-contextmenu-12x12-pressed.png",
        ],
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
/// Pictures smaller than their place, in the middle of a clear cell of this size.
const CENTRED: &[(&str, [u32; 2], Art)] = &[
    (
        "battle-fold",
        [12, 12],
        Art::new("images/icon-downarrow.png", 9, 6),
    ),
    ("chat-float", [14, 14], ADDITIONAL),
    ("minimap-float", [20, 20], ADDITIONAL),
    (
        "widget-container",
        [12, 12],
        Art::new("images/icon-loot-container.png", 7, 9),
    ),
    ("widget-float", [12, 12], ADDITIONAL),
    (
        "widget-lock",
        [12, 12],
        Art::new("images/icon-locked.png", 8, 12),
    ),
];
const ADDITIONAL: Art = Art::new("images/skin/classic/icon-additionalwidget.png", 8, 8);
/// The skills by their cell in the strip.
const SKILLS: &[(&str, u32)] = &[
    ("Axe", 6),
    ("Club", 5),
    ("Distance", 2),
    ("Fishing", 8),
    ("Fist", 0),
    ("Magic", 3),
    ("Shielding", 7),
    ("Sword", 4),
];
const SKILL_STRIP: Art = Art::new("images/icons-skills.png", 81, 9);
/// The spell groups by their cell in the strip; it has none for stances.
const GROUPS: &[(&str, u32)] = &[
    ("spell-group-Attack", 0),
    ("spell-group-Bursts of Nature", 9),
    ("spell-group-Crippling", 5),
    ("spell-group-Focus", 6),
    ("spell-group-Great Beams", 8),
    ("spell-group-Healing", 1),
    ("spell-group-Special", 3),
    ("spell-group-Support", 2),
    ("spell-group-Ultimate Strikes", 7),
    ("spell-group-Virtue", 10),
];
const GROUP_STRIP: Art = Art::new("images/spells/spellgroup-icons-20x20.png", 220, 20);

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
const SKULL_STRIP: Art = Art::new("images/creatures/hud/flags/playerkiller.png", 66, 11);
const SHIELD_STRIP: Art = Art::new("images/creatures/hud/flags/party.png", 121, 11);
fn marks(shield: bool) -> &'static [&'static str] {
    if shield { &SHIELDS } else { &SKULLS }
}
/// The player's own picture of a skull or of a party shield.
pub(in crate::bevy_shell::game_ui) fn mark(
    icons: Option<&Icons>,
    shield: bool,
    value: u8,
) -> Option<Handle<Image>> {
    let key = marks(shield).get(usize::from(value).checked_sub(1)?)?;
    icons?.get(key).map(|(image, _)| image.clone())
}
const PURSE: &[Pair] = &[("inventory-purse", up_down!("button-store-inbox"))];
const SIDEBAR: &[Pair] = &[
    ("sidebar-add", up_down!("button-sidebar-left-add")),
    ("sidebar-remove", up_down!("button-sidebar-left-remove")),
];

const BOOST: &[Pair] = &[(
    "status-xp-boost",
    [
        "images/button-storexp-noborder-idle.png",
        "images/button-storexp-noborder-pressed.png",
    ],
)];

/// Pictures without a pressed state.
const WHOLE: &[(&str, Art)] = &[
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
        "combat-secure",
        Art::new("images/icon-secure-mode.png", 14, 14),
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
        "store-coins",
        Art::new("images/icon-tibiastore.png", 19, 16),
    ),
    ("toolbar-menu", Art::new("images/icon-menu.png", 31, 13)),
    (
        "widget-battle",
        Art::new("images/skin/classic/icon-battlelist.png", 12, 12),
    ),
    (
        "widget-skills",
        Art::new("images/skin/classic/icon-skills-widget.png", 12, 12),
    ),
];
const fn slot(file: &'static str) -> Art {
    Art::new(file, 32, 32)
}

type Part = (Art, [u32; 4], [u32; 2]);
const fn part(file: &'static str, width: u32, height: u32, to: [u32; 2]) -> Part {
    (Art::new(file, width, height), [0, 0, width, height], to)
}
/// The sheets of the chat window: the released picture at the left, the pressed one after it.
const SHEETS: &[(&str, [u32; 2], &[Part])] = &[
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
const TIME: Art = Art::new("images/timedisplay-scroll.png", 124, 31);
const FLOORS: Art = Art::new("images/automap-indicator-maplayers.png", 224, 67);

pub(super) fn fill(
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
    for (key, [w, h], art) in CENTRED {
        let to = [(w - art.width) / 2, (h - art.height) / 2];
        let part = (*art, [0, 0, art.width, art.height], to);
        if let Some(cell) = local.made(images, key, |local| local.sheet([*w, *h], &[part])) {
            icons.set(key, cell, 0);
        }
    }
    for (cells, strip, side, room) in [(SKILLS, SKILL_STRIP, 9, 12), (GROUPS, GROUP_STRIP, 20, 20)]
    {
        for (key, cell) in cells {
            let to = [(room - side) / 2; 2];
            let part = (strip, [cell * side, 0, side, side], to);
            if let Some(cell) = local.made(images, key, |local| local.sheet([room; 2], &[part])) {
                icons.set(key, cell, 0);
            }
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

#[cfg(test)]
mod tests {
    use super::super::{ArtFallback, install, local_icons::clip, spawn};
    use super::own_symbols::GREY;
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, write};
    use bevy::ui::Pressed;

    fn arts() -> Vec<Art> {
        let mut arts: Vec<Art> = WHOLE.iter().map(|(_, art)| *art).collect();
        for (pairs, w, h) in [
            (BUTTONS, 20, 20),
            (SMALL_BUTTONS, 12, 12),
            (PURSE, 34, 12),
            (SIDEBAR, 9, 27),
            (BOOST, 76, 14),
        ] {
            for (_, files) in pairs {
                arts.extend(files.map(|file| Art::new(file, w, h)));
            }
        }
        for (.., parts) in SHEETS {
            arts.extend(parts.iter().map(|(art, ..)| *art));
        }
        arts.extend(SYMBOLS.iter().map(|(_, art)| *art));
        arts.extend(CENTRED.iter().map(|(.., art)| *art));
        arts.extend([GREY[0], GREY[1], SKULL_STRIP, SHIELD_STRIP]);
        arts.extend([SKILL_STRIP, GROUP_STRIP]);
        arts.extend([TIME, FLOORS]);
        arts
    }

    #[test]
    fn a_full_folder_fills_every_icon_and_strip() -> TestResult {
        let folder = tempfile::tempdir()?;
        for art in arts() {
            write(folder.path(), art)?;
        }
        let mut images = Assets::<Image>::default();
        let (mut icons, mut strips) = (Icons::default(), MapStrips::default());
        fill(
            &mut LocalArt::at(folder.path()),
            &mut images,
            &mut icons,
            &mut strips,
        );
        for pairs in [BUTTONS, SMALL_BUTTONS, PURSE, SIDEBAR, BOOST] {
            for (key, _) in pairs {
                let (handle, mode) = icons.get(key).ok_or(*key)?;
                let size = images.get(handle).ok_or(*key)?.size().as_vec2();
                // Both states together are the whole sheet.
                let both = [false, true].map(|down| clip(*mode, down));
                assert_eq!(both[0].map(|r| r.min), Some(Vec2::ZERO), "{key}");
                assert_eq!(both[1].map(|r| r.max), Some(size), "{key}");
            }
        }
        for (key, _) in WHOLE.iter().chain(SYMBOLS) {
            assert!(icons.get(key).is_some(), "{key}");
        }
        for (key, _) in SKILLS.iter().chain(GROUPS) {
            assert!(icons.get(key).is_some(), "{key}");
        }
        for skill in oteryn_client_ui::skill_progress::SKILL_LABELS {
            assert!(SKILLS.iter().any(|(key, _)| *key == skill), "{skill}");
        }
        // No drawing of our own is left on the toolbar or among the fixed slots.
        use crate::bevy_shell::ui::toolbar::grid;
        for (label, ..) in grid::entries() {
            let key = grid::key(label);
            assert!(icons.get(&key).is_some(), "{key}");
        }
        for (key, _) in super::super::SLOTS {
            // The centre button gives way to the floor picture of the same folder.
            assert!(
                *key == "minimap-centre" || icons.get(key).is_some(),
                "{key}"
            );
        }
        for (shield, count) in [(false, 6), (true, 11)] {
            assert!(mark(Some(&icons), shield, 0).is_none());
            assert!(mark(Some(&icons), shield, count).is_some());
            assert!(mark(Some(&icons), shield, count + 1).is_none());
        }
        // The third skull is the third cell; red is the picture's own x.
        let red = |shield, value| {
            let image = images.get(&mark(Some(&icons), shield, value)?)?;
            image.data.as_ref()?.first().copied()
        };
        assert_eq!(red(false, 3), Some(22));
        assert_eq!(red(true, 11), Some(110));
        for (key, size, _) in SHEETS {
            let (handle, _) = icons.get(key).ok_or(*key)?;
            assert_eq!(
                images.get(handle).map(Image::size),
                Some(UVec2::from(*size)),
                "{key}"
            );
        }
        assert!(strips.time.is_some() && strips.floors.is_some());
        Ok(())
    }

    /// The picture's cell and the caption's display of a slot.
    fn shown(app: &App, slot: Entity) -> (Option<Rect>, Option<Display>) {
        let world = app.world();
        let caption = world.get::<Children>(slot).and_then(|children| {
            children
                .iter()
                .find(|child| world.get::<ArtFallback>(*child).is_some())
        });
        (
            world.get::<ImageNode>(slot).and_then(|image| image.rect),
            caption
                .and_then(|caption| world.get::<Node>(caption))
                .map(|node| node.display),
        )
    }

    #[test]
    fn slots_show_present_pictures_with_their_state_and_else_their_text() -> TestResult {
        let folder = tempfile::tempdir()?;
        let title = Art::new("images/skin/classic/icon-vip-widget.png", 12, 12);
        write(folder.path(), title)?;
        for file in up_down!("button-skills") {
            write(folder.path(), Art::new(file, 20, 20))?;
        }
        // One state alone is no button.
        write(
            folder.path(),
            Art::new("images/button-options-up.png", 20, 20),
        )?;
        for (key, _, parts) in SHEETS {
            if *key == STATES {
                for (art, ..) in *parts {
                    write(folder.path(), *art)?;
                }
            }
        }
        let mut app = App::new();
        app.insert_resource(Assets::<Image>::default())
            .insert_resource(LocalArt::at(folder.path()));
        install(&mut app);
        let mut commands = app.world_mut().commands();
        let mut slot = |key: &str| spawn(&mut commands, &default(), key, "T", Vec2::splat(20.));
        let skills = slot("control-skills");
        let options = slot("control-options");
        let state = slot("player-state-flags-31");
        let vip = slot("control-vip");
        let badge = spawn(
            &mut commands,
            &default(),
            "control-vip",
            "T",
            Vec2::splat(12.),
        );
        app.world_mut().flush();
        app.update();
        let up = Rect::new(0., 0., 20., 20.);
        assert_eq!(shown(&app, skills), (Some(up), Some(Display::None)));
        assert_eq!(shown(&app, options), (None, Some(Display::Flex)));
        // The title of a widget has a symbol of its own; its button keeps the present look.
        let picture = app.world().get::<ImageNode>(badge).map(|n| n.image.clone());
        assert_eq!(
            picture.as_ref(),
            app.world().resource::<LocalArt>().known(title)
        );
        assert_eq!(shown(&app, vip), (None, Some(Display::Flex)));
        let cell = Rect::new(279., 0., 288., 9.);
        assert_eq!(shown(&app, state), (Some(cell), Some(Display::None)));
        app.world_mut().entity_mut(skills).insert(Pressed);
        app.update();
        let down = Rect::new(20., 0., 40., 20.);
        assert_eq!(shown(&app, skills).0, Some(down));
        Ok(())
    }

    #[test]
    fn the_boost_button_takes_the_size_of_its_picture_only_when_present() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                for (_, files) in BOOST {
                    for file in *files {
                        write(folder.path(), Art::new(file, 76, 14))?;
                    }
                }
            }
            let mut app = App::new();
            app.insert_resource(Assets::<Image>::default())
                .insert_resource(LocalArt::at(folder.path()));
            install(&mut app);
            let size = Vec2::new(50., 13.);
            let mut commands = app.world_mut().commands();
            let boost = spawn(
                &mut commands,
                &default(),
                "status-xp-boost",
                "XP Boost",
                size,
            );
            app.world_mut().flush();
            app.world_mut().entity_mut(boost).insert(Pressed);
            app.update();
            let node = app.world().get::<Node>(boost).ok_or("no button")?;
            let (picture, caption, [width, height]) = if present {
                let down = Rect::new(76., 0., 152., 14.);
                (Some(down), Display::None, [76., 14.])
            } else {
                (None, Display::Flex, size.to_array())
            };
            assert_eq!([node.width, node.height], [px(width), px(height)]);
            assert_eq!(shown(&app, boost), (picture, Some(caption)));
        }
        Ok(())
    }
}
