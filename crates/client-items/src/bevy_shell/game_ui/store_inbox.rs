//! Remote Store Inbox claim actions and the character's custody summary.
#[cfg(test)]
mod tests;
use super::{
    super::{
        owner::{HostOwner, Phase},
        ui::Skins,
    },
    GameModal, item_facts,
    modal::ModalGuard,
};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::{InputFocus, tab_navigation::TabGroup},
    prelude::*,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ScrollArea},
};
use oteryn_client_runtime::cui3::store as wire;
use oteryn_client_ui::cyclopedia_character::{CyclopediaCharacterPanel, Intent};
use oteryn_client_ui::store::StorePanel;
use oteryn_client_ui_bevy as source;
#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    root: Option<Entity>,
    snapshot: Option<CyclopediaCharacterPanel>,
    store: Option<(StorePanel, u64)>,
    /// The names of the listed items that the server has told by now.
    names: item_facts::Names,
}
#[derive(Component, Clone, Copy)]
struct Control {
    generation: u64,
    revision: u64,
    kind: Kind,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Close,
    Refresh,
    Previous,
    Next,
    Claim(usize),
    FirstClaimPage,
    NextClaims,
    PlaceLamp,
}
pub fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project).chain());
}
fn perform(owner: &HostOwner, state: &State, control: Control) {
    if owner.phase != Phase::Playing
        || owner.input_locked()
        || control.generation != owner.generation()
        || control.revision != state.revision
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.cyclopedia_character_panel();
    if !panel.inbox_items.open {
        return;
    }
    if control.kind == Kind::Close {
        play.link.store_inbox_set_open(false);
        return;
    }
    if play.view.gameplay_input_blocked(&play.link) || panel.target.is_some() {
        return;
    }
    let store = play.link.store_panel();
    if let Some(intent) = match control.kind {
        Kind::Refresh => Some(Intent::Items),
        Kind::Previous => Some(Intent::ItemsPrevious),
        Kind::Next => Some(Intent::ItemsNext),
        _ => None,
    } {
        if control.kind == Kind::Refresh && store.selected {
            play.link.store_inbox_refresh();
        }
        if control.kind == Kind::Refresh {
            play.link.store_inbox_summary_request(intent, None);
        } else if let Some(displayed) = &state.snapshot {
            play.link
                .store_inbox_summary_request(intent, Some(displayed));
        }
        return;
    }
    if let Kind::Claim(index) = control.kind {
        if let Some((_, revision)) = &state.store {
            play.link.store_inbox_claim(*revision, index);
        }
        return;
    }
    if state.store.as_ref().map(|(displayed, _)| displayed) != Some(&store) {
        return;
    }
    if control.kind == Kind::FirstClaimPage {
        if store.inbox_page_cursor.is_some() && !store.pending {
            play.link.store_inbox_refresh();
        }
        return;
    }
    if control.kind == Kind::NextClaims {
        play.link.store_inbox_next_claim_page();
        return;
    }
    if control.kind == Kind::PlaceLamp {
        play.link.store_inbox_place_lamp();
    }
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    if guard.allows(event.entity)
        && let Ok(control) = controls.get(event.entity)
    {
        perform(&owner, &state, *control);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    let Some(root) = state.root else {
        events.clear();
        return;
    };
    if !guard.allows(root) {
        events.clear();
        return;
    }
    if events.read().any(|event| {
        event.key_code == KeyCode::Escape
            && event.state == bevy::input::ButtonState::Pressed
            && !event.repeat
    }) {
        perform(
            &owner,
            &state,
            Control {
                generation: state.generation,
                revision: state.revision,
                kind: Kind::Close,
            },
        );
    }
}
/// The delivered item: the Store names it by its Tibia number.
fn claim_definition(item: u16) -> Option<u32> {
    crate::play::PlayLink::key_definition(&format!("oteryn:item.tibia.i{item}"))
}
/// Every item the window lists.
fn definitions(panel: &CyclopediaCharacterPanel, store: &StorePanel) -> Vec<u32> {
    let claims = store.inbox.entries.iter();
    let rows = panel.inbox_items.page.iter().flat_map(|page| &page.rows);
    claims
        .filter_map(|entry| claim_definition(entry.item_id))
        .chain(
            rows.filter(|row| row.quantities[3] > 0)
                .filter_map(|row| crate::play::PlayLink::key_definition(&row.definition)),
        )
        .collect()
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    parents: Query<&ChildOf>,
) {
    let panel = owner
        .play
        .as_ref()
        .filter(|_| owner.phase == Phase::Playing)
        .map(|play| play.link.cyclopedia_character_panel())
        .filter(|p| p.inbox_items.open);
    let store = owner
        .play
        .as_ref()
        .filter(|_| panel.is_some())
        .map(|play| play.link.store_inbox_snapshot());
    let names = match (&owner.play, &panel, &store) {
        (Some(play), Some(panel), Some((store, _))) => {
            play.link.item_names(&definitions(panel, store))
        }
        _ => item_facts::Names::default(),
    };
    if panel == state.snapshot
        && store == state.store
        && names == state.names
        && state.generation == owner.generation()
    {
        return;
    }
    if let Some(root) = state.root.take() {
        let mut ancestor = focus.get();
        while let Some(entity) = ancestor {
            if entity == root {
                focus.clear();
                break;
            }
            ancestor = parents.get(entity).ok().map(ChildOf::parent);
        }
        commands.entity(root).despawn();
    }
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.snapshot = panel;
    state.store = store;
    state.names = names;
    let (Some(panel), Some((store, _))) = (&state.snapshot, &state.store) else {
        return;
    };
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("store_inbox"),
            GlobalZIndex(175),
            TabGroup {
                order: 4,
                modal: true,
            },
            sheet::styled(
                "store_inbox.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            ScrollArea,
            super::dialog::RememberScroll("store_inbox", 0),
            sheet::styled(
                "store_inbox.panel",
                crate::bevy_shell::ui::window_layout::window(
                    "store_inbox",
                    Node {
                        max_width: percent(96.),
                        max_height: percent(92.),
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                )
                .1,
            ),
        ))
        .id();
    commands.entity(root).add_child(window);
    source::dialog_caption(
        &mut commands,
        window,
        caption("Store Inbox", "Skrzynka sklepu"),
        skins.font.clone(),
    );
    let mut lines = vec![
        caption(
            "Character inbox summary — includes Store and other deliveries.",
            "Przesyłki postaci: ze sklepu i pozostałe.",
        )
        .to_string(),
    ];
    if store.selected
        && matches!(
            store.pending_action,
            wire::COMMAND_TYPE_STORE_INBOX_CLAIM
                | oteryn_client_runtime::world_interaction::world_object::COMMAND_TYPE_USE_INTENT
        )
        && let Some(feedback) = &store.feedback
    {
        lines.push(feedback.clone());
    }
    if store.inbox.claims_require_channel && !store.inbox.entries.is_empty() {
        lines.push(
            caption(
                "Return to the Channel to claim Store items into your backpack.",
                "Wróć na kanał gry, aby odebrać przedmioty ze sklepu do plecaka.",
            )
            .into(),
        );
    }
    let busy = panel.inbox_items.pending_offset.is_some();
    let disabled = !panel.selected || panel.target.is_some();
    if !panel.selected {
        lines.push(
            caption(
                "Inbox summary is unavailable in this session.",
                "Lista przesyłek jest niedostępna w tej sesji.",
            )
            .into(),
        );
    } else if panel.target.is_some() {
        lines.push(
            caption(
                "Close the other character's profile before refreshing your inbox.",
                "Zamknij profil innej postaci, aby odświeżyć swoją skrzynkę.",
            )
            .into(),
        );
    } else {
        // The list that is already shown stays where it is.
        if busy && panel.inbox_items.page.is_none() {
            lines.push(caption("Waiting for the server…", "Oczekiwanie na serwer…").into());
        }
        if let Some(feedback) = panel.inbox_items.refusal_message() {
            lines.push(
                match feedback {
                    "The server refused or returned an invalid item summary" => caption(
                        "The server refused or returned an invalid item summary",
                        "Serwer nie pokazał listy przesyłek",
                    ),
                    _ => feedback,
                }
                .into(),
            );
        }
        if let Some(page) = &panel.inbox_items.page {
            lines.push(format!(
                "{} {}–{} {} {} {}",
                caption("Summary entries", "Pozycje"),
                if page.total == 0 { 0 } else { page.offset + 1 },
                usize::from(page.offset) + page.rows.len(),
                caption("of", "z"),
                page.total,
                caption("(all locations)", "(wszystkie miejsca)")
            ));
            let mut found = false;
            for row in &page.rows {
                if row.quantities[3] > 0 {
                    lines.push(format!(
                        "{} × {}",
                        item_facts::key_name(&state.names, &row.definition),
                        row.quantities[3]
                    ));
                    found = true;
                }
            }
            if !found {
                lines.push(
                    caption(
                        "No inbox items on this summary page.",
                        "Na tej stronie nie ma przesyłek.",
                    )
                    .into(),
                );
            }
        }
    }
    for line in lines {
        let text = commands
            .spawn(source::text(line, source::font(skins.font.clone(), false)))
            .id();
        commands.entity(window).add_child(text);
    }
    let previous = panel
        .inbox_items
        .page
        .as_ref()
        .is_some_and(|p| p.offset > 0);
    let next = panel
        .inbox_items
        .page
        .as_ref()
        .is_some_and(|p| usize::from(p.offset) + p.rows.len() < usize::from(p.total));
    let store_disabled = !store.selected || store.pending || panel.target.is_some();
    let mut buttons = Vec::new();
    for (index, entry) in store.inbox.entries.iter().enumerate() {
        let title = store.browser.page.as_ref().and_then(|page| {
            page.products.iter().find(|product| {
                product.artwork.kind == 1 && product.artwork.looks[0] == u32::from(entry.item_id)
            })
        });
        let told = claim_definition(entry.item_id).and_then(|item| state.names.get(&item));
        let name = title.map(|product| product.offer.title.as_str());
        let label = match name.or(told.map(String::as_str)) {
            Some(name) => format!("{} {name}", caption("Claim", "Odbierz:")),
            None => format!(
                "{} {}",
                caption("Claim item", "Odbierz przedmiot"),
                entry.item_id
            ),
        };
        buttons.push((
            Kind::Claim(index),
            label,
            store_disabled || store.inbox.claims_require_channel,
        ));
    }
    if store.inbox.lamp_definition.is_some() {
        buttons.push((
            Kind::PlaceLamp,
            caption("Place Hireling", "Postaw najemnika").into(),
            store_disabled,
        ));
    }
    if store.inbox_page_cursor.is_some() {
        buttons.push((
            Kind::FirstClaimPage,
            caption("First claim page", "Pierwsza strona odbioru").into(),
            store_disabled,
        ));
    }
    if store.inbox.next.is_some() {
        buttons.push((
            Kind::NextClaims,
            caption("Next claim page", "Następna strona odbioru").into(),
            store_disabled,
        ));
    }
    buttons.extend([
        (
            Kind::Refresh,
            caption("Refresh", "Odśwież").into(),
            disabled && store_disabled,
        ),
        (
            Kind::Previous,
            caption("Previous summary page", "Poprzednia strona listy").into(),
            disabled || !previous,
        ),
        (
            Kind::Next,
            caption("Next summary page", "Następna strona listy").into(),
            disabled || !next,
        ),
        (Kind::Close, caption("Close", "Zamknij").into(), false),
    ]);
    for (kind, label, disabled) in buttons {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 220.),
                Control {
                    generation: state.generation,
                    revision: state.revision,
                    kind,
                },
            ))
            .observe(activate)
            .id();
        if disabled {
            commands.entity(button).try_insert(InteractionDisabled);
        }
        let label = commands
            .spawn(source::button_caption(label, skins.font.clone()))
            .id();
        commands.entity(button).add_child(label);
        commands.entity(window).add_child(button);
    }
    state.root = Some(root);
}
