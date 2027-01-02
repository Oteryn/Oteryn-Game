//! One bounded owner read before a multiaction can use a food/potion alternative.
use super::{BarAction, ItemCooldownRead};
use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{Mailbox, lock},
    },
};
use std::num::NonZeroU32;
use tokio::sync::mpsc::UnboundedSender;

fn definitions(mailbox: &Mailbox, action: &BarAction) -> Vec<u32> {
    let BarAction::Multi { actions } = action else {
        return Vec::new();
    };
    actions
        .iter()
        .filter_map(|action| match action {
            BarAction::Use {
                definition,
                sub_type,
                ..
            } if super::item_actions::item_source(mailbox, *definition, *sub_type).is_some()
                && super::item_actions::rune_entry(mailbox, *definition).is_none() =>
            {
                Some(definition.get())
            }
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn send(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, request: ItemCooldownRead) {
    let payload = oteryn_client_ui::action_bar_cooldowns::request(&request.definitions);
    if let Some(payload) = payload
        && commands
            .send(PlayCommand::Feature(
                oteryn_client_runtime::raw_feature::FeatureCommand {
                    capability: 463,
                    kind: 6147,
                    payload,
                },
            ))
            .is_ok()
    {
        mailbox.bar_actions.item_cooldown_read = Some(request);
    } else {
        mailbox.spell_bar.feedback = tr!("Item cooldown query unavailable; no action sent").into();
    }
}
pub(super) fn begin(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    slot: NonZeroU32,
    action: &BarAction,
    activate: bool,
) -> bool {
    let definitions = definitions(mailbox, action);
    if !definitions.is_empty() && !mailbox.bar_actions.item_cooldowns_selected {
        mailbox.spell_bar.feedback = tr!("Item cooldown data unavailable in this session").into();
        return true;
    }
    let request = ItemCooldownRead {
        slot,
        action: Some(action.clone()),
        definitions,
        activate,
        ready: false,
        cursor: mailbox.bar_actions.cursor.clone(),
        cursor_place: mailbox.bar_actions.cursor_place,
        tab: mailbox.chat.console.current.clone(),
        spell: None,
        cast_at: None,
    };
    if activate && activation_pending(mailbox) {
        defer(mailbox, request);
        return true;
    }
    if request.definitions.is_empty() {
        return false;
    }
    if let Some(pending) = &mut mailbox.bar_actions.item_cooldown_read {
        if activate && pending.slot == slot && pending.action == request.action {
            pending.activate = true;
            pending.cursor = request.cursor;
            pending.cursor_place = request.cursor_place;
            pending.tab = request.tab;
        } else if activate {
            defer(mailbox, request);
        }
    } else {
        send(mailbox, commands, request);
    }
    true
}
fn activation_pending(mailbox: &Mailbox) -> bool {
    let state = &mailbox.bar_actions;
    state
        .item_cooldown_read
        .as_ref()
        .is_some_and(|read| read.activate)
        || !state.deferred_presses.is_empty()
}
/// A press behind another one waits for its turn. A slot waits once, however often it is pressed.
fn defer(mailbox: &mut Mailbox, request: ItemCooldownRead) {
    let state = &mut mailbox.bar_actions;
    let waits = state
        .item_cooldown_read
        .iter()
        .filter(|read| read.activate)
        .chain(&state.deferred_presses)
        .any(|press| press.cast_at.is_none() && press.slot == request.slot);
    if !waits {
        state.deferred_presses.push_back(request);
    }
}
/// The press of a slot with a learned spell and no saved action keeps its place as well.
pub(in crate::play) fn spell_waits(link: &PlayLink, slot: NonZeroU32) -> bool {
    let mut mailbox = lock(&link.mailbox);
    if mailbox.world_input_blocked() || !activation_pending(&mailbox) {
        return false;
    }
    crate::play::feature_0287_actor_spell_catalog::view::resolve_archive_bindings(&mut mailbox);
    let spell = mailbox.spell_bar.bar.spell(slot);
    let cursor = mailbox.bar_actions.cursor.clone();
    let cursor_place = mailbox.bar_actions.cursor_place;
    let tab = mailbox.chat.console.current.clone();
    defer(
        &mut mailbox,
        ItemCooldownRead {
            slot,
            action: None,
            definitions: Vec::new(),
            activate: true,
            ready: false,
            cursor,
            cursor_place,
            tab,
            spell,
            cast_at: None,
        },
    );
    true
}
/// An armed spell clicked onto a tile keeps its place too, so that no later press overtakes it.
pub(in crate::play) fn cast_at_waits(
    link: &PlayLink,
    spell: NonZeroU32,
    position: oteryn_session::SpellTargetPosition,
) -> bool {
    let mut mailbox = lock(&link.mailbox);
    if !activation_pending(&mailbox) {
        return false;
    }
    let state = &mut mailbox.bar_actions;
    state.deferred_presses.push_back(ItemCooldownRead {
        slot: spell,
        action: None,
        definitions: Vec::new(),
        activate: true,
        ready: false,
        cursor: None,
        cursor_place: state.cursor_place,
        tab: None,
        spell: None,
        cast_at: Some(position),
    });
    true
}
/// Whether the slot still holds what was pressed; an edit elsewhere on the bar does not matter.
fn current(mailbox: &Mailbox, request: &ItemCooldownRead) -> bool {
    if mailbox.world_input_blocked() {
        return false;
    }
    if request.cast_at.is_some() {
        return true;
    }
    mailbox
        .bar_actions
        .saved
        .0
        .get(&(request.slot.get() as usize - 1))
        == request.action.as_ref()
        && (request.action.is_some() || mailbox.spell_bar.bar.spell(request.slot) == request.spell)
}
/// Puts the pointer and the chat tab of the press in place of those of now, or back again.
fn swap_moment(mailbox: &mut Mailbox, request: &mut ItemCooldownRead) {
    let bar = &mut mailbox.bar_actions;
    std::mem::swap(&mut bar.cursor, &mut request.cursor);
    std::mem::swap(&mut bar.cursor_place, &mut request.cursor_place);
    std::mem::swap(&mut mailbox.chat.console.current, &mut request.tab);
}
/// The answer to an earlier press comes first: until then this one would only be refused.
fn held(mailbox: &mut Mailbox, request: &mut ItemCooldownRead) -> bool {
    swap_moment(mailbox, request);
    let held = request
        .action
        .as_ref()
        .is_some_and(|action| super::assignments::waits_for_answer(mailbox, action));
    swap_moment(mailbox, request);
    held
}
fn run(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    mut request: ItemCooldownRead,
) {
    swap_moment(mailbox, &mut request);
    super::assignments::activate_without_item_read(mailbox, commands, request.slot);
    super::assignments::open_for_paste(mailbox);
    swap_moment(mailbox, &mut request);
}
impl PlayLink {
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn bar_item_read_pending(&self) -> bool {
        lock(&self.mailbox).bar_actions.item_cooldown_read.is_some()
    }
    pub(in crate::play) fn bar_activation_pending(&self) -> bool {
        activation_pending(&lock(&self.mailbox))
    }
    pub(in crate::play) fn pump_bar_item_cooldowns(&self, preview: bool) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox
            .bar_actions
            .item_cooldown_read
            .as_ref()
            .is_some_and(|read| !read.ready)
        {
            return;
        }
        let request = mailbox.bar_actions.item_cooldown_read.take();
        if let Some(mut request) = request
            && request.activate
            && current(&mailbox, &request)
        {
            if held(&mut mailbox, &mut request) {
                mailbox.bar_actions.item_cooldown_read = Some(request);
                return;
            }
            run(&mut mailbox, &self.commands, request);
        }
        while let Some(mut request) = mailbox.bar_actions.deferred_presses.pop_front() {
            if !current(&mailbox, &request) {
                continue;
            }
            if !request.definitions.is_empty() {
                send(&mut mailbox, &self.commands, request);
                return;
            }
            if held(&mut mailbox, &mut request) {
                mailbox.bar_actions.deferred_presses.push_front(request);
                return;
            }
            if request.action.is_some() {
                run(&mut mailbox, &self.commands, request);
            } else {
                drop(mailbox);
                if let Some(position) = request.cast_at {
                    crate::play::feature_local_cursor_spells::input::send_cast_at(
                        self,
                        request.slot,
                        position,
                    );
                } else {
                    super::super::input::cast_bound(self, request.slot);
                }
                mailbox = lock(&self.mailbox);
            }
        }
        if !preview
            || !mailbox.bar_actions.item_cooldowns_selected
            || mailbox.world_input_blocked()
            || mailbox.world_context.pending
        {
            return;
        }
        let next = mailbox
            .bar_actions
            .saved
            .0
            .iter()
            .find_map(|(slot, action)| {
                definitions(&mailbox, action)
                    .iter()
                    .any(|id| {
                        !mailbox.bar_actions.item_cooldowns.contains_key(id)
                            && !mailbox.bar_actions.item_cooldown_rejected.contains(id)
                    })
                    .then(|| NonZeroU32::new(*slot as u32 + 1).map(|slot| (slot, action.clone())))
                    .flatten()
            });
        if let Some((slot, action)) = next {
            begin(&mut mailbox, &self.commands, slot, &action, false);
        }
    }
}
