//! Item uses preserve the current session handle and the current server target generation.
use crate::play::{PreferenceStore, mailbox::Mailbox};
use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemUseMode {
    Use,
    SelfActor,
    Target,
    Cursor,
    CursorPosition,
}
impl ItemUseMode {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Use => "use",
            Self::SelfActor => "self",
            Self::Target => "current target",
            Self::Cursor => "crosshair",
            Self::CursorPosition => "cursor position",
        }
    }
}
pub(super) fn use_item(
    mailbox: &mut Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    definition: NonZeroU32,
    sub_type: Option<u32>,
    mode: ItemUseMode,
) {
    if (mode != ItemUseMode::Use && !mailbox.world_context.use_with)
        || mailbox.world_context.pending
    {
        mailbox.spell_bar.feedback = tr!("You are exhausted.").into();
        return;
    }
    let source = item_source(mailbox, definition, sub_type).map(|item| item.handle);
    if source.is_none()
        && !definition_fallback(mailbox, definition, sub_type, mode != ItemUseMode::Use)
    {
        mailbox.spell_bar.feedback = tr!("You cannot use this object.").into();
        return;
    };
    // Without a creature or a tile under the pointer the player picks the target, as OTClient's
    // `useInventoryItemWith` crosshair does.
    if mode == ItemUseMode::Cursor
        || (mode == ItemUseMode::Target && item_target(mailbox, mode).is_none())
        || (mode == ItemUseMode::CursorPosition && shortcut_cursor(mailbox, definition).is_none())
    {
        mailbox
            .world_context
            .begin_shortcut_targeting(source, source.is_none().then_some(definition));
        mailbox.world_context.rune_targeting = shortcut_rune(mailbox, definition);
        return;
    }
    let command = if mode == ItemUseMode::Use {
        Command {
            target: source
                .map(Target::Item)
                .unwrap_or(Target::Definition(definition)),
            action: Action::Use,
            selection: None,
        }
    } else if mode == ItemUseMode::CursorPosition {
        let Some((target, selection)) = shortcut_cursor(mailbox, definition) else {
            return;
        };
        Command {
            target,
            action: source
                .map(Action::UseOn)
                .unwrap_or(Action::UseDefinitionOn(definition)),
            selection: Some(selection),
        }
    } else {
        let Some(target) = item_target(mailbox, mode) else {
            mailbox.spell_bar.feedback = tr!("No current server target is available").into();
            return;
        };
        Command {
            target: Target::Creature(target.entity),
            action: source
                .map(Action::UseOn)
                .unwrap_or(Action::UseDefinitionOn(definition)),
            selection: Some(Selection {
                position: target.position,
                binding: None,
            }),
        }
    };
    if mailbox.send_in_order(
        commands,
        crate::combat_input::PlayCommand::WorldContext(command),
    ) {
        mailbox.world_context.pending = true;
    } else {
        mailbox.spell_bar.feedback = tr!("Session unavailable").into();
    }
}

pub(in crate::play) fn shortcut_cursor(
    mailbox: &Mailbox,
    definition: NonZeroU32,
) -> Option<(Target, Selection)> {
    use super::CursorPlace;
    let place = mailbox.bar_actions.cursor_place;
    if place == CursorPlace::OffMap {
        return None;
    }
    let (target, selection) = mailbox.bar_actions.cursor.clone()?;
    // As with the crosshair, a potion is for the character and a rune or a tool for the tile.
    if place == CursorPlace::Own
        && potion(definition)
        && !matches!(target, Target::Creature(_))
        && let Some(own) = mailbox.bar_actions.own_actor
    {
        return Some((Target::Creature(own.entity), selection));
    }
    let target = oteryn_client_ui::item_use::input::destination(
        shortcut_rune(mailbox, definition),
        Some(target),
        selection.position,
    );
    Some((target, selection))
}

pub(super) fn rune_entry(
    mailbox: &Mailbox,
    definition: NonZeroU32,
) -> Option<&oteryn_session::spell_catalog::SpellCatalogEntry> {
    let source_id = PreferenceStore::item_source_id(definition)?;
    mailbox
        .spell_catalog
        .catalog
        .entries()
        .iter()
        .find(|entry| entry.rune_item == Some(source_id))
}

pub(in crate::play) fn shortcut_rune(mailbox: &Mailbox, definition: NonZeroU32) -> bool {
    let Some(source_id) = PreferenceStore::item_source_id(definition) else {
        return false;
    };
    const RUNE_ITEMS: &[u32] = include!(concat!(env!("OUT_DIR"), "/rune_items.rs"));
    RUNE_ITEMS.binary_search(&source_id).is_ok()
        || mailbox
            .spell_catalog
            .catalog
            .entries()
            .iter()
            .any(|entry| entry.rune_item == Some(source_id))
}

/// Whether the character drinks this item.
pub(in crate::play) fn potion(definition: NonZeroU32) -> bool {
    const POTION_ITEMS: &[u32] = include!(concat!(env!("OUT_DIR"), "/potion_items.rs"));
    PreferenceStore::item_source_id(definition)
        .is_some_and(|id| POTION_ITEMS.binary_search(&id).is_ok())
}

/// The kind of the item a waiting use names.
pub(in crate::play) fn used_definition(mailbox: &Mailbox, action: Action) -> Option<NonZeroU32> {
    match action {
        Action::UseDefinitionOn(definition) => Some(definition),
        Action::UseOn(handle) => carried_items(mailbox)
            .iter()
            .find(|item| item.handle == handle)
            .map(|item| item.item_definition_ref),
        _ => None,
    }
}

/// A potion aimed at the own character is drunk: the server knows that as a plain use.
pub(in crate::play) fn drink(mailbox: &Mailbox, command: Command) -> Command {
    let own = mailbox.bar_actions.own_actor.map(|own| own.entity);
    let on_self = matches!(command.target, Target::Creature(entity) if own == Some(entity));
    if !on_self || !used_definition(mailbox, command.action).is_some_and(potion) {
        return command;
    }
    let target = match command.action {
        Action::UseOn(handle) => Target::Item(handle),
        Action::UseDefinitionOn(definition) => Target::Definition(definition),
        _ => return command,
    };
    Command {
        target,
        action: Action::Use,
        selection: None,
    }
}

pub(in crate::play) fn definition_fallback(
    mailbox: &Mailbox,
    definition: NonZeroU32,
    sub_type: Option<u32>,
    targeted: bool,
) -> bool {
    mailbox.world_context.use_with
        && sub_type.unwrap_or(0) == 0
        && !(targeted && !mailbox.rune_use_selected && shortcut_rune(mailbox, definition))
}

#[cfg(bevy_shell)]
impl crate::play::PlayLink {
    /// Whether the server casts a spell when this item is used.
    pub fn is_rune(&self, definition: NonZeroU32) -> bool {
        shortcut_rune(&crate::play::mailbox::lock(&self.mailbox), definition)
    }
    pub fn carried_shortcut_items(&self) -> Vec<oteryn_session::ItemEntry> {
        carried_items(&crate::play::mailbox::lock(&self.mailbox))
    }
    /// The definition by which the server names an item of the reference.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bevy_item_definition(source_id: u32) -> Option<NonZeroU32> {
        PreferenceStore::item_definition_ref(source_id).and_then(NonZeroU32::new)
    }
}

/// A retained container is carried only when its handle or parent belongs to the inventory tree.
pub(in crate::play) fn carried_items(mailbox: &Mailbox) -> Vec<oteryn_session::ItemEntry> {
    mailbox
        .inventory
        .inventory
        .as_ref()
        .map(|inventory| carried_in(inventory, mailbox.containers.views.as_ref()))
        .unwrap_or_default()
}

/// The items of the inventory and of the open containers in it, not of a container on the ground.
pub(in crate::play) fn carried_in(
    inventory: &oteryn_session::CharacterInventory,
    views: Option<&oteryn_session::container_tree::ContainerViews>,
) -> Vec<oteryn_session::ItemEntry> {
    let mut items: Vec<_> = inventory
        .main_backpack
        .into_iter()
        .chain(inventory.entries.iter().copied())
        .chain(inventory.equipment.iter().map(|e| e.item))
        .collect();
    let mut handles: std::collections::BTreeSet<_> = items.iter().map(|item| item.handle).collect();
    if let Some(views) = views {
        let mut admitted = std::collections::BTreeSet::new();
        for _ in 0..views.views.len() {
            let before = admitted.len();
            for view in &views.views {
                if view.browse.is_none()
                    && !admitted.contains(&view.view_id)
                    && (handles.contains(&view.container_handle)
                        || view
                            .parent_handle
                            .is_some_and(|parent| handles.contains(&parent)))
                {
                    admitted.insert(view.view_id);
                    handles.insert(view.container_handle);
                    handles.extend(view.entries.iter().map(|item| item.handle));
                    items.extend_from_slice(&view.entries);
                }
            }
            if before == admitted.len() {
                break;
            }
        }
    }
    items.sort_by_key(|item| item.handle);
    items.dedup_by_key(|item| item.handle);
    items
}

pub(in crate::play) fn item_source(
    mailbox: &Mailbox,
    definition: NonZeroU32,
    sub_type: Option<u32>,
) -> Option<oteryn_session::ItemEntry> {
    matching_item(&carried_items(mailbox), definition, sub_type)
}

pub(super) fn matching_item(
    items: &[oteryn_session::ItemEntry],
    definition: NonZeroU32,
    sub_type: Option<u32>,
) -> Option<oteryn_session::ItemEntry> {
    items
        .iter()
        .copied()
        .filter(|item| {
            item.item_definition_ref == definition
                && sub_type.is_none_or(|value| item.sub_type == value)
        })
        .min_by_key(|item| (item.count, item.handle))
}
pub(in crate::play) fn item_target(
    mailbox: &Mailbox,
    mode: ItemUseMode,
) -> Option<oteryn_session::WorldSpatialEntity> {
    match mode {
        ItemUseMode::SelfActor => mailbox.bar_actions.own_actor,
        // The target the player sees marked, also while the server still answers the attack.
        ItemUseMode::Target => mailbox
            .battle
            .shown()
            .and_then(|combat| combat.target)
            .and_then(|target| {
                mailbox
                    .battle
                    .rows
                    .iter()
                    .find(|row| row.entity == target)
                    .copied()
            }),
        ItemUseMode::Use | ItemUseMode::Cursor | ItemUseMode::CursorPosition => None,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn editor_items(
    mailbox: &Mailbox,
) -> impl Iterator<Item = oteryn_session::ItemEntry> + '_ {
    let mut seen = std::collections::BTreeSet::new();
    carried_items(mailbox)
        .into_iter()
        .filter(move |item| seen.insert((item.item_definition_ref, item.sub_type)))
}
