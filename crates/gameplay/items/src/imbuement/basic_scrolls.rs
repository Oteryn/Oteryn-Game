use super::{ImbuementScroll, ImbuementTier};

/// Crystal 201189f8, data/XML/imbuements.xml. Families use the Oteryn recipe catalogue.
pub(super) fn lookup(item_id: u32) -> Option<ImbuementScroll> {
    let family = match item_id {
        53_751 => 15, // Bash
        53_752 => 19, // Blockade
        53_753 => 14, // Chop
        53_754 => 5,  // Cloud Fabric
        53_755 => 7,  // Demon Presence
        53_756 => 6,  // Dragon Hide
        53_757 => 24, // Electrify
        53_758 => 18, // Epiphany
        53_759 => 9,  // Featherweight
        53_760 => 23, // Frost
        53_761 => 3,  // Lich Shroud
        53_762 => 16, // Precision
        53_763 => 17, // Punch
        53_764 => 8,  // Quara Scale
        53_765 => 25, // Reap
        53_766 => 21, // Scorch
        53_767 => 20, // Slash
        53_768 => 4,  // Snake Skin
        53_769 => 1,  // Strike
        53_770 => 10, // Swiftness
        53_771 => 11, // Vampirism
        53_772 => 22, // Venom
        53_773 => 26, // Vibrancy
        53_774 => 12, // Void
        _ => return None,
    };
    Some(ImbuementScroll {
        item_id,
        family,
        tier: ImbuementTier::Basic as u8,
    })
}
