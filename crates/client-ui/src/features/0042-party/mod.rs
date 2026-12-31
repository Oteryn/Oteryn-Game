//! Server-confirmed party membership and invitations.
#[cfg(test)]
#[path = "tests/e2e_s01.rs"]
mod e2e_s01;
mod input;
mod protocol;
#[path = "../0592-party-revoke/protocol.rs"]
mod revoke;
mod state;
#[cfg(test)]
mod tests;
mod view;

pub use input::{Action, PartyInput, open_key};
pub use oteryn_client_runtime::party::{EntityRef, PartyCommand, PartyResponse, party};
pub use protocol::{
    apply_operation, apply_result, apply_roster_state, available_roster, prepare, push_feedback,
    replace_outgoing_invitations, request, unavailable_roster,
};
pub use state::{Intent, ListAction, ListSort, PartyPanel};
pub use view::{panel_text, panel_text_at};
