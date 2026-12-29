//! The HUD's icons from the player's own pictures, put into the sheets the HUD already draws.
//! Each control changes by itself; one whose picture is absent keeps its present icon.
use super::local_icons::{Icons, MapStrips};
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::prelude::*;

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
    ("widget-close", up_down!("skin/classic/exit-button-small")),
    ("widget-maximise", up_down!("skin/classic/max-button-small")),
    ("widget-minimise", up_down!("skin/classic/min-button-small")),
];
const PURSE: &[Pair] = &[("inventory-purse", up_down!("button-store-inbox"))];
const SIDEBAR: &[Pair] = &[
    ("sidebar-add", up_down!("button-sidebar-left-add")),
    ("sidebar-remove", up_down!("button-sidebar-left-remove")),
];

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
        "minimap-rose",
        Art::new("images/automap-rose-idle.png", 43, 43),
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
        "status-health",
        Art::new("images/hitpoints-symbol.png", 12, 11),
    ),
    ("status-mana", Art::new("images/mana-symbol.png", 12, 11)),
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
    ] {
        for (key, [up, down]) in pairs {
            let sheet = local.made(images, *key, |art| {
                art.sheet(
                    [2 * w, h],
                    &[part(*up, w, h, [0, 0]), part(*down, w, h, [w, 0])],
                )
            });
            if let Some(sheet) = sheet {
                icons.set(key, sheet, mode);
            }
        }
    }
    for (key, art) in WHOLE {
        if let Some(image) = local.get(images, *art) {
            icons.set(key, image, 0);
        }
    }
    for (key, size, parts) in SHEETS {
        if let Some(sheet) = local.made(images, *key, |art| art.sheet(*size, parts)) {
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

#[cfg(test)]
mod tests {
    use super::super::{ArtFallback, install, local_icons::clip, spawn};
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
        ] {
            for (_, files) in pairs {
                arts.extend(files.map(|file| Art::new(file, w, h)));
            }
        }
        for (.., parts) in SHEETS {
            arts.extend(parts.iter().map(|(art, ..)| *art));
        }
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
        for pairs in [BUTTONS, SMALL_BUTTONS, PURSE, SIDEBAR] {
            for (key, _) in pairs {
                let (handle, mode) = icons.get(key).ok_or(*key)?;
                let size = images.get(handle).ok_or(*key)?.size().as_vec2();
                // Both states together are the whole sheet.
                let both = [false, true].map(|down| clip(*mode, down));
                assert_eq!(both[0].map(|r| r.min), Some(Vec2::ZERO), "{key}");
                assert_eq!(both[1].map(|r| r.max), Some(size), "{key}");
            }
        }
        for (key, _) in WHOLE {
            assert!(icons.get(key).is_some(), "{key}");
        }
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
        app.world_mut().flush();
        app.update();
        let up = Rect::new(0., 0., 20., 20.);
        assert_eq!(shown(&app, skills), (Some(up), Some(Display::None)));
        assert_eq!(shown(&app, options), (None, Some(Display::Flex)));
        let cell = Rect::new(279., 0., 288., 9.);
        assert_eq!(shown(&app, state), (Some(cell), Some(Display::None)));
        app.world_mut().entity_mut(skills).insert(Pressed);
        app.update();
        let down = Rect::new(20., 0., 40., 20.);
        assert_eq!(shown(&app, skills).0, Some(down));
        Ok(())
    }
}
