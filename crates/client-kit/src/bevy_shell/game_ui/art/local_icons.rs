//! Local, opt-in skin source. Files stay in the user's installation.
use crate::bevy_shell::local_art::LocalArt;
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType},
    prelude::*,
};
use std::{collections::HashMap, path::Path};

#[derive(Resource, Default, Clone)]
pub struct Icons(pub HashMap<String, (Handle<Image>, u8)>);
impl Icons {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(keys: &[&str]) -> Self {
        Self(
            keys.iter()
                .map(|k| (k.to_string(), (Handle::default(), 0)))
                .collect(),
        )
    }
    pub fn get(&self, key: &str) -> Option<&(Handle<Image>, u8)> {
        self.0.get(key)
    }
    pub(super) fn set(&mut self, key: &str, image: Handle<Image>, mode: u8) {
        self.0.insert(key.to_owned(), (image, mode));
    }
}
const ARROWS: &[(&str, &str)] = &[
    ("arrow-left", "arrow-left"),
    ("arrow-right", "arrow-right"),
    ("arrow-up", "arrow-up"),
    ("arrow-down", "arrow-down"),
    ("double-arrow-left", "double-arrow-left"),
    ("double-arrow-right", "double-arrow-right"),
    ("double-arrow-up", "double-arrow-up"),
    ("double-arrow-down", "double-arrow-down"),
];
const LOCKS: &[(&str, &str)] = &[("locked", "locked"), ("unlocked", "unlocked")];
const SKILLS: &[(&str, &str)] = &[
    ("Magic", "magic"),
    ("Fist", "fist"),
    ("Club", "club"),
    ("Sword", "sword"),
    ("Axe", "axe"),
    ("Distance", "distance"),
    ("Shielding", "shielding"),
    ("Fishing", "fishing"),
];
const BUTTONS: &[(&str, &str)] = &[
    ("skills", "button_skills"),
    ("battle", "button_battlelist"),
    ("spellbook", "button_spells"),
    ("vip", "button_vip"),
    ("quest-log", "button_questlog"),
    ("quest-tracker", "button_questlog_tracker"),
    ("prey", "button_preydialog"),
    ("prey-widget", "button_prey"),
    ("analysers", "analyzers"),
    ("imbuement-tracker", "button_imbuementtracker"),
    ("unjustified-points", "button_frags"),
    ("boss-slots", "ButtonBossSlot"),
    ("bosstiary", "ButtonBosstiary"),
    ("bosstiary-tracker", "bosstiaryTracker"),
    ("bestiary-tracker", "bestiaryTracker"),
    ("forge", "button-exaltation-forge"),
    ("daily-rewards", "button_reward_wall"),
    ("highscores", "highscores"),
    ("task-board", "button_taskboard"),
    ("weapon-proficiency", "button_proficiency"),
    ("manage-shortcuts", "hotkeys"),
    ("wheel", "button_skillwheeldialog"),
    ("options", "button_options"),
    ("logout", "button_logout"),
];
const FILTERS: &[(&str, &str)] = &[
    ("players", "players"),
    ("knight", "knight"),
    ("paladin", "paladin"),
    ("druid", "druid"),
    ("sorcerer", "sorcerer"),
    ("monk", "monk"),
    ("summons", "summon"),
    ("npcs", "npc"),
    ("monsters", "monster"),
    ("non-skull", "skull"),
    ("party", "party"),
    ("guild", "own-guild"),
];
const COMBAT: &[(&str, &str)] = &[
    ("balanced", "fightbalanced"),
    ("defensive", "fightdefensive"),
    ("offensive", "fightoffensive"),
    ("chase", "chasemode"),
    ("secure", "safefight"),
    ("pvp-dove", "whitedovemode"),
    ("pvp-redfist", "redfistmode"),
    ("pvp-whitehand", "whitehandmode"),
    ("pvp-yellowhand", "yellowhandmode"),
];
const EQUIPMENT: &[(&str, &str)] = &[
    ("head", "head"),
    ("armor", "torso"),
    ("backpack", "back"),
    ("legs", "legs"),
    ("feet", "feet"),
    ("ring", "finger"),
    ("necklace", "neck"),
    ("ammo", "hip"),
    ("left-hand", "left_hand"),
    ("right-hand", "right_hand"),
];
const RESOURCES: &[(&str, &str)] = &[("health", "hitpoints_symbol"), ("mana", "mana_symbol")];
const ZOOM: &[(&str, &str)] = &[("zoom-in", "zoom_in"), ("zoom-out", "zoom_out")];
const EQUIPMENT_BUTTONS: &[(&str, &str)] = &[
    ("maximise", "max_button_small"),
    ("minimise", "min_button_small"),
    ("blessings", "button_blessings_grey"),
];

#[derive(Resource, Default, Clone)]
pub struct MapStrips {
    pub time: Option<Handle<Image>>,
    pub floors: Option<Handle<Image>>,
}
fn read(root: &Path, path: &str) -> Option<Image> {
    read_bounded(root, path, 128)
}
fn read_bounded(root: &Path, path: &str, limit: u32) -> Option<Image> {
    let file = root.join(path).canonicalize().ok()?;
    if !file.starts_with(root) || file.metadata().ok()?.len() > 131072 {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    if bytes.len() < 24
        || bytes[16..24]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| u32::from_be_bytes(*p) > limit)
    {
        return None;
    }
    Image::from_buffer(
        &bytes,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::nearest(),
        RenderAssetUsages::default(),
    )
    .ok()
}
// Transparent 12-pixel relief icons use the same palette as the report badges.
const TRAINING: &[(&str, [u16; 12])] = &[
    (
        "Magic",
        [
            0x020, 0x020, 0x0a8, 0x070, 0x3fe, 0x070, 0x0a8, 0x120, 0x220, 0x400, 0x800, 0,
        ],
    ),
    (
        "Fist",
        [
            0x060, 0x3fc, 0x7fe, 0x6da, 0x6da, 0x7fe, 0x60e, 0x71e, 0x3fc, 0x1f8, 0x1f8, 0,
        ],
    ),
    (
        "Club",
        [
            0x01c, 0x03e, 0x07e, 0x07e, 0x0fc, 0x0f8, 0x1c0, 0x380, 0x700, 0x600, 0, 0,
        ],
    ),
    (
        "Sword",
        [
            0x003, 0x007, 0x00e, 0x01c, 0x038, 0x470, 0x2e0, 0x1c0, 0x2a0, 0x410, 0x800, 0,
        ],
    ),
    (
        "Axe",
        [
            0x008, 0x04c, 0x07e, 0x03f, 0x071, 0x0f8, 0x1f0, 0x388, 0x700, 0x600, 0, 0,
        ],
    ),
    (
        "Distance",
        [
            0x100, 0x180, 0x140, 0x128, 0x114, 0xffe, 0x114, 0x128, 0x140, 0x180, 0x100, 0,
        ],
    ),
    (
        "Shielding",
        [
            0x060, 0x1f8, 0x7fe, 0x666, 0x666, 0x666, 0x264, 0x264, 0x168, 0x0f0, 0x060, 0,
        ],
    ),
    (
        "Fishing",
        [
            0x1f8, 0x30c, 0x606, 0x404, 0x404, 0x404, 0x404, 0x424, 0x424, 0x418, 0x400, 0,
        ],
    ),
];

fn fill_skills(map: &mut Icons, images: &mut Assets<Image>) {
    for &(key, mask) in TRAINING {
        map.0.entry(key.to_owned()).or_insert_with(|| {
            (
                images.add(super::sidebar_glyphs::draw("report-skill", mask)),
                0,
            )
        });
    }
}
#[test]
fn portable_skills_cover_the_live_families() {
    for family in oteryn_client_ui::skill_progress::SKILL_LABELS {
        assert!(TRAINING.iter().any(|(key, _)| *key == family));
    }
}

/// The icons and strips without the player's own pictures.
#[derive(Resource, Default)]
pub(super) struct Base {
    icons: Icons,
    strips: MapStrips,
}
impl Base {
    /// The player's own pictures come before those of the icon root, and the ones that the icon
    /// map names for a slot come first.
    pub(super) fn with_own(
        &self,
        local: &mut LocalArt,
        images: &mut Assets<Image>,
    ) -> (Icons, MapStrips) {
        let (mut icons, mut strips) = (self.icons.clone(), self.strips.clone());
        super::own_icons::fill(local, images, &mut icons, &mut strips);
        for (key, picture) in local.slots(images) {
            icons.set(&key, picture, 0);
        }
        (icons, strips)
    }
}

pub(super) fn setup(
    mut commands: Commands,
    mut images: Option<ResMut<Assets<Image>>>,
    local: Option<ResMut<LocalArt>>,
) {
    let Some(images) = images.as_deref_mut() else {
        return;
    };
    let (icons, strips) = std::env::var_os("OTERYN_UI_ICON_ROOT")
        .and_then(|v| Path::new(&v).canonicalize().ok())
        .map(|root| installed(&root, images))
        .unwrap_or_default();
    let mut base = Base { icons, strips };
    fill_skills(&mut base.icons, images);
    let (icons, strips) = match local {
        Some(mut local) => base.with_own(&mut local, images),
        None => (base.icons.clone(), base.strips.clone()),
    };
    #[cfg(feature = "live-ui")]
    commands.insert_resource(base);
    if !icons.0.is_empty() {
        info!("Local HUD icons: {}", icons.0.len());
        commands.insert_resource(icons);
    }
    if strips.time.is_some() || strips.floors.is_some() {
        commands.insert_resource(strips);
    }
}
fn installed(root: &Path, images: &mut Assets<Image>) -> (Icons, MapStrips) {
    let mut map = Icons::default();
    for (keys, prefix, path, mode) in [
        (ARROWS, "bar-", "game/actionbar/", 7),
        (LOCKS, "bar-", "game/actionbar/", 8),
        (SKILLS, "", "icons/icon_", 0),
        (BUTTONS, "control-", "options/", 1),
        (FILTERS, "battle-filter-", "game/battle/icon-battlelist-", 0),
        (COMBAT, "combat-", "game/combatmodes/", 2),
        (EQUIPMENT, "slot-", "inventory/inventory_", 3),
        (RESOURCES, "status-", "healthmana/", 4),
        (ZOOM, "minimap-", "game/minimap/", 5),
        (EQUIPMENT_BUTTONS, "inventory-", "inventory/", 6),
    ] {
        let group: Option<Vec<_>> = keys
            .iter()
            .map(|(key, name)| {
                let image = read(root, &format!("{path}{name}.png"))?;
                let dim = image.size();
                if !match mode {
                    1 => dim == UVec2::new(40, 20),
                    2 => dim == UVec2::new(20, 40),
                    3 => dim == UVec2::splat(32),
                    4 => dim == UVec2::new(12, 11),
                    5 => dim == UVec2::splat(16),
                    6 => dim == UVec2::new(24, 12),
                    7 => dim == UVec2::new(17, 51),
                    8 => dim == UVec2::new(8, 12),
                    _ => dim.max_element() <= 20,
                } {
                    return None;
                }
                Some((format!("{prefix}{key}"), image))
            })
            .collect();
        if let Some(group) = group {
            for (key, image) in group {
                map.0.insert(key, (images.add(image), mode));
            }
        } else {
            warn!("Incomplete local icon group {prefix}, keeping built-in icons");
        }
    }
    let mut strip = |path: &str, size| {
        let image = read_bounded(root, path, 224)?;
        (image.size() == size).then(|| images.add(image))
    };
    let strips = MapStrips {
        time: strip("automap/timedisplay_scroll.png", UVec2::new(124, 31)),
        floors: strip(
            "automap/automap_indicator_maplayers.png",
            UVec2::new(224, 67),
        ),
    };
    for (key, w, h) in [
        ("console_buttons", 48, 111),
        ("console_flash_left", 54, 18),
        ("console_flash_right", 54, 18),
        ("console_say", 36, 18),
        ("console_yell", 36, 18),
        ("console_whisper", 36, 18),
    ] {
        if let Some(handle) = strip(&format!("ui/{key}.png"), UVec2::new(w, h)) {
            map.0.insert(key.to_owned(), (handle, 0));
        }
    }
    (map, strips)
}
pub fn clip(mode: u8, down: bool) -> Option<Rect> {
    let offset = if down { 20. } else { 0. };
    match mode {
        1 => Some(Rect::new(offset, 0., offset + 20., 20.)),
        2 => Some(Rect::new(0., offset, 20., offset + 20.)),
        6 => {
            let x = if down { 12. } else { 0. };
            Some(Rect::new(x, 0., x + 12., 12.))
        }
        9 => {
            let x = if down { 34. } else { 0. };
            Some(Rect::new(x, 0., x + 34., 12.))
        }
        10 => {
            let x = if down { 9. } else { 0. };
            Some(Rect::new(x, 0., x + 9., 27.))
        }
        11 => {
            let x = if down { 76. } else { 0. };
            Some(Rect::new(x, 0., x + 76., 14.))
        }
        _ => None,
    }
}
#[test]
fn local_icon_states_are_inside_the_source() {
    assert_eq!(clip(1, true), Some(Rect::new(20., 0., 40., 20.)));
    assert_eq!(clip(2, true), Some(Rect::new(0., 20., 20., 40.)));
    assert_eq!(clip(0, true), None);
    assert_eq!(FILTERS.len(), 12);
    assert_eq!(clip(6, true), Some(Rect::new(12., 0., 24., 12.)));
    for mode in 3..=5 {
        assert_eq!(clip(mode, true), None);
    }
    assert_eq!(EQUIPMENT.len(), 10);
}
