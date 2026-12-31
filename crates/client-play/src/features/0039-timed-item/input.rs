use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_ui::timed_item::Intent;
use oteryn_input_actions::NormalizedInputEvent;
use oteryn_session::{EntityKind, EntityRef, ItemHandle};
use tokio::sync::mpsc::UnboundedSender;

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    intent: Intent,
) {
    let npc = if intent == Intent::Repair {
        repair_npc(mailbox)
    } else {
        None
    };
    let panel = &mut mailbox.properties.timed_item;
    if !panel.selected {
        panel.feedback = tr!("Unavailable in this session").into();
        return;
    }
    if panel.pending {
        panel.feedback = tr!("Waiting for the server").into();
        return;
    }
    match super::protocol::command(panel, intent, npc) {
        Ok(command) => {
            if !oteryn_client_ui::timed_item::request(panel, command.kind) {
                return;
            }
            #[cfg(bevy_shell)]
            if intent == Intent::Inspect
                && let Some(target) = mailbox.properties.expiry_pending
                && oteryn_client_runtime::timed_item::decode_timed_item_intent(&command.payload)
                    .is_ok_and(|inspect| inspect.target == target && inspect.expected_revision == 0)
            {
                // The form now owns this reply. Its reducer also updates the expiry label.
                mailbox.properties.expiry_pending = None;
                return;
            }
            if commands.send(PlayCommand::Feature(command)).is_err() {
                panel.failed(tr!("The session has ended"));
            }
        }
        Err(message) => panel.feedback = message,
    }
}
/// The server's conversation and named spatial projection must refer to the same live NPC.
pub(in crate::play) fn repair_npc(mailbox: &Mailbox) -> Option<EntityRef> {
    let dialogue = &mailbox.dialogue;
    if dialogue.pending {
        return None;
    }
    offered_repair(mailbox)
}

/// The same NPC, also while the player waits for an answer.
fn offered_repair(mailbox: &Mailbox) -> Option<EntityRef> {
    let dialogue = &mailbox.dialogue;
    if !dialogue.selected
        || !dialogue.open
        || dialogue.lines.is_empty()
        || mailbox.npc_dialog_dismissed
    {
        return None;
    }
    let target = dialogue.target?;
    mailbox.entities_wire.iter().find_map(|entity| {
        (entity.entity == target
            && entity.kind == EntityKind::Npc
            && entity
                .display_name
                .as_ref()
                .and_then(|name| name.as_str().ok())
                == Some("Aldo"))
        .then_some(target)
    })
}

/// The boots Aldo repairs (Tibia item 6530, `content/npcs/aldo-repair.json`). The inventory names
/// items by their place in the catalogue instead.
const WORN_SOFT_BOOTS: u32 = 6530;

/// The worn boots of the selected item's kind; no other item can be repaired.
/// The main backpack projection is newest first, in descending placement ordinal.
pub(super) fn preferred_repair_target(mailbox: &Mailbox, selected: &str) -> Option<ItemHandle> {
    let entries = &mailbox.inventory.inventory.as_ref()?.entries;
    let handle = selected.trim().parse::<ItemHandle>().ok()?;
    let definition = entries
        .iter()
        .find(|item| item.handle == handle)
        .filter(|item| {
            crate::play::PreferenceStore::item_source_id(item.item_definition_ref)
                == Some(WORN_SOFT_BOOTS)
        })?
        .item_definition_ref;
    entries
        .iter()
        .find(|item| item.item_definition_ref == definition)
        .map(|item| item.handle)
}

#[cfg(bevy_shell)]
impl PlayLink {
    /// The NPC window shows the talk from the first answer on, and the trade.
    pub fn npc_window_is_open(&self) -> bool {
        if self.npc_shop_is_open() {
            return true;
        }
        let mailbox = lock(&self.mailbox);
        let dialogue = &mailbox.dialogue;
        !mailbox.npc_dialog_dismissed && dialogue.selected && !dialogue.lines.is_empty()
    }

    pub fn timed_item_repair_available(&self, target: EntityRef) -> bool {
        let mailbox = lock(&self.mailbox);
        mailbox.properties.timed_item.selected && repair_npc(&mailbox) == Some(target)
    }

    pub fn timed_item_open_repair(&self, target: EntityRef, lines: &[String]) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.properties.timed_item.selected
            && repair_npc(&mailbox) == Some(target)
            && mailbox.dialogue.lines == lines
        {
            mailbox.properties.timed_item.open = true;
        }
    }
}

impl PlayLink {
    pub fn timed_item_edit(&self, field: usize, value: String) {
        edit(&mut lock(&self.mailbox).properties.timed_item, field, value);
    }
    pub fn timed_item_request(&self, intent: Intent) {
        submit(&mut lock(&self.mailbox), &self.commands, intent);
    }
    pub fn timed_item_open(&self) {
        lock(&self.mailbox).properties.timed_item.open = true;
    }
    /// Opens the timed item window for one item and asks the server for its current revision;
    /// the reply fills the revision that Use and Repair then send.
    pub fn timed_item_inspect(&self, handle: oteryn_session::ItemHandle) {
        let mut mailbox = lock(&self.mailbox);
        let properties = &mut mailbox.properties;
        properties.timed_item.open = true;
        if properties.timed_item.pending {
            // The in-flight request keeps its item; its reply retargets the form and the next
            // form tick inspects this one.
            properties.timed_item_deferred = Some(handle);
            return;
        }
        properties.timed_item_deferred = None;
        retarget(&mut properties.timed_item, handle);
        submit(&mut mailbox, &self.commands, Intent::Inspect);
    }
    pub fn timed_item_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::timed_item::open_key(events) {
            return false;
        }
        self.timed_item_open();
        true
    }
}

/// Points the form at `handle`; a new target starts from revision 0 until it is inspected.
pub(in crate::play) fn retarget(
    panel: &mut oteryn_client_ui::timed_item::Panel,
    handle: oteryn_session::ItemHandle,
) {
    let value = handle.get().to_string();
    if panel.fields[0] != value {
        edit(panel, 0, value);
        edit(panel, 1, "0".into());
    }
}

/// Inspects the item chosen while an earlier request was pending, once its reply has arrived.
pub(in crate::play) fn tick(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>) {
    if mailbox.properties.timed_item.pending {
        return;
    }
    let Some(handle) = mailbox.properties.timed_item_deferred.take() else {
        return;
    };
    retarget(&mut mailbox.properties.timed_item, handle);
    submit(mailbox, commands, Intent::Inspect);
}

pub(in crate::play) fn edit(
    panel: &mut oteryn_client_ui::timed_item::Panel,
    field: usize,
    value: String,
) {
    if panel.pending || value.len() > 64 || value.contains('\0') {
        return;
    }
    if let Some(slot) = panel.fields.get_mut(field) {
        if *slot == value {
            return;
        }
        *slot = value;
        if field == 0 {
            // The previous item's details never describe the new one, even if its inspection fails.
            panel.summary.clear();
        }
    }
}
