use crate::play::{Outbox, mailbox::lock};

#[path = "../0667-highscores-loyalty-v2/protocol.rs"]
mod loyalty_v2;

impl Outbox {
    pub(in crate::play) fn highscores_continuation_command(
        &self,
    ) -> Option<oteryn_client_runtime::server_mechanic::ServerMechanicCommand> {
        oteryn_client_ui::highscores::catalogue_continuation(&mut lock(&self.0).highscores)
    }
    pub(in crate::play) fn highscores_initialize(
        &self,
        selected: bool,
        loyalty: bool,
        loyalty_v2: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.highscores.selected = selected;
        mailbox.highscores.loyalty_selected = loyalty || loyalty_v2;
        mailbox.highscores.loyalty_v2_selected = loyalty_v2;
    }
    pub(in crate::play) fn highscores_catalogue_initialize(&self, selected: bool, battleye: bool) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.highscores;
        panel.catalogue_selected = selected;
        panel.catalogue_pending = false;
        panel.catalogue_loaded = false;
        panel.catalogue.clear();
        panel.battleye_selected = selected && battleye;
        panel.battleye.clear();
        if selected {
            panel.reply = None;
        } else {
            panel.world_type = None;
        }
    }
    pub(in crate::play) fn highscores_refusal(&self, error: &oteryn_session::SessionError) -> bool {
        use oteryn_session::{FoundationProtocolError as Code, SessionError};

        let SessionError::CommandRefused { code } = *error else {
            return false;
        };
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.highscores;
        if loyalty_v2::snapshot_expired(panel, code) {
            return true;
        }
        let feedback = match code {
            code if code == Code::NotSupported.code() => {
                if panel.category == oteryn_client_ui::highscores_loyalty::LOYALTY_CATEGORY {
                    tr!("The server does not offer Loyalty highscores.")
                } else {
                    tr!("The server does not offer this highscores category.")
                }
            }
            code if code == Code::SnapshotExpired.code() => {
                tr!("The highscores snapshot expired. Refresh to start again.")
            }
            code if code == Code::PayloadLimitExceeded.code() => {
                tr!("The highscores reply is too large. Narrow your filters and retry.")
            }
            _ => tr!("The server refused the highscores query."),
        };
        oteryn_client_ui::highscores::refuse_query(panel, feedback);
        true
    }
    pub(in crate::play) fn highscores_result(
        &self,
        response: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        let mut mailbox = lock(&self.0);
        if oteryn_client_ui::highscores::loyalty_v2::is_active(&mailbox.highscores) {
            oteryn_client_ui::highscores::loyalty_v2::apply_result(
                &mut mailbox.highscores,
                response,
            );
        } else if mailbox.highscores.catalogue_selected {
            oteryn_client_ui::highscores_catalogue::apply_result(&mut mailbox.highscores, response);
        } else {
            oteryn_client_ui::highscores::apply_result(&mut mailbox.highscores, response);
        }
    }
}
