#[path = "view/map.rs"]
mod map;
mod protocol;
#[path = "state/ownership.rs"]
pub mod sale;
mod state;
mod view;
pub use map::{MapHouse, filtered_map_houses, map_houses};
pub use protocol::{query, read_acl, replace_door_acl_with_guild, replace_guild_acl, request};
pub use state::Panel;
pub use view::{HouseOrder, browser_text, matches_filters, ownership_text, panel_text};

#[path = "view/ownership_date.rs"]
mod ownership_date;

pub use ownership_date::{format as format_ownership_date, parse as parse_ownership_date};

#[cfg(test)]
#[path = "tests/e2e_w18.rs"]
mod e2e_w18;
