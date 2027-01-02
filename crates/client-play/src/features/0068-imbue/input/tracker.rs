//! Serialize background gear reads with the existing inspection controller.
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::imbue::equipment_tracker::GearScope;
use oteryn_client_ui::inspection::Request;
use std::time::Instant;
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn scope(mailbox: &Mailbox) -> Vec<GearScope> {
    oteryn_client_ui::equipment::rows(Some(&mailbox.depot.items.inventory), true)
        .into_iter()
        .filter_map(|slot| {
            slot.item.map(|item| GearScope {
                handle: item.handle,
                definition_ref: item.item_definition_ref.get(),
                label: slot.label.into(),
            })
        })
        .collect()
}
pub(in crate::play) fn enqueue(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    force: bool,
) -> bool {
    mailbox.imbue.equipment.available = mailbox.discovery.inspection.selected;
    // A closed tracker is brought up to date when it opens.
    if !mailbox.imbue.tracker_open || mailbox.imbue_shutdown {
        return false;
    }
    let scope = scope(mailbox);
    mailbox.imbue.equipment.reconcile(scope);
    if mailbox.world_input_blocked() {
        mailbox.imbue.equipment.reconcile(vec![]);
        return false;
    }
    if mailbox.discovery.inspection.pending {
        return false;
    }
    if force {
        mailbox.imbue.equipment.refresh_now();
    }
    let Some(item) = mailbox.imbue.equipment.next(Instant::now()) else {
        return false;
    };
    // An open item inspection keeps its item; the answer goes to the tracker alone.
    let aside = mailbox.discovery.inspection.open;
    let command = if aside {
        oteryn_client_ui::inspection::request_aside(
            &mailbox.discovery.inspection,
            Request::Item(item),
        )
    } else {
        oteryn_client_ui::inspection::request(
            &mut mailbox.discovery.inspection,
            Request::Item(item),
        )
    };
    let Some(command) = command else {
        mailbox.imbue.equipment.pending = None;
        return false;
    };
    if commands.send(PlayCommand::ServerMechanic(command)).is_err() {
        mailbox.discovery.inspection.pending = false;
        mailbox.imbue.equipment.pending = None;
        mailbox.imbue.equipment.feedback = Some(tr!("The session has ended"));
        return false;
    }
    if aside {
        mailbox.imbue.equipment.aside = Some(item);
    }
    true
}
pub(in crate::play) fn set_filter(mailbox: &mut Mailbox, value: &str) -> bool {
    if value.len() > 128 || value.chars().any(char::is_control) {
        return false;
    }
    mailbox.imbue.tracker_minutes = value.to_owned();
    value.trim().is_empty() || value.trim().parse::<u32>().is_ok()
}
impl PlayLink {
    /// Shared frontends drive the existing throttled inspection queue from their frame loop.
    pub fn imbue_tracker_poll(&self) {
        enqueue(&mut lock(&self.mailbox), &self.commands, false);
    }

    pub fn imbue_tracker_close(&self) {
        lock(&self.mailbox).imbue.tracker_open = false;
    }

    pub fn imbue_tracker_toggle_group(&self, group: usize) {
        if let Some(hidden) = lock(&self.mailbox).imbue.tracker_hidden.get_mut(group) {
            *hidden = !*hidden;
        }
    }
    pub fn imbue_tracker_filter(&self, value: &str) -> bool {
        set_filter(&mut lock(&self.mailbox), value)
    }

    pub fn imbue_tracker_refresh(&self) -> bool {
        enqueue(&mut lock(&self.mailbox), &self.commands, true)
    }
}
