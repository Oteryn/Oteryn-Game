//! Small values and wordings that several windows share.
use super::parts::{LocalPicture, Picture};
use crate::scene::Scene;
use bevy::prelude::*;
use oteryn_session::ItemEntry;
/// Thousands separators, as the Tibia client shows experience.
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Whether a stored answer says only that the server has not answered yet. It keeps the
/// language it was stored in. A window with content leaves it out, so that it stays as tall.
pub fn says_waiting(text: &str) -> bool {
    use oteryn_client_ui::localization::{Language, translate};
    Language::ALL.into_iter().any(|language| {
        ["Waiting for the server", "Waiting for the server…"]
            .into_iter()
            .any(|source| text == translate(language, source))
    })
}

/// Each word starts with a capital letter, as `(%l)(%w*)` replaces it.
pub fn title(name: &str) -> String {
    let mut inside = false;
    name.chars()
        .map(|letter| {
            let first = !inside;
            inside = letter.is_alphanumeric();
            if first {
                letter.to_ascii_uppercase()
            } else {
                letter
            }
        })
        .collect()
}

/// A name of more than `max` letters keeps the first `max - 3` and gets three dots.
pub fn shorten(name: &str, max: usize) -> String {
    if name.chars().count() <= max {
        return name.into();
    }
    let kept: String = name.chars().take(max.saturating_sub(3)).collect();
    format!("{kept}...")
}

/// `comma_value`.
pub fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub const MINIMAP_SIZE: UVec2 = {
    use oteryn_client_ui::minimap::{COLUMNS, ROWS, TILE_PX};
    UVec2::new(COLUMNS * TILE_PX, ROWS * TILE_PX)
};

pub const MINIMAP_TARGET_SIZE: UVec2 = UVec2::new(
    MINIMAP_SIZE.x,
    Scene::MINIMAP_CAPTION_TOP + Scene::MINIMAP_CAPTION_MAX_HEIGHT,
);

// The sidebar atlas uses the builtin six-level RGB palette (r * 36 + g * 6 + b).
pub fn palette_color(index: u8) -> Color {
    Color::srgb_u8(
        (index / 36 % 6) * 51,
        (index / 6 % 6) * 51,
        (index % 6) * 51,
    )
}

/// The picture of a service; without the file the unknown one stays.
pub fn store_product(offer: &str) -> Picture {
    let file = match offer {
        "store:character-name-change" => "store/Product_CharacterNameChange.png",
        "store:main-character-change" => "store/Product_MainCharacterChange.png",
        "store:temple-teleport" => "store/Product_Transportation_TempleTeleport.png",
        "store:permanent-prey-slot" => "store/Product_UsefulThings_PermanentPreySlot.png",
        "store:blessings:all-regular-1" | "store:blessings:all-regular-5" => {
            "store/Product_Blessing_AllPvE.png"
        }
        "store:blessings:twist-of-fate-5" => "store/Product_Blessing_Fate.png",
        _ => match offer.strip_prefix("store:blessing:") {
            Some("twist_of_fate") => "store/Product_Blessing_Fate.png",
            Some("the_wisdom_of_solitude") => "store/Product_Blessing_Solitude.png",
            Some("the_spark_of_the_phoenix") => "store/Product_Blessing_Phoenix.png",
            Some("the_fire_of_the_suns") => "store/Product_Blessing_Suns.png",
            Some("the_spiritual_shielding") => "store/Product_Blessing_Shielding.png",
            Some("the_embrace_of_tibia") => "store/Product_Blessing_Tibia.png",
            Some("heart_of_the_mountain") => "store/Product_Blessing_HeartOfTheMountain.png",
            Some("blood_of_the_mountain") => "store/Product_Blessing_BloodOfTheMountain.png",
            _ => return Picture::Unknown,
        },
    };
    Picture::Local(
        LocalPicture::whole(file, 64, 64),
        Box::new(Picture::Unknown),
    )
}

/// Every item this session carries: the backpack, its entries, equipment and open containers.
pub fn carried_items(link: &crate::play::PlayLink) -> Vec<ItemEntry> {
    let inventory = link.inventory_panel();
    let containers = link.container_panel();
    inventory
        .inventory
        .iter()
        .flat_map(|inventory| {
            inventory
                .main_backpack
                .iter()
                .chain(&inventory.entries)
                .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
        })
        .chain(
            containers
                .views
                .iter()
                .flat_map(|views| &views.views)
                .flat_map(|view| &view.entries),
        )
        .copied()
        .collect()
}

pub const ROW_SLOTS: usize = 50;

pub fn chord(held: &ButtonInput<KeyCode>) -> Option<String> {
    use KeyCode::*;
    let modifiers = [
        (ControlLeft, ControlRight, "CTRL+"),
        (ShiftLeft, ShiftRight, "SHIFT+"),
        (AltLeft, AltRight, "ALT+"),
        (SuperLeft, SuperRight, "SUPER+"),
    ];
    let mut keys = held
        .get_just_pressed()
        .filter(|key| !modifiers.iter().any(|(l, r, _)| *key == l || *key == r));
    let key = keys.next()?;
    // Never pick a random member of an unordered set of simultaneous presses.
    if keys.next().is_some() {
        return None;
    }
    let mut out = String::new();
    for (left, right, name) in modifiers {
        if held.pressed(left) || held.pressed(right) {
            out.push_str(name);
        }
    }
    let raw = crate::bevy_shell::input::side_buttons::key_name(*key);
    out.push_str(
        raw.strip_prefix("KEY")
            .or_else(|| raw.strip_prefix("DIGIT"))
            .unwrap_or(&raw),
    );
    Some(out)
}

/// The inventory widget state: minimised to the Soul and Cap boxes, and the blessings panel
/// opened from its Blessings button (closed by default).
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct EquipmentWidget {
    pub minimised: bool,
    pub blessings: bool,
}

#[derive(Resource, Default)]
pub struct PreyTracker {
    pub visible: Option<u64>,
}

impl PreyTracker {
    pub fn toggle(&mut self, generation: u64) {
        self.visible = (self.visible != Some(generation)).then_some(generation);
    }
}

#[cfg(test)]
#[test]
fn only_the_waiting_text_says_waiting_in_every_language() {
    use oteryn_client_ui::localization::{Language, translate};
    for language in Language::ALL {
        assert!(says_waiting(translate(language, "Waiting for the server")));
        assert!(says_waiting(translate(language, "Waiting for the server…")));
        assert!(!says_waiting(translate(
            language,
            "The server refused the action"
        )));
    }
    assert!(!says_waiting(""));
}
