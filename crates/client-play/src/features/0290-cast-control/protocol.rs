use crate::play::{Outbox, mailbox::lock};
impl Outbox {
    pub(in crate::play) fn cast_consent_initialize(&self, selected: bool) {
        lock(&self.0).cast_control.consent_selected = selected;
    }

    pub(in crate::play) fn cast_control_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.cast_control = oteryn_client_ui::cast_control::Panel {
            selected,
            open: mailbox.panel_open_during_init(crate::play::activity_scope::PanelRead::CastControl),
            ..Default::default()
        };
    }
    pub(in crate::play) fn cast_consent_result(
        &self,
        request: &oteryn_client_runtime::server_mechanic::ServerMechanicCommand,
        result: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        let mut shared = lock(&self.0);
        let panel = &mut shared.cast_control;
        panel.pending = false;
        if !matches!(result.status,
            oteryn_session::CommandStatus::Accepted | oteryn_session::CommandStatus::DuplicateReplay
        ) || oteryn_client_ui::cast_consent::protocol::apply(panel, &result.payload).is_err()
        {
            panel.feedback = tr!("Character consent unavailable; refresh and try again").into();
        } else if matches!(
            oteryn_client_runtime::cast::Message::decode(&request.payload),
            Ok(oteryn_client_runtime::cast::Message::ConsentSet { .. })
        ) {
            shared.connection.notices.confirm(
                crate::play::mailbox::logout::ExchangeSlot::CastConsent,
                tr!("Cast consent updated."),
            );
        }
    }
    pub(in crate::play) fn cast_control_result(
        &self,
        result: &oteryn_client_runtime::server_mechanic::ServerMechanicResponse,
    ) {
        let mut shared = lock(&self.0);
        let panel = &mut shared.cast_control;
        panel.pending = false;
        let value = oteryn_client_runtime::cast::Message::decode(&result.payload);
        let stopped = matches!(value, Ok(oteryn_client_runtime::cast::Message::End));
        if result.status != oteryn_session::CommandStatus::Accepted
            || value
                .ok()
                .filter(|v| {
                    matches!(
                        v,
                        oteryn_client_runtime::cast::Message::CasterState { .. }
                            | oteryn_client_runtime::cast::Message::End
                    )
                })
                .and_then(|v| panel.apply(v).ok())
                .is_none()
        {
            panel.sent_cap = None;
            panel.feedback =
                tr!("Cast unavailable; refresh consent or saved account settings").into();
        }
        if stopped && result.status == oteryn_session::CommandStatus::Accepted {
            shared.cast_chat.lines.clear();
            shared.cast_chat.subjects.clear();
            shared.cast_chat.roster_revision = 0;
        }
    }
}
