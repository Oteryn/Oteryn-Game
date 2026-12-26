//! Visible-player filter facts; no Account IDs, other Guild IDs, ranks or private roster data.

use crate::spell::Vocation;

pub fn vocation_family(vocation: Vocation) -> u8 {
    match vocation {
        Vocation::None => 0,
        Vocation::Sorcerer | Vocation::MasterSorcerer => 1,
        Vocation::Druid | Vocation::ElderDruid => 2,
        Vocation::Paladin | Vocation::RoyalPaladin => 3,
        Vocation::Knight | Vocation::EliteKnight => 4,
        Vocation::Monk | Vocation::ExaltedMonk => 5,
    }
}
