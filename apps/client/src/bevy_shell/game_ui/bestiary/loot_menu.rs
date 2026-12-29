//! A click on an item of a creature's loot, as `onAddLootClick` of `bestiary.lua`: the menu adds it
//! to the Loot List in use or takes it out.
use super::{super::hud_panes::context_menu, *};
use crate::bevy_shell::gameplay_dialogs::{
    item_rows::{loot_listing, toggle_loot},
    popup::{Item, context_caption as caption},
};
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use oteryn_client_ui_bevy as source;
use quick_loot::QuickLootFilterMode;
use std::num::NonZeroU32;

/// The definition of the item on this line of the loot.
#[derive(Component, Clone, Copy)]
pub(super) struct LootItem {
    generation: u64,
    pub(super) definition: u32,
}

/// Shows the loot line of an item that the Loot List can hold.
pub(super) fn line(
    commands: &mut Commands,
    skin: &Skins,
    body: Entity,
    (generation, definition): (u64, NonZeroU32),
    label: &str,
) {
    let item = LootItem {
        generation,
        definition: definition.get(),
    };
    let line = commands
        .spawn((
            item,
            ContentMenu,
            source::text(label, source::font(skin.font.clone(), false)),
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ))
        .observe(open)
        .id();
    commands.entity(body).add_child(line);
}

#[derive(Component, Clone, Copy)]
struct Choice(LootItem, (QuickLootFilterMode, bool));

fn open(
    mut event: On<PointerClick>,
    drops: Query<&LootItem>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let Ok(drop) = drops.get(event.entity) else {
        return;
    };
    if event.button == PointerButton::Middle
        || !guard.allows(event.entity)
        || owner.modal_active()
        || drop.generation != owner.generation()
    {
        return;
    }
    let Some(play) = &owner.play else { return };
    let Some(listing) = loot_listing(&play.link, drop.definition) else {
        return;
    };
    event.propagate(false);
    let label = if listing.1 {
        caption("Remove from Loot List", "Usuń z listy łupów")
    } else {
        caption("Add to Loot List", "Dodaj do listy łupów")
    };
    let rows = vec![(Item::entry(label), Some(Choice(*drop, listing)))];
    let place = (event.pointer.location().position, scale.as_deref());
    context_menu::open_with(&mut commands, &skins, place, rows, choose);
}

fn choose(event: On<Activate>, choices: Query<&Choice>, owner: NonSend<HostOwner>) {
    let Ok(Choice(drop, listing)) = choices.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    if drop.generation == owner.generation() && !play.view.gameplay_input_blocked(&play.link) {
        toggle_loot(&play.link, drop.definition, *listing);
    }
}
