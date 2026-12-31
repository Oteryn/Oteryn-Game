//! Core part of `gameplay_transport::newhaven_travel::paid`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

pub mod quest_confirmation;

use super::*;
use crate::content::npc_catalogue::travel::TravelRoute;

#[derive(Clone)]
pub struct Prompt {
    pub npc: EntityRef,
    pub context: (u64, u64, String),
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub opened: u64,
    pub route: TravelRoute,
    pub fare: u64,
    pub cash_alternative: Option<u64>,
    pub ghostship_warning_acknowledged: bool,
    pub introduce_passage: bool,
    pub storm_roll: Option<bool>,
    pub departure_confirmed: bool,
}

pub fn contains_whole_keyword(text: &str, keyword: &str) -> bool {
    text.match_indices(keyword).any(|(start, matched)| {
        !text[..start].ends_with(char::is_alphanumeric)
            && !text[start + matched.len()..].starts_with(char::is_alphanumeric)
    })
}
