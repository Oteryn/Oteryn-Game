use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::prey::{Intent, request};
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

impl PlayLink {
    pub fn prey_set_open(&self, open: bool) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.prey.open = open;
        if !open {
            mailbox.prey.confirmation = None;
        }
    }

    #[cfg(bevy_shell)]
    pub fn prey_confirm_offer(&self, row: usize) {
        lock(&self.mailbox).prey.confirm_offer(row);
    }

    #[cfg(bevy_shell)]
    pub fn prey_cancel_offer(&self) -> bool {
        lock(&self.mailbox).prey.confirmation.take().is_some()
    }

    pub fn prey_select(&self, slot: u8, index: u8) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.prey.choose_candidate(slot, index) {
            enqueue(&mut mailbox, &self.commands, Intent::Select { slot });
        }
    }

    pub fn prey_request(&self, intent: Intent) {
        enqueue(&mut lock(&self.mailbox), &self.commands, intent);
    }

    /// Reads the slots again while the window is open.
    #[cfg(bevy_shell)]
    pub fn prey_poll(&self) {
        let mut mailbox = lock(&self.mailbox);
        if let Some(request) = oteryn_client_ui::prey::quiet_request(&mut mailbox.prey)
            && self.commands.send(PlayCommand::Prey(request)).is_err()
        {
            mailbox.prey.pending = None;
            mailbox.prey.feedback = Some(tr!("The session has ended."));
        }
    }

    pub fn prey_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::prey::open_key(events) {
            return false;
        }
        self.open_prey();
        true
    }

    pub fn open_prey(&self) {
        lock(&self.mailbox).open_panel_read(
            crate::play::activity_scope::PanelRead::Prey,
            &self.commands,
            |mailbox, commands| {
                enqueue(mailbox, commands, Intent::Refresh);
            },
        );
    }
}

pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if let Some(request) = request(&mut mailbox.prey, intent)
        && commands.send(PlayCommand::Prey(request)).is_err()
    {
        mailbox.prey.pending = None;
        mailbox.prey.feedback = Some(tr!("The session has ended."));
    }
}
