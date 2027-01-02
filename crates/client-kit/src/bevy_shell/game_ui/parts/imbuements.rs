//! The pictures of imbuements in the player's own folder.
use super::LocalPicture;

pub const EMPTY: LocalPicture =
    LocalPicture::whole("images/imbuing/imbuing-slot-empty.png", 64, 64);

/// The place of an imbuement in the strip: `iconid` of the imported
/// `imports/canary/imbuements-xml/imbuements.xml`, with one cell for each tier.
pub fn imbuement(family: u8, tier: u8) -> Option<LocalPicture> {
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

/// The picture of an effect as the inspection writes it: "Basic Void (mana leech)".
pub fn effect(description: &str) -> Option<LocalPicture> {
    let (tier, rest) = description.split_once(' ')?;
    let tier = match tier {
        "Basic" => 1,
        "Intricate" => 2,
        "Powerful" => 3,
        _ => return None,
    };
    let name = rest.split_once(" (").map_or(rest, |(name, _)| name);
    let family = (1..=26).find(|family| oteryn_client_ui::imbue::family_name(*family) == name)?;
    imbuement(family, tier)
}
