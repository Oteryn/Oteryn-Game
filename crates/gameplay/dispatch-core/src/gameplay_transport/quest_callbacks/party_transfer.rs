//! Core part of `gameplay_transport::quest_callbacks::party_transfer`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::spell_data::Vocation;

pub fn base_vocation(vocation: Vocation) -> Option<&'static str> {
    Some(match vocation {
        Vocation::Druid | Vocation::ElderDruid => "druid",
        Vocation::Sorcerer | Vocation::MasterSorcerer => "sorcerer",
        Vocation::Paladin | Vocation::RoyalPaladin => "paladin",
        Vocation::Knight | Vocation::EliteKnight => "knight",
        Vocation::Monk | Vocation::ExaltedMonk => "monk",
        Vocation::None => return None,
    })
}
