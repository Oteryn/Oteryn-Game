//! Server modal values that outlive their connection.
pub mod motd;
pub mod owner;
pub mod rules;
pub mod store;
use super::connection::AdmittedSession;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::server_modal::CAPABILITY_SERVER_MODAL_V1;
pub use owner::ModalHub;

/// An uncertain rule commit must not become a refusal or a successful answer.
pub enum ServerModalOutcome {
    Reply(Vec<u8>),
    LoggedOut(Vec<u8>),
    Unavailable,
    Receipt(super::ReceiptOutcome<(oteryn_protocol_oteryn::CommandStatus, Vec<u8>)>),
}

impl AdmissionOwners<'_, '_, '_> {
    pub fn queue_login_notice(&self, admitted: AdmittedSession) {
        if self.server_motd.is_empty()
            || !admitted
                .continuity
                .selected_capabilities
                .contains(CAPABILITY_SERVER_MODAL_V1)
        {
            return;
        }
        if let Some(root) = self.states.server_messages.connection_root(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        ) && let Some(dialog) = motd::dialog(self.server_motd)
        {
            self.states.server_modals.queue_login_notice(root, dialog);
        }
    }

    pub fn server_modal_dialog_pending(&self, admitted: AdmittedSession, dialog_id: u32) -> bool {
        self.states
            .server_messages
            .connection_root(
                admitted.game_session_id,
                admitted.continuity.connection_generation,
            )
            .is_some_and(|root| self.states.server_modals.pending_dialog(root, dialog_id))
    }
}
