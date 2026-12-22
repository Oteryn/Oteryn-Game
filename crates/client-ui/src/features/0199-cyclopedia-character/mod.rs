//! Native cyclopedia character panel and admitted command mapping.
pub use crate::cyclopedia_character_vocation::vocation_title;
#[path = "../0738-cyclopedia-character-achievement-filter/protocol.rs"]
mod achievement_filter;
#[path = "protocol/achievements.rs"]
mod achievements;
#[path = "state/gallery.rs"]
mod gallery;
pub use gallery::Gallery;
#[path = "state/items.rs"]
mod items;
pub use items::ItemSummary;
#[path = "state/protection.rs"]
mod protection;
pub use protection::Protection;
#[path = "view/protection.rs"]
mod protection_view;
pub use protection_view::{
    PROTECTION_NOTE, PromotionView, promotion_text, promotion_view, protection_cards,
    protection_heading,
};
#[path = "view/augments.rs"]
mod augment_view;
#[path = "protocol/augments.rs"]
mod augments;
mod input;
pub use augment_view::{AugmentRow, augment_heading, augment_rows};
pub use augments::{AugmentIntent, AugmentPanel, request as augment_request};
#[path = "protocol/prepared.rs"]
mod prepared;
#[path = "view/profile.rs"]
mod profile;
mod protocol;
mod state;
mod view;
pub use achievements::{next_request as achievement_next_request, request as achievement_request};
pub use input::{blessings_key, open_key, set_target};
pub use prepared::PreparedRequest;
pub use profile::{ProfileRow, profile_heading, profile_rows};
pub use protocol::{
    BlessingsPanel, Intent, apply_blessing_holdings, apply_result, decode_statistics_reply,
    request, request_blessings,
};
pub use state::{
    BadgeFilter, BadgeRow, CyclopediaCharacterPanel, FeedbackTab, HistoryRow, OwnStatistics,
    OwnStatisticsRefusal, OwnStatisticsStatus, TabExtensions,
};
pub use view::{
    CombatRow, badge_rows, badge_text, blessings_text, combat_detail, combat_rows, history_rows,
    misc_bars, misc_cards, overview_bars, overview_cards, panel_text, store_blessings, store_cards,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "tests/combat_modifiers.rs"]
mod combat_modifier_tests;

#[cfg(test)]
#[path = "tests/e2e_c03.rs"]
mod e2e_c03;

#[cfg(test)]
#[path = "tests/e2e_c20a.rs"]
mod e2e_c20a;

#[cfg(test)]
#[path = "tests/e2e_p12b.rs"]
mod e2e_p12b;

#[cfg(test)]
#[path = "tests/e2e_c15.rs"]
mod e2e_c15;

#[cfg(test)]
#[path = "tests/e2e_s16b.rs"]
mod e2e_s16b;

#[cfg(test)]
#[path = "tests/general_stats_selection.rs"]
mod general_stats_selection;

#[cfg(test)]
#[path = "tests/stamina.rs"]
mod stamina_tests;

#[cfg(test)]
#[path = "tests/gap_character_tabs.rs"]
mod gap_character_tabs;
#[cfg(test)]
#[path = "tests/profile.rs"]
mod profile_tests;

pub use items::filter as holdings_filter;
