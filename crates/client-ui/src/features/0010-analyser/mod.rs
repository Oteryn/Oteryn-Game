//! oteryn-choice: native local view of confirmed server facts, with no gameplay authority.

macro_rules! analyser_local {
    ($en:expr, $pl:expr) => {
        if $crate::localization::current() == $crate::localization::Language::Pl {
            $pl
        } else {
            $en
        }
    };
}
macro_rules! analyser_format {
    ($en:literal, $pl:literal $($args:tt)*) => {analyser_local!(format!($en $($args)*), format!($pl $($args)*))};
}
macro_rules! analyser_write {
    ($out:expr, $en:literal, $pl:literal $($args:tt)*) => {analyser_local!(write!($out, $en $($args)*), write!($out, $pl $($args)*))};
}
macro_rules! analyser_writeln {
    ($out:expr, $en:literal, $pl:literal $($args:tt)*) => {analyser_local!(writeln!($out, $en $($args)*), writeln!($out, $pl $($args)*))};
}
#[path = "state/bosses.rs"]
pub mod bosses;
#[path = "view/compact.rs"]
mod compact;
#[path = "state/display.rs"]
pub mod display;
mod input;
pub use compact::{compact_rows, compact_with_history};
#[path = "state/kills.rs"]
pub mod kills;
#[path = "state/party.rs"]
pub mod party;
#[path = "state/party_import.rs"]
pub mod party_import;
pub mod protocol;
mod state;
#[path = "state/tracking.rs"]
pub mod tracking;
mod view;
pub use input::{open_key, select_tool, set_item_price, set_xp_goal};
pub use state::{Capabilities, Panel, Tool};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceSource {
    Merchant,
    Market,
    Own,
}

pub use view::{DamageSource, damage_sources, panel_text, session_text, session_text_at};
#[cfg(test)]
#[path = "tests/measurements.rs"]
mod measurement_tests;
#[cfg(test)]
#[path = "tests/outgoing.rs"]
mod outgoing_tests;
#[cfg(test)]
#[path = "tests/state.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/loot_tracker.rs"]
mod loot_tracker_tests;

#[cfg(test)]
#[path = "tests/loot_tracker_deferred.rs"]
mod loot_tracker_deferred_tests;

#[cfg(test)]
#[path = "tests/bosses.rs"]
mod boss_tracker_tests;
#[cfg(test)]
#[path = "tests/kills.rs"]
mod kill_tracker_tests;
#[cfg(test)]
#[path = "tests/party_import.rs"]
mod party_import_tests;
#[cfg(test)]
#[path = "tests/report_text.rs"]
mod report_text_tests;
