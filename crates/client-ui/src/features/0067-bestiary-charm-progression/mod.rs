#[path = "state/browser.rs"]
mod browser;
#[path = "state/selector.rs"]
mod selector;
pub use selector::Selector;
#[path = "state/catalogue.rs"]
pub mod catalogue;
#[path = "state/charm_browser.rs"]
pub mod charm_browser;
#[path = "view/illustration.rs"]
mod illustration;
mod input;
mod protocol;
#[path = "../0609-bestiary-quick-loot/protocol.rs"]
mod quick_loot;
mod state;
mod view;
pub use input::open_key;
pub use protocol::request;
pub use state::{BestiaryStages, Intent, Panel, RaceFilter};
pub use view::{bestiary_detail_text, bestiary_text, charms_text, panel_text};
#[cfg(test)]
mod tests;
