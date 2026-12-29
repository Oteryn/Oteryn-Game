use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::world_interaction::Target;
use oteryn_client_ui::house_furniture_wrap::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    if mailbox.panel_read_pending(crate::play::activity_scope::PanelRead::HouseFurniture) {
        return;
    }
    let panel = &mut mailbox.properties.house_furniture_wrap;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent) {
        Ok(command) => {
            if oteryn_client_ui::house_furniture_wrap::request(panel, command.payload.clone())
                && commands.send(PlayCommand::Feature(command)).is_err()
            {
                panel.pending = false;
                panel.feedback = tr!("The session has ended").into();
            }
        }
        Err(message) => panel.feedback = message,
    }
}
impl PlayLink {
    pub fn house_furniture_edit(&self, value: String) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.house_furniture_wrap;
        if !panel.pending && value.len() <= 3 && value.chars().all(|ch| ch.is_ascii_digit()) {
            panel.choice = value;
        }
    }
    pub fn house_furniture_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn house_furniture_open(&self) {
        self.open_house_furniture(None);
    }
    pub(crate) fn open_house_furniture(&self, target: Option<&Target>) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.house_furniture_wrap;
        panel.open = true;
        if panel.pending {
            return;
        }
        panel.direct = false;
        if panel.handles_selected {
            panel.clicked = None;
            panel.reviewed_payload = None;
            panel.catalogue = None;
            panel.handles.clear();
            panel.choice.clear();
        }
        if panel.handles_selected
            && let Some(target) = target
        {
            let Target::Item(handle) = target else {
                panel.feedback = tr!("This item has no current item handle. Click it again").into();
                return;
            };
            panel.clicked = Some(*handle);
        }
        mailbox.request_panel_read(crate::play::activity_scope::PanelRead::HouseFurniture, &self.commands, |mailbox, commands| {
            submit(mailbox, commands, Intent::Refresh);
        });
    }
    /// Wraps or unwraps the item at once, as the reference's `g_game.wrap`. The server needs the
    /// revision of the item, so its list is read first and the change follows without a window.
    #[cfg(bevy_shell)]
    pub(crate) fn wrap_item(
        &self,
        handle: oteryn_client_runtime::inventory::ItemHandle,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.house_furniture_wrap;
        if !panel.selected || !panel.handles_selected || panel.pending {
            return false;
        }
        panel.clicked = Some(handle);
        panel.reviewed_payload = None;
        panel.catalogue = None;
        panel.handles.clear();
        panel.choice.clear();
        submit(&mut mailbox, &self.commands, Intent::Refresh);
        let panel = &mut mailbox.properties.house_furniture_wrap;
        panel.direct = panel.pending;
        panel.direct
    }
    /// Continues a direct wrap when the server answered: the change, the next page of the list,
    /// or the reason it ended.
    pub(in crate::play) fn pump_direct_wrap(&self) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mailbox.properties.house_furniture_wrap;
        if !panel.direct || panel.pending {
            return;
        }
        if panel.clicked.is_some() && panel.handles.contains(&panel.clicked) {
            // The first request is the window's review, the second one is sent.
            submit(&mut mailbox, &self.commands, Intent::Apply);
            submit(&mut mailbox, &self.commands, Intent::Apply);
        } else if panel.catalogue.as_ref().is_some_and(|page| page.more) {
            submit(&mut mailbox, &self.commands, Intent::Next);
        }
        let panel = &mut mailbox.properties.house_furniture_wrap;
        if !panel.pending {
            panel.direct = false;
            let feedback = panel.feedback.clone();
            if !feedback.is_empty() {
                mailbox
                    .world_context
                    .set_feedback(feedback, std::time::Instant::now());
            }
        }
    }
    pub fn house_furniture_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::house_furniture_wrap::open_key(events) {
            return false;
        }
        self.house_furniture_open();
        true
    }
}
