//! Supply stash over the retained panel and its existing command owner.
pub mod amount;
pub mod filters;
pub mod menu;
pub mod supply_filter;
pub mod widgets;

pub mod prices;
pub mod read_on;

use super::{
    super::{owner::HostOwner, pending_text, ui::Skins},
    GameModal,
    dialog::{Controls, hold},
    item_facts,
    modal::ModalGuard,
    shared::says_waiting,
};
use bevy::{
    input_focus::InputFocus, prelude::*, text::EditableText, ui::Pressed, ui_widgets::Activate,
};
use filters::Combo;
use oteryn_client_ui::stash::{
    ContainerStow, Intent, StashPanel, stash::StashRowAction, visible_rows, visible_withdraw,
};
use oteryn_client_ui_bevy as source;
use oteryn_session::container_batch::Request as ContainerRequest;
use supply_filter::{SupplyFilter, SupplySelection};
#[derive(Component)]
pub struct Quantity;
#[derive(Component)]
pub struct Row(pub [u8; 16]);
#[derive(Component)]
pub struct Search;
type StashFields = Or<(With<Search>, With<Quantity>)>;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Close,
    Search,
    Supply(SupplySelection),
    Menu(Combo),
    Pick(Combo, usize),
    ManageContainers,
    Refresh,
    Row(usize),
    /// A choice of the menu of the row with this handle.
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
pub struct Control {
    generation: u64,
    pub revision: u64,
    pub kind: Kind,
}
#[derive(Clone, Copy)]
pub enum AmountTarget {
    Withdraw(usize),
    Stow(oteryn_client_runtime::stash::ItemHandle),
}
pub struct Amount {
    pub target: AmountTarget,
    pub value: u32,
    max: u32,
}
#[derive(Resource, Default)]
pub struct State {
    generation: u64,
    pub revision: u64,
    pub panel: Option<StashPanel>,
    /// The part of `panel` that the window shows.
    drawn: Option<StashPanel>,
    pub root: Option<Entity>,
    /// The frame in `root`. Both stay while the window is open.
    frame: Option<Entity>,
    pub amount: Option<Amount>,
    dirty: bool,
    pub filter: Option<Kind>,
    /// The selector whose list is open.
    pub selector: Option<Combo>,
    names: item_facts::Names,
    /// The names of the listed items that the server has told by now.
    pub asked: item_facts::Names,
    confirm: Option<Entity>,
    market_available: bool,
    carried_menu: Option<(usize, bool)>,
    loot_available: bool,
    /// The container whose contents wait for the player's confirmation without a server quote.
    contents: Option<oteryn_client_runtime::stash::ItemHandle>,
}
pub fn install(app: &mut App) {
    amount::install(app);
    app.init_resource::<State>()
        .add_message::<bevy::input::keyboard::KeyboardInput>()
        .add_systems(
            Update,
            (keyboard, project, wait, read_on::read_on, prices::hover).chain(),
        )
        .add_systems(
            PostUpdate,
            ((filters::search, filters::finish).chain(), finish_confirm)
                .after(bevy::text::EditableTextSystems),
        );
}
/// Every item the window lists: the carried ones, then those of the stash.
fn definitions(panel: &StashPanel) -> Vec<u32> {
    let carried = panel
        .carried
        .iter()
        .map(|item| item.item_definition_ref.get());
    let stored = panel
        .rows
        .iter()
        .filter_map(|row| crate::play::PlayLink::key_definition(&row.definition_key));
    carried.chain(stored).collect()
}
fn valid(owner: &HostOwner, state: &State) -> bool {
    !owner.input_locked()
        && owner.generation() == state.generation
        && owner.play.as_ref().is_some_and(|play| {
            !play.view.gameplay_input_blocked(&play.link)
                && state.panel.as_ref() == Some(&play.link.stash_panel())
        })
}
fn perform(owner: &HostOwner, state: &mut State, kind: Kind) {
    // Close may stand on a list that an answer replaced while the button was held.
    if !valid(owner, state)
        && !(kind == Kind::Close
            && state.contents.is_none()
            && !owner.input_locked()
            && owner.generation() == state.generation
            && owner
                .play
                .as_ref()
                .is_some_and(|play| !play.view.gameplay_input_blocked(&play.link)))
    {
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
    if let Some(handle) = state.contents {
        if matches!(kind, Kind::ConfirmContainer | Kind::CancelContainer) {
            state.contents = None;
            state.dirty = true;
            if kind == Kind::ConfirmContainer
                && let Some(panel) = &state.panel
            {
                play.link
                    .stash_request_bound(panel, Intent::StowContents(handle));
            }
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
        Kind::RowAction(row, action) if state.amount.is_none() => {
            if let Some(panel) = &state.panel {
                play.link.stash_row_action(
                    panel,
                    oteryn_client_ui::stash::stash::StashRowIntent { row, action },
                );
            }
            state.dirty |= state.carried_menu.take().is_some();
        }
        Kind::Row(row) => {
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
                && let Some(item) = panel
                    .rows
                    .get(*index)
                    .filter(|item| item.quantity > 0 && !item.migration_required)
            {
                state.amount = Some(Amount {
                    target: AmountTarget::Withdraw(row),
                    // The window starts at everything, as the reference client's.
                    value: item.withdraw_maximum(),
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
                        value: item.count.get().min(100),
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
                // Without previews this window asks by itself.
                Kind::StowContents
                    if container && owner.settings.preferences.gameplay.confirm_stow_container =>
                {
                    state.contents = Some(handle);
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
                play.link.stash_container_preview(
                    panel,
                    item.handle,
                    owner.settings.preferences.gameplay.confirm_stow_container,
                );
            }
            state.carried_menu = None;
            state.dirty = true;
        }
        Kind::Pick(Combo::Order, index) if state.amount.is_none() => {
            if let Some((sort, reverse)) = filters::order(index) {
                play.link.stash_order(sort, reverse);
            }
            state.selector = None;
            state.dirty = true;
        }
        Kind::Menu(combo) if state.amount.is_none() => {
            state.selector = (state.selector != Some(combo)).then_some(combo);
            state.dirty = true;
        }
        Kind::Refresh if state.amount.is_none() => play.link.stash_request(Intent::Refresh),
        _ => {
            return;
        }
    }
    state.filter = None;
}
fn activate(
    event: On<Activate>,
    controls: Query<&Control>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut state: ResMut<State>,
) {
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    // Ctrl and a click on a row open its menu.
    if matches!(control.kind, Kind::Row(_)) && menu::ctrl(keys.as_deref()) {
        return;
    }
    if !guard.allows(event.entity)
        || control.generation != state.generation
        || control.revision != state.revision
    {
        return;
    }
    match control.kind {
        Kind::Supply(_) | Kind::Pick(Combo::Category | Combo::Trader, _) => {
            if state.amount.is_none() && valid(&owner, &state) {
                state.selector = None;
                state.filter = Some(control.kind);
            }
        }
        Kind::Confirm => state.confirm = Some(event.entity),
        kind => perform(&owner, &mut state, kind),
    }
}
pub fn keyboard(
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
    if let Ok(mut text) = fields.single_mut()
        && let Some(value) = typed_amount(&text)
        && let Some(amount) = &mut state.amount
    {
        amount.value = value.clamp(1, amount.max);
        // The field never shows more than there is.
        if value > amount.max && text.pending_edits.is_empty() && text.pending_paste.is_none() {
            text.editor_mut().set_text(&amount.value.to_string());
        }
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
            let menu_open = state.selector.take().is_some()
                | state.carried_menu.take().is_some()
                | state.contents.take().is_some();
            if menu_open {
                state.dirty = true;
            } else {
                perform(&owner, &mut state, Kind::Close);
            }
        }
    }
}
/// The number in the amount field, however long.
fn typed_amount(text: &EditableText) -> Option<u32> {
    let value = text.value().to_string().trim().parse::<u64>().ok()?;
    Some(u32::try_from(value).unwrap_or(u32::MAX))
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
/// Confirms the quote of a preview asked for with the stow prompt off. Turning the prompt on
/// before the quote arrives leaves the decision to the player.
fn auto_confirm(owner: &HostOwner, panel: &mut Option<StashPanel>) {
    let (Some(quoted), Some(play)) = (panel.as_ref(), &owner.play) else {
        return;
    };
    let ContainerStow::Quoted { id, .. } = quoted.container_stow else {
        return;
    };
    if !quoted.container_unprompted {
        return;
    }
    if owner.settings.preferences.gameplay.confirm_stow_container {
        play.link.stash_container_prompt(quoted);
    } else if !owner.input_locked() && !play.view.gameplay_input_blocked(&play.link) {
        play.link
            .stash_container_request(quoted, ContainerRequest::Confirm { preview: id });
    } else {
        return;
    }
    *panel = Some(play.link.stash_panel());
}
/// Whether the amount dialog or the menu of a carried item still describes what it was opened on.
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
/// What the window shows of the panel. A request that runs while there is a list changes nothing
/// of it: the controls wait in place and the last answer stays below the list.
fn displayed(panel: &StashPanel, before: Option<&StashPanel>) -> StashPanel {
    let answered = !panel.rows.is_empty() || before.is_some_and(|before| !before.pending);
    let silent = panel.pending && panel.feedback.as_deref().is_none_or(says_waiting);
    StashPanel {
        query: panel.query.clone(),
        server_filtered: panel.server_filtered,
        category: panel.category.clone(),
        trader: panel.trader.clone(),
        sort: panel.sort,
        reverse: panel.reverse,
        selected: panel.selected,
        actions_selected: panel.actions_selected,
        container_selected: panel.container_selected,
        container_stow: match panel.container_stow {
            quoted @ ContainerStow::Quoted { .. } => quoted,
            _ => ContainerStow::Idle,
        },
        rows: panel.rows.clone(),
        carried: panel.carried.clone(),
        pending: panel.pending && !answered,
        feedback: if silent && answered {
            before.and_then(|before| before.feedback.clone())
        } else {
            panel.feedback.clone()
        },
        ..StashPanel::default()
    }
}
/// Whether the window already shows this. The search field that stays has the search in it, and
/// a list filtered by the server does not show the search anywhere else.
fn shown_already(old: Option<&StashPanel>, new: Option<&StashPanel>, field_stays: bool) -> bool {
    let (Some(old), Some(new)) = (old, new) else {
        return false;
    };
    old == new
        || field_stays
            && new.server_filtered
            && *new
                == StashPanel {
                    query: new.query.clone(),
                    ..old.clone()
                }
}
/// The controls that ask the server wait for the last answer.
fn wait(mut commands: Commands, state: Res<State>, controls: Controls<Control>) {
    let pending = state.panel.as_ref().is_some_and(|panel| panel.pending);
    hold(&mut commands, &controls, |control| {
        pending
            && matches!(
                control.kind,
                Kind::Supply(_)
                    | Kind::Menu(_)
                    | Kind::ManageContainers
                    | Kind::Refresh
                    | Kind::Row(_)
                    | Kind::Stow(_)
                    | Kind::StowAmount
                    | Kind::StowMatching
                    | Kind::StowContents
                    | Kind::StowStack
                    | Kind::PreviewContainer
            )
    });
}
type Tiles<'w, 's> = Query<'w, 's, (Entity, &'static Row, &'static Name), With<Control>>;
/// The pictures of the rows that the next content shows unchanged.
fn kept_tiles(state: &State, panel: &StashPanel, tiles: &Tiles) -> Vec<([u8; 16], Entity)> {
    let Some(before) = &state.drawn else {
        return Vec::new();
    };
    if !before.selected || before.pending || !panel.selected || panel.pending {
        return Vec::new();
    }
    let old: std::collections::HashMap<_, _> =
        before.rows.iter().map(|row| (row.handle, row)).collect();
    let new: std::collections::HashMap<_, _> =
        panel.rows.iter().map(|row| (row.handle, row)).collect();
    tiles
        .iter()
        .filter(|(_, row, name)| {
            new.get(&row.0).is_some_and(|item| {
                old.get(&row.0) == Some(item) && name.as_str() == widgets::row_name(state, item)
            })
        })
        .map(|(entity, row, _)| (row.0, entity))
        .collect()
}
fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut focus: ResMut<InputFocus>,
    fields: Query<(Entity, &EditableText, Has<Search>), StashFields>,
    (held, thumbs, tiles): (
        Query<&Control, With<Pressed>>,
        Query<&bevy::ui_widgets::ScrollbarDragState>,
        Tiles,
    ),
) {
    if !owner.input_locked()
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.stash_open_row_market();
        play.link.stash_open_row_cyclopedia();
    }
    let mut panel = owner
        .play
        .as_ref()
        .map(|play| play.link.stash_panel())
        .filter(|panel| panel.open);
    if let (Some(panel), Some(play)) = (&panel, &owner.play) {
        play.link.stash_container_refresh(panel);
    }
    auto_confirm(&owner, &mut panel);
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
    // Closing needs nothing from the list, so an answer never takes the held Close away.
    // Nor does one take the scrollbar that the player drags.
    if same_session
        && panel.is_some()
        && state.root.is_some()
        && (held.iter().any(|control| control.kind == Kind::Close)
            || thumbs.iter().any(|thumb| thumb.dragging))
    {
        return;
    }
    // A name the server tells later replaces the number; a typed amount is not disturbed by it.
    if let Some((panel, play)) = panel.as_ref().zip(owner.play.as_ref())
        && state.amount.is_none()
    {
        let asked = play.link.item_names(&definitions(panel));
        if state.asked != asked {
            state.asked = asked;
            state.dirty = true;
        }
    }
    // A rebuild replaces the control that the left button still holds, and its click with it.
    if !changed && (!state.dirty || !held.is_empty()) {
        return;
    }
    // The search field stays across an answer, with the text and the cursor in it, unless the
    // answer brings another search than the one the player sees.
    let search = fields
        .iter()
        .find(|(_, _, search)| *search)
        .filter(|_| same_session)
        .zip(state.panel.as_ref().zip(panel.as_ref()))
        .and_then(|((entity, text, _), (old, new))| {
            let typed = text.value().to_string();
            let typed = typed.trim();
            (typed != old.query.trim() || typed == new.query.trim()).then_some(entity)
        });
    let drawn = panel.as_ref().map(|panel| {
        let before = state.drawn.as_ref().filter(|_| same_session);
        displayed(panel, before)
    });
    if changed {
        // An answer closes these, or leaves them on other content.
        let open = state.amount.is_some()
            || state.carried_menu.is_some()
            || state.contents.is_some()
            || state.selector.is_some();
        let previous = state.panel.take();
        let kept = previous
            .as_ref()
            .zip(panel.as_ref())
            .filter(|(old, new)| same_session && steady(old, new));
        state.amount = state.amount.take().filter(|amount| {
            kept.is_some_and(|(old, new)| same_amount_item(old, new, amount.target))
        });
        state.carried_menu = state.carried_menu.filter(|(index, _)| {
            kept.is_some_and(|(old, new)| {
                old.carried
                    .get(*index)
                    .is_some_and(|item| new.carried.get(*index) == Some(item))
            })
        });
        state.contents = state.contents.filter(|handle| {
            kept.is_some_and(|(old, new)| same_amount_item(old, new, AmountTarget::Stow(*handle)))
        });
        state.filter = None;
        state.selector = None;
        // The amount dialog shows nothing else, so keep its editor and focus.
        if state.amount.is_some() && !state.dirty {
            state.panel = panel;
            return;
        }
        state.confirm = None;
        if same_session
            && !state.dirty
            && !open
            && state.root.is_some()
            && shown_already(state.drawn.as_ref(), drawn.as_ref(), search.is_some())
        {
            state.panel = panel;
            state.drawn = drawn;
            return;
        }
    }
    let search = search.filter(|_| {
        state.amount.is_none()
            && state.contents.is_none()
            && panel
                .as_ref()
                .is_some_and(|panel| !matches!(panel.container_stow, ContainerStow::Quoted { .. }))
    });
    if panel.is_some()
        && let Some(play) = &owner.play
    {
        state.names = item_facts::names(&play.link);
        let asked = state.asked.clone();
        state.names.extend(asked);
    }
    let window = state.root.take().zip(state.frame.take());
    let mut kept = widgets::Kept {
        search,
        tiles: drawn
            .as_ref()
            .filter(|_| same_session && window.is_some() && search.is_some())
            .map(|drawn| kept_tiles(&state, drawn, &tiles).into_iter().collect())
            .unwrap_or_default(),
    };
    if let Some(window) = window {
        if focus
            .get()
            .is_some_and(|entity| search != Some(entity) && fields.contains(entity))
        {
            focus.clear();
        }
        for entity in search.into_iter().chain(kept.tiles.values().copied()) {
            commands.entity(entity).remove::<ChildOf>();
        }
        if same_session && panel.is_some() {
            widgets::clear(&mut commands, window);
        } else {
            commands.entity(window.0).despawn();
        }
    }
    let window = window.filter(|_| same_session);
    state.generation = owner.generation();
    state.revision = state.revision.wrapping_add(1);
    state.panel = panel;
    state.drawn = drawn;
    state.dirty = false;
    if let Some(panel) = &state.drawn {
        let window = window.unwrap_or_else(|| widgets::shell(&mut commands, &skins));
        widgets::build(
            &mut commands,
            &skins,
            window,
            (&state, panel),
            &mut focus,
            &mut kept,
        );
        // A row that the search hides is not drawn.
        for tile in kept.tiles.into_values() {
            commands.entity(tile).try_despawn();
        }
        state.root = Some(window.0);
        state.frame = Some(window.1);
    }
}

fn finish_confirm(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut fields: Query<(Entity, &mut EditableText), With<Quantity>>,
    guard: ModalGuard,
    failed: Option<Res<pending_text::FailedPastes>>,
) {
    let Some(entity) = state.confirm else {
        return;
    };
    if !guard.allows(entity) || !valid(&owner, &state) {
        state.confirm = None;
        return;
    }
    let Ok((field, mut text)) = fields.single_mut() else {
        state.confirm = None;
        return;
    };
    // The amount that a refused paste should have replaced is not the one the player meant.
    if failed.is_some_and(|failed| failed.contains(field)) {
        state.confirm = None;
        if let Some(play) = &owner.play {
            pending_text::paste_failed(&play.link);
        }
        return;
    }
    if text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        return;
    }
    let Some(value) = typed_amount(&text).filter(|value| *value > 0) else {
        // Nothing is sent for no amount: the field shows the one that a second Enter takes.
        if let Some(amount) = &state.amount {
            text.editor_mut().set_text(&amount.value.to_string());
        }
        state.confirm = None;
        return;
    };
    if let Some(amount) = &mut state.amount {
        amount.value = value.clamp(1, amount.max);
    }
    state.confirm = None;
    perform(&owner, &mut state, Kind::Confirm);
}
