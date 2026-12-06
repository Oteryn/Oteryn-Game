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
    pub(in crate::play) fn highscores_snapshot_expired(
        &self,
        error: &oteryn_session::SessionError,
    ) -> bool {
        loyalty_v2::snapshot_expired(&mut lock(&self.0).highscores, error)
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
