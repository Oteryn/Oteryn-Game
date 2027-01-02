use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn cast_control_input(
        &self,
        events: &[oteryn_input_actions::NormalizedInputEvent],
    ) -> bool {
        if !oteryn_client_ui::cast_control::open_key(events) {
            return false;
        }
        self.cast_control_open();
        true
    }
    pub fn cast_control_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::CastControl, &self.commands, |mailbox, commands| {
            if mailbox.cast_control.selected {
                submit(mailbox, commands, 5);
            } else if mailbox.cast_control.consent_selected {
                submit(mailbox, commands, 2);
            }
        });
    }
    pub fn cast_control_request(&self, action: usize) {
        let mut shared = lock(&self.mailbox);
        submit(&mut shared, &self.commands, action);
    }
}
pub(in crate::play) fn submit(
    shared: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    action: usize,
) {
    let panel = &mut shared.cast_control;
    let message = if (2..=4).contains(&action) {
        oteryn_client_ui::cast_consent::protocol::request(
            panel,
            match action {
                2 => None,
                3 => Some(true),
                _ => Some(false),
            },
        )
    } else {
        oteryn_client_ui::cast_control::command(panel, action)
    };
    match message.and_then(|m| m.encode().map_err(|_| tr!("Invalid settings"))) {
        Ok(payload) => {
            let command = oteryn_client_runtime::server_mechanic::ServerMechanicCommand {
                capability: if (2..=4).contains(&action) { 292 } else { 290 },
                command_type: if (2..=4).contains(&action) { 503 } else { 502 },
                payload,
            };
            panel.pending = commands
                .send(crate::combat_input::PlayCommand::ServerMechanic(command))
                .is_ok();
            panel.sent_cap = (panel.pending && action == 0).then_some(panel.cap);
            if !panel.pending {
                panel.feedback = tr!("The session has ended").into();
            }
        }
        Err(message) => panel.feedback = message.into(),
    }
}
