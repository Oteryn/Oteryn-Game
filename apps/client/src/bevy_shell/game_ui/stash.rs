//! Supply stash over the retained panel and its existing command owner.
mod supply_filter;
#[cfg(test)]
mod tests;
mod widgets;

mod prices;

use super::{
    super::{owner::HostOwner, ui::Skins},
    GameModal,
    modal::ModalGuard,
};
use bevy::picking::{events::PointerClick, pointer::PointerButton};
use bevy::{input_focus::InputFocus, prelude::*, text::EditableText, ui_widgets::Activate};
use oteryn_client_ui::stash::{
    ContainerStow, Intent, StashPanel, stash::StashRowAction, visible_rows, visible_withdraw,
};
use oteryn_client_ui_bevy as source;
use oteryn_session::container_batch::Request as ContainerRequest;
use supply_filter::{SupplyFilter, SupplyMenu, SupplySelection};
#[derive(Component)]
struct Quantity;
#[derive(Component)]
struct Row([u8; 16]);
#[derive(Component, Clone, Copy)]
enum Field {
    Search,
    Category,
    Trader,
}
type StashFields = Or<(With<Field>, With<Quantity>)>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Close,
    Filter,
    SupplyMenu,
    Supply(SupplySelection),
    ManageContainers,
    Sort,
    Reverse,
    Previous,
    Next,
    Refresh,
    Row(usize),
    RowAction([u8; 16], StashRowAction),
    Stow(usize),
    StowAmount,
    StowMatching,
    StowContents,
    StowStack,
    PreviewContainer,
    ConfirmContainer,
    CancelContainer,
    Confirm,
    Cancel,
    Market,
}
#[derive(Component)]
struct Control {
    generation: u64,
    revision: u64,
    kind: Kind,
}
#[derive(Clone, Copy)]
enum AmountTarget {
    Withdraw(usize),
    Stow(oteryn_client_runtime::stash::ItemHandle),
}
struct Amount {
    target: AmountTarget,
    value: u32,
    max: u32,
}
#[derive(Resource, Default)]
struct State {
    generation: u64,
    revision: u64,
    panel: Option<StashPanel>,
    root: Option<Entity>,
    amount: Option<Amount>,
    dirty: bool,
    filter: Option<(Entity, Kind)>,
    confirm: Option<Entity>,
    market_available: bool,
    row_menu: Option<[u8; 16]>,
    carried_menu: Option<(usize, bool)>,
    loot_available: bool,
    /// The container whose preview this window asked for with the stow prompt off.
    auto_confirm: Option<std::num::NonZeroU64>,
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(Update, (keyboard, project, prices::hover).chain())
        .add_systems(
            PostUpdate,
            (finish_filter, finish_confirm).after(bevy::text::EditableTextSystems),
        );
}
fn valid(owner: &HostOwner, state: &State) -> bool {
    !owner.modal_active()
        && owner.generation() == state.generation
        && owner.play.as_ref().is_some_and(|play| {
            !play.view.gameplay_input_blocked(&play.link)
                && state.panel.as_ref() == Some(&play.link.stash_panel())
        })
}
fn perform(owner: &HostOwner, state: &mut State, kind: Kind) {
    if matches!(kind, Kind::Previous | Kind::Next) {
        if state.amount.is_none()
            && !owner.modal_active()
            && owner.generation() == state.generation
            && let (Some(play), Some(displayed)) = (&owner.play, &state.panel)
            && !play.view.gameplay_input_blocked(&play.link)
            && !matches!(displayed.container_stow, ContainerStow::Quoted { .. })
        {
            let intent = if kind == Kind::Next {
                Intent::Next
            } else {
                Intent::Previous
            };
            play.link.stash_page(displayed, intent);
        }
        return;
    }
    if !valid(owner, state) {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if let Some(panel) = &state.panel
        && let ContainerStow::Quoted { id, .. } = panel.container_stow
    {
        match kind {
            Kind::ConfirmContainer => play
                .link
                .stash_container_request(panel, ContainerRequest::Confirm { preview: id }),
            Kind::CancelContainer | Kind::Close => play.link.stash_container_cancel(panel),
            _ => return,
        }
        return;
    }
    match kind {
        Kind::ManageContainers if state.amount.is_none() => {
            if !play.link.quick_loot_panel().selected {
                return;
            }
            play.link.stash_close();
            play.link.discovery_open(98);
        }
        Kind::Market if state.amount.is_none() && play.link.market_available() => {
            play.link.market_set_open(true);
        }
        Kind::Close => {
            play.link.stash_close();
            state.amount = None;
        }
        Kind::RowAction(row, action) if state.row_menu == Some(row) && state.amount.is_none() => {
            if let Some(panel) = &state.panel {
                play.link.stash_row_action(
                    panel,
                    oteryn_client_ui::stash::stash::StashRowIntent { row, action },
                );
            }
            state.row_menu = None;
            state.dirty = true;
        }
        Kind::Row(row) => {
            state.row_menu = None;
            state.carried_menu = None;
            if state.amount.is_some() {
                return;
            }
            let Some(panel) = &state.panel else {
                return;
            };
            if panel.pending || !panel.selected {
                return;
            }
            if let Some(index) = visible_rows(panel).get(row)
                && let Some(item) = panel.rows.get(*index).filter(|item| item.quantity > 0)
            {
                state.amount = Some(Amount {
                    target: AmountTarget::Withdraw(row),
                    value: 1,
                    max: item.withdraw_maximum(),
                });
                state.dirty = true;
            }
        }
        Kind::Cancel => {
            state.carried_menu = None;
            state.amount = None;
            state.confirm = None;
            state.dirty = true;
        }
        Kind::Confirm => {
            if let Some(amount) = state.amount.take()
                && let Some(panel) = &state.panel
            {
                let intent = match amount.target {
                    AmountTarget::Withdraw(row) => visible_withdraw(panel, row, amount.value),
                    AmountTarget::Stow(handle) => Some(Intent::StowQuantity {
                        handle,
                        amount: amount.value,
                    }),
                };
                let stackable = match amount.target {
                    AmountTarget::Stow(handle) => panel
                        .carried
                        .iter()
                        .find(|item| item.handle == handle)
                        .and_then(|item| play.view.scene().stackable_flag(item.appearance_id)),
                    AmountTarget::Withdraw(_) => None,
                };
                if let Some(intent) = intent {
                    play.link.stash_stow_bound(panel, intent, stackable);
                }
                state.dirty = true;
            }
        }
        Kind::Stow(row) if state.amount.is_none() => {
            let Some(panel) = state
                .panel
                .as_ref()
                .filter(|panel| panel.selected && !panel.pending)
            else {
                return;
            };
            let Some(item) = panel.carried.get(row) else {
                return;
            };
            let container = panel.backpack == Some(item.handle)
                || play.view.scene().container_flag(item.appearance_id) == Some(true)
                || play
                    .link
                    .container_panel()
                    .views
                    .as_ref()
                    .is_some_and(|views| {
                        views.views.iter().any(|view| {
                            view.browse.is_none() && view.container_handle == item.handle
                        })
                    });
            if panel.actions_selected || (panel.container_selected && container) {
                state.row_menu = None;
                state.carried_menu =
                    (state.carried_menu != Some((row, container))).then_some((row, container));
                state.dirty = true;
            } else {
                let stackable = play.view.scene().stackable_flag(item.appearance_id);
                play.link
                    .stash_stow_bound(panel, Intent::Stow(item.handle), stackable);
            }
        }
        Kind::StowAmount | Kind::StowMatching | Kind::StowContents | Kind::StowStack
            if state.amount.is_none() =>
        {
            let Some((row, container)) = state.carried_menu else {
                return;
            };
            let Some(panel) = state.panel.as_ref().filter(|panel| panel.actions_selected) else {
                return;
            };
            let Some(item) = panel.carried.get(row) else {
                return;
            };
            let handle = item.handle;
            let stackable = play.view.scene().stackable_flag(item.appearance_id);
            match kind {
                Kind::StowAmount if !container => {
                    state.amount = Some(Amount {
                        target: AmountTarget::Stow(handle),
                        value: 1,
                        max: item.count.get().min(100),
                    });
                }
                Kind::StowMatching if !container => {
                    play.link
                        .stash_stow_bound(panel, Intent::StowMatching(handle), stackable);
                }
                // The prompt option needs the server's quote, so ask for it first.
                Kind::StowContents
                    if container
                        && panel.container_selected
                        && owner.settings.preferences.gameplay.confirm_stow_container =>
                {
                    play.link.stash_container_request(
                        panel,
                        ContainerRequest::Preview {
                            source: handle,
                            recursive: true,
                        },
                    );
                }
                Kind::StowContents if container => {
                    play.link
                        .stash_request_bound(panel, Intent::StowContents(handle));
                }
                Kind::StowStack if !container => {
                    play.link
                        .stash_stow_bound(panel, Intent::Stow(handle), stackable);
                }
                _ => return,
            }
            state.carried_menu = None;
            state.dirty = true;
        }
        Kind::PreviewContainer if state.amount.is_none() => {
            if let Some((row, true)) = state.carried_menu
                && let Some(panel) = &state.panel
                && let Some(item) = panel.carried.get(row)
            {
                let source = item.handle;
                play.link.stash_container_request(
                    panel,
                    ContainerRequest::Preview {
                        source,
                        recursive: true,
                    },
                );
                let asked = ContainerStow::Previewing {
                    source,
                    show_quote: true,
                };
                if !owner.settings.preferences.gameplay.confirm_stow_container
                    && play.link.stash_panel().container_stow == asked
                {
                    state.auto_confirm = Some(source);
                }
            }
            state.carried_menu = None;
            state.dirty = true;
        }
        Kind::Reverse if state.amount.is_none() => play.link.stash_reverse(),
        Kind::Sort if state.amount.is_none() => play.link.stash_sort(),
        Kind::Refresh if state.amount.is_none() => play.link.stash_request(Intent::Refresh),
        _ => {
            return;
        }
    }
    state.filter = None;
}
fn open_row_menu(
    mut event: On<PointerClick>,
    rows: Query<(&Row, &Control)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    if event.button != PointerButton::Secondary || !guard.allows(event.entity) {
        return;
    }
    let Ok((row, control)) = rows.get(event.entity) else {
        return;
    };
    if control.generation != state.generation
        || control.revision != state.revision
        || state.amount.is_some()
        || !valid(&owner, &state)
        || !state.panel.as_ref().is_some_and(|panel| {
            panel.selected
                && panel.actions_selected
                && !panel.pending
                && panel
                    .rows
                    .iter()
                    .any(|item| item.handle == row.0 && !item.migration_required)
        })
    {
        return;
    }
    event.propagate(false);
    state.carried_menu = None;
    state.row_menu = (state.row_menu != Some(row.0)).then_some(row.0);
    state.dirty = true;
}

fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    mut ui: ParamSet<(ModalGuard, Query<&mut Node, With<SupplyMenu>>)>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if !ui.p0().allows(event.entity)
        || control.generation != state.generation
        || control.revision != state.revision
    {
        return;
    }
    if matches!(
        control.kind,
        Kind::Filter | Kind::Supply(_) | Kind::SupplyMenu
    ) {
        if state.amount.is_some() || !valid(&owner, &state) {
            return;
        }
        if control.kind == Kind::SupplyMenu {
            if let Ok(mut node) = ui.p1().single_mut() {
                node.display = if node.display == Display::None {
                    Display::Flex
                } else {
                    Display::None
                };
            }
        } else {
            state.filter = Some((event.entity, control.kind));
        }
    } else if control.kind == Kind::Confirm {
        state.confirm = Some(event.entity);
    } else {
        perform(&owner, &mut state, control.kind);
    }
}
fn finish_filter(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<(&Field, &EditableText)>,
    guard: ModalGuard,
) {
    let Some((entity, kind)) = state.filter else {
        return;
    };
    if !guard.allows(entity) || !valid(&owner, &state) {
        state.filter = None;
        return;
    }
    if fields.iter().any(|(_, text)| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    }) {
        return;
    }
    let (mut search, mut category, mut trader) = (String::new(), String::new(), String::new());
    for (field, text) in &fields {
        let value = text.value().to_string();
        match field {
            Field::Search => search = value,
            Field::Category => category = value,
            Field::Trader => trader = value,
        }
    }
    state.filter = None;
    if let Some(play) = &owner.play {
        let mut supply = SupplyFilter::parse(&play.link.stash_panel().category);
        if !category.is_empty() || supply.special_label().is_none() {
            supply.category = category;
        }
        if let Kind::Supply(selection) = kind {
            supply.select(selection);
        }
        play.link.stash_filter(search, supply.encode(), trader);
    }
}
fn keyboard(
    mut events: MessageReader<bevy::input::keyboard::KeyboardInput>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut fields: Query<&mut EditableText, With<Quantity>>,
) {
    let Some(root) = state.root else {
        events.clear();
        return;
    };
    if !guard.allows(root) {
        events.clear();
        return;
    }
    // Read the typed value once, then accumulate every key event in this frame.
    if let Ok(text) = fields.single()
        && let Ok(value) = text.value().to_string().trim().parse::<u32>()
        && let Some(amount) = &mut state.amount
    {
        amount.value = value.clamp(1, amount.max);
    }
    for event in events
        .read()
        .filter(|event| event.state == bevy::input::ButtonState::Pressed)
    {
        if !valid(&owner, &state) {
            continue;
        }
        if state.amount.is_some() {
            match event.key_code {
                KeyCode::Enter if !event.repeat => {
                    state.confirm = Some(root);
                    break;
                }
                KeyCode::Escape if !event.repeat => {
                    perform(&owner, &mut state, Kind::Cancel);
                    break;
                }
                key => {
                    if matches!(
                        key,
                        KeyCode::ArrowLeft
                            | KeyCode::ArrowRight
                            | KeyCode::ArrowUp
                            | KeyCode::ArrowDown
                            | KeyCode::PageUp
                            | KeyCode::PageDown
                    ) {
                        amount_key(&mut state, key);
                        if let Some(amount) = &state.amount
                            && let Ok(mut text) = fields.single_mut()
                        {
                            text.editor_mut().set_text(&amount.value.to_string());
                        }
                    }
                }
            }
        } else if event.key_code == KeyCode::Escape && !event.repeat {
            let menu_open = state.row_menu.take().is_some() | state.carried_menu.take().is_some();
            if menu_open {
                state.dirty = true;
            } else {
                perform(&owner, &mut state, Kind::Close);
            }
        }
    }
}
fn amount_key(state: &mut State, key: KeyCode) {
    let Some(amount) = &mut state.amount else {
        return;
    };
    amount.value = match key {
        KeyCode::ArrowRight => amount.value.saturating_add(1).min(amount.max),
        KeyCode::ArrowLeft => amount.value.saturating_sub(1).max(1),
        KeyCode::ArrowUp => amount.value.saturating_add(10).min(amount.max),
        KeyCode::ArrowDown => amount.value.saturating_sub(10).max(1),
        KeyCode::PageUp => amount.max,
        KeyCode::PageDown => 1,
        _ => return,
    };
}
/// With the stow prompt off, confirms the quote for the preview this window or an item menu
/// asked for. Any other state, a closed window or a new session drops the request.
fn auto_confirm(owner: &HostOwner, state: &mut State, panel: &mut Option<StashPanel>) {
    // An item menu asks without this window; the option counts when its preview first shows.
    if let Some(ContainerStow::Previewing {
        source,
        show_quote: true,
    }) = panel.as_ref().map(|panel| panel.container_stow)
        && state.auto_confirm.is_none()
        && state.generation == owner.generation()
        && !owner.settings.preferences.gameplay.confirm_stow_container
        && state.panel.as_ref().map(|shown| shown.container_stow)
            != panel.as_ref().map(|panel| panel.container_stow)
    {
        state.auto_confirm = Some(source);
    }
    let Some(source) = state.auto_confirm else {
        return;
    };
    let stow = panel.as_ref().map(|panel| panel.container_stow);
    match (stow, &owner.play) {
        (
            Some(ContainerStow::Previewing {
                source: previewed,
                show_quote: true,
            }),
            Some(_),
        ) if previewed == source && state.generation == owner.generation() => {}
        (Some(ContainerStow::Quoted { id, .. }), Some(play))
            if state.generation == owner.generation()
                && !owner.settings.preferences.gameplay.confirm_stow_container =>
        {
            if !owner.modal_active()
                && !play.view.gameplay_input_blocked(&play.link)
                && let Some(quoted) = panel.as_ref()
            {
                play.link
                    .stash_container_request(quoted, ContainerRequest::Confirm { preview: id });
                *panel = Some(play.link.stash_panel());
            }
        }
        _ => state.auto_confirm = None,
    }
}
/// Whether the amount dialog or a row menu still describes what it was opened on.
fn steady(old: &StashPanel, new: &StashPanel) -> bool {
    old.pending == new.pending
        && old.selected == new.selected
        && old.open == new.open
        && old.actions_selected == new.actions_selected
        && old.container_stow == new.container_stow
        && old.feedback == new.feedback
}
fn same_amount_item(old: &StashPanel, new: &StashPanel, target: AmountTarget) -> bool {
    match target {
        AmountTarget::Withdraw(row) => {
            let shown = |panel: &StashPanel| {
                let index = *visible_rows(panel).get(row)?;
                panel.rows.get(index).cloned()
            };
            shown(old).is_some_and(|item| shown(new) == Some(item))
        }
        AmountTarget::Stow(handle) => {
            let carried = |panel: &StashPanel| {
                panel
                    .carried
                    .iter()
                    .find(|item| item.handle == handle)
                    .copied()
            };
            carried(old).is_some_and(|item| carried(new) == Some(item))
        }
    }
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(), StashFields>,
) {
    if !owner.modal_active()
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.stash_open_row_market();
    }
    let mut panel = owner
        .play
        .as_ref()
        .map(|play| play.link.stash_panel())
        .filter(|panel| panel.open);
    if let (Some(panel), Some(play)) = (&panel, &owner.play) {
        play.link.stash_container_refresh(panel);
    }
    auto_confirm(&owner, &mut state, &mut panel);
    let market_available = panel.is_some()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.market_available());
    let same_session = state.generation == owner.generation();
    let changed = !same_session || panel != state.panel;
    let loot_available = panel.is_some()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.quick_loot_panel().selected);
    state.dirty |=
        state.market_available != market_available || state.loot_available != loot_available;
    state.loot_available = loot_available;
    state.market_available = market_available;
    if !changed && !state.dirty {
        return;
    }
    if changed {
        let previous = state.panel.take();
        let kept = previous
            .as_ref()
            .zip(panel.as_ref())
            .filter(|(old, new)| same_session && steady(old, new));
        state.amount = state.amount.take().filter(|amount| {
            kept.is_some_and(|(old, new)| same_amount_item(old, new, amount.target))
        });
        state.row_menu = state.row_menu.filter(|handle| {
            kept.is_some_and(|(old, new)| {
                let row = |panel: &StashPanel| {
                    panel.rows.iter().find(|row| row.handle == *handle).cloned()
                };
                row(old).is_some_and(|item| row(new) == Some(item))
            })
        });
        state.carried_menu = state.carried_menu.filter(|(index, _)| {
            kept.is_some_and(|(old, new)| {
                old.carried
                    .get(*index)
                    .is_some_and(|item| new.carried.get(*index) == Some(item))
            })
        });
        state.filter = None;
        // The amount dialog shows nothing else, so keep its editor and focus.
        if state.amount.is_some() && !state.dirty {
            state.panel = panel;
            return;
        }
        state.confirm = None;
    }
    if let Some(root) = state.root.take() {
        if focus.get().is_some_and(|entity| fields.contains(entity)) {
            focus.clear();
        }
        commands.entity(root).despawn();
    }
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.panel = panel;
    state.dirty = false;
    if let Some(panel) = &state.panel {
        state.root = Some(widgets::build(
            &mut commands,
            &skins,
            &state,
            panel,
            &mut focus,
        ));
    }
}

fn finish_confirm(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<&EditableText, With<Quantity>>,
    guard: ModalGuard,
) {
    let Some(entity) = state.confirm else {
        return;
    };
    if !guard.allows(entity) || !valid(&owner, &state) {
        state.confirm = None;
        return;
    }
    let Ok(text) = fields.single() else {
        state.confirm = None;
        return;
    };
    if text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        return;
    }
    let Ok(value) = text.value().to_string().trim().parse::<u32>() else {
        state.confirm = None;
        return;
    };
    if let Some(amount) = &mut state.amount {
        amount.value = value.clamp(1, amount.max);
    }
    state.confirm = None;
    perform(&owner, &mut state, Kind::Confirm);
}
