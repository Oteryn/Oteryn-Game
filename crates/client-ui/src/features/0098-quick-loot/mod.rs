pub use oteryn_client_runtime::discovery::quick_loot::*;
mod input;
#[path = "../0757-quick-loot-corpse-count/view.rs"]
mod notice;
mod protocol;
mod state;
mod view;
pub use input::{nearby_key, open_key};
pub use notice::result_notice;
pub use protocol::{Action, apply_result, refusal_notice, request};
#[path = "protocol/destinations.rs"]
mod destinations;
pub use destinations::{
    DestinationEdit, DestinationKind, apply_destination_result, destination_request,
};
pub use state::{Discovery, Panel};
pub use view::panel_text;
#[cfg(test)]
#[path = "tests/e2e_i07.rs"]
mod e2e_i07;
