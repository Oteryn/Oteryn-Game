//! Installation of the shared in-game presentations.
mod layout_gate;
mod tools;
use super::{
    actions, amount_slider, analyser, bestiary, bosstiary, bug_report, chat, coin_market,
    cyclopedia, cyclopedia_items, cyclopedia_map, cyclopedia_tracker, depot, feature_dialogs,
    feature_forms, forge, highscores, hotkeys, hud, hud_panes, imbuement_tracker, imbuing,
    inventory, item_details, journal, layout, map_zoom, market, minimap, modal, npc_shop, options,
    outfit, parts, party, prey, proficiency, project, projection, quick_loot, reward_wall,
    rule_violation, satellite_map, stash, store, store_inbox, task_board, task_tracker,
    team_finder, trade, tutorial, unjustified_points, wheel,
};
use bevy::prelude::*;
use tools::project_tools;

#[derive(Component)]
pub(super) struct OtuiDialog;

pub(in crate::bevy_shell) fn dialog_frame(fallback: Handle<Image>) -> impl Bundle {
    (
        OtuiDialog,
        oteryn_client_ui_bevy::frame(fallback, [4., 17., 4., 4.]),
    )
}

// The HUD skin becomes available after some dialogs have already been spawned.
fn apply_dialog_skin(
    frame: Option<Res<analyser::ReportFrame>>,
    mut dialogs: Query<&mut ImageNode, With<OtuiDialog>>,
) {
    let Some(frame) = frame else { return };
    for mut dialog in &mut dialogs {
        if dialog.image != frame.0 {
            dialog.image = frame.0.clone();
        }
    }
}

pub(in crate::bevy_shell) fn install(app: &mut App) {
    layout_gate::install(app);
    app.add_systems(PostUpdate, apply_dialog_skin);
    install_scroll_memory(app);
    bosstiary::install(app);
    actions::install(app);
    amount_slider::install(app);
    bestiary::install(app);
    bug_report::install(app);
    chat::install(app);
    coin_market::install(app);
    install_container_tools(app);
    cyclopedia::install(app);
    cyclopedia_items::install(app);
    cyclopedia_map::install(app);
    cyclopedia_tracker::install(app);
    analyser::install(app);
    depot::install(app);
    feature_dialogs::install(app);
    feature_forms::install(app);
    highscores::install(app);
    forge::install(app);
    hotkeys::install(app);
    hud::install(app);
    hud_panes::install(app);
    imbuement_tracker::install(app);
    imbuing::install(app);
    inventory::install(app);
    item_details::install(app);
    journal::install(app);
    super::spell_dock::install(app);
    layout::install(app);
    map_zoom::install(app);
    market::install(app);
    minimap::install(app);
    modal::install(app);
    npc_shop::install(app);
    options::install(app);
    outfit::install(app);
    parts::install(app);
    party::install(app);
    prey::install(app);
    proficiency::install(app);
    quick_loot::install(app);
    task_board::install(app);
    task_tracker::install(app);
    stash::install(app);
    rule_violation::install(app);
    store::install(app);
    store_inbox::install(app);
    satellite_map::install(app);
    reward_wall::install(app);
    super::row_menu::install(app);
    team_finder::install(app);
    trade::install(app);
    unjustified_points::install(app);
    wheel::install(app);
    tutorial::install(app);
    app.add_systems(
        Update,
        (
            projection::prepare_item_appearances.before(super::super::scene::project),
            projection::item_appearances.after(super::super::scene::project),
            projection::project_regions.after(project),
        ),
    );
}

/// A stable viewport role, independent of the entities used for its changing content.
#[derive(Component, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct RememberScroll(pub &'static str, pub u32);
#[derive(Component)]
struct ScrollScope(u64);
#[derive(Resource, Default)]
struct ScrollMemory {
    generation: Option<u64>,
    positions: std::collections::BTreeMap<RememberScroll, ScrollPosition>,
}
pub(super) fn install_scroll_memory(app: &mut App) {
    if app.world().contains_resource::<ScrollMemory>() {
        return;
    }
    app.init_resource::<ScrollMemory>()
        .add_observer(remember_scroll)
        .add_observer(restore_scroll);
}
fn remember_scroll(
    event: On<bevy::ecs::lifecycle::Remove<RememberScroll>>,
    owner: Option<NonSend<super::super::owner::HostOwner>>,
    areas: Query<(&RememberScroll, &ScrollPosition, &ScrollScope)>,
    mut memory: ResMut<ScrollMemory>,
) {
    let Some(owner) = owner else {
        return;
    };
    if let Ok((key, position, scope)) = areas.get(event.entity)
        && scope.0 == owner.generation()
        && memory.generation == Some(scope.0)
    {
        memory.positions.insert(*key, position.clone());
    }
}
fn restore_scroll(
    event: On<bevy::ecs::lifecycle::Add<RememberScroll>>,
    owner: Option<NonSend<super::super::owner::HostOwner>>,
    areas: Query<&RememberScroll>,
    mut memory: ResMut<ScrollMemory>,
    mut commands: Commands,
) {
    let Some(owner) = owner else {
        return;
    };
    let Ok(key) = areas.get(event.entity) else {
        return;
    };
    let generation = owner.generation();
    if memory.generation != Some(generation) {
        memory.positions.clear();
        memory.generation = Some(generation);
    }
    commands
        .entity(event.entity)
        .try_insert(ScrollScope(generation));
    if let Some(position) = memory.positions.get(key).cloned() {
        commands.entity(event.entity).try_insert(position);
    }
}

#[cfg(test)]
mod tests;

use super::super::{
    controls::{ContainerTool, ContainerToolRequest},
    owner::HostOwner,
    ui::Skins,
};
use super::inventory::ToolSnapshot;
use super::modal::ModalGuard;
use bevy::{ui::InteractionDisabled, ui_widgets::Activate};
use oteryn_client_ui_bevy as source;
#[derive(Resource, Default)]
pub(super) struct ToolUi {
    request: Option<ContainerToolRequest>,
    revision: u64,
    root: Option<Entity>,
    seen: Option<ToolSnapshot>,
    pending_sort: Option<(ToolAction, ToolSnapshot)>,
}
impl ToolUi {
    /// Asks in the sort window before a sort from the container's menu reaches nested containers.
    pub(super) fn confirm_sort(
        &mut self,
        play: &super::super::owner::ActivePlay,
        generation: u64,
        container: (u8, oteryn_session::ItemHandle),
        (key, descending): (oteryn_client_runtime::container_sort::SortKey, bool),
    ) {
        let action = ToolAction::Sort {
            view: container.0,
            handle: container.1,
            key,
            descending,
            confirmed: true,
        };
        self.request = Some(ContainerToolRequest {
            generation,
            tool: ContainerTool::Sort,
            position: None,
            view: Some(container),
        });
        self.pending_sort =
            ToolSnapshot::read(&play.link, ContainerTool::Sort).map(|seen| (action, seen));
        self.seen = None;
    }
}
/// Sends the sort of one open container.
pub(super) fn sort_container(
    play: &super::super::owner::ActivePlay,
    view: u8,
    (key, descending): (oteryn_client_runtime::container_sort::SortKey, bool),
    recursive: bool,
) {
    let request = oteryn_client_runtime::container_sort::Request {
        view,
        key,
        descending,
        recursive,
    };
    let Some(bytes) = request.encode() else {
        return;
    };
    for (index, value) in bytes.into_iter().enumerate() {
        play.link.container_sort_edit(index, value.to_string());
    }
    play.link
        .container_sort_request(oteryn_client_ui::container_sort::Intent::Sort);
}
#[derive(Clone, Copy)]
enum ToolAction {
    Close,
    Change(ContainerTool),
    Browse,
    Seek {
        view: u8,
        handle: oteryn_session::ItemHandle,
        index: u16,
    },
    Search(oteryn_client_runtime::cui3::depot_search::Request),
    Sort {
        view: u8,
        handle: oteryn_session::ItemHandle,
        key: oteryn_client_runtime::container_sort::SortKey,
        descending: bool,
        confirmed: bool,
    },
    /// Tibia Global's "Use Manual Sort Mode" checkbox of the sort menu; `checked` is the mode
    /// the control shows.
    NestedSort {
        checked: bool,
    },
    ManualSort {
        checked: bool,
    },
}
#[derive(Component)]
struct ToolControl {
    generation: u64,
    revision: u64,
    tool: ContainerTool,
    action: ToolAction,
}
pub(super) fn install_container_tools(app: &mut App) {
    app.init_resource::<ToolUi>()
        .add_systems(Update, project_tools);
}
fn tool_button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    state: &ToolUi,
    label: &str,
    action: ToolAction,
    enabled: bool,
) {
    let Some(request) = state.request else {
        return;
    };
    let entity = commands
        .spawn((
            source::button(skin.buttons.clone(), 210.),
            ToolControl {
                generation: request.generation,
                revision: state.revision,
                tool: request.tool,
                action,
            },
        ))
        .observe(tool_activate)
        .id();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    if let ToolAction::ManualSort { checked } | ToolAction::NestedSort { checked } = action {
        let indicator = commands
            .spawn(source::checkbox_indicator(if checked {
                skin.checked.clone()
            } else {
                skin.unchecked.clone()
            }))
            .id();
        commands.entity(entity).add_child(indicator);
    }
    let caption = commands
        .spawn(source::button_caption(label, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
fn tool_activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<(&ToolControl, Has<InteractionDisabled>)>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<ToolUi>,
) {
    let Ok((control, false)) = controls.get(event.entity) else {
        return;
    };
    let Some(request) = state.request else {
        return;
    };
    if !guard.allows(event.entity)
        || owner.input_locked()
        || control.generation != owner.generation()
        || control.generation != request.generation
        || control.tool != request.tool
        || control.revision != state.revision
    {
        return;
    }
    if matches!(control.action, ToolAction::Close) {
        state.request = None;
        return;
    }
    if let ToolAction::Change(tool) = control.action {
        if owner.request_container_tool(tool, None, None) && tool == ContainerTool::Depot {
            state.request = None;
        }
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let Some(snapshot) = ToolSnapshot::read(&play.link, request.tool) else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link)
        || !snapshot.ready()
        || state.seen.as_ref() != Some(&snapshot)
    {
        return;
    }
    match (control.action, snapshot) {
        (ToolAction::Browse, ToolSnapshot::Browse(mut panel)) => {
            let (x, y, floor) = request
                .position
                .unwrap_or_else(|| play.view.satellite_player());
            if floor != play.view.satellite_player().2 {
                return;
            }
            panel.x = x;
            panel.y = y;
            panel.floor = floor;
            if let Some(command) = oteryn_client_ui::browse_field::open(&mut panel) {
                play.link.browse_field_request(command.payload);
            }
        }
        (
            ToolAction::Seek {
                view,
                handle,
                index,
            },
            ToolSnapshot::Browse(mut panel),
        ) => {
            if !panel.views.views.iter().any(|entry| {
                entry.view_id == view && entry.container_handle == handle && entry.browse.is_some()
            }) {
                return;
            }
            panel.view_id = view;
            panel.index = index;
            if let Some(command) = oteryn_client_ui::browse_field::seek(&mut panel) {
                play.link.browse_field_request(command.payload);
            }
        }
        (ToolAction::Search(request), ToolSnapshot::Search(_)) => {
            if let Ok(payload) = oteryn_client_runtime::cui3::depot_search::encode_request(request)
            {
                play.link.depot_search_request(payload);
            }
        }
        (
            ToolAction::Sort {
                view,
                handle,
                key,
                descending,
                confirmed,
            },
            ToolSnapshot::Sort(panel, containers, _),
        ) => {
            if !containers.views.as_ref().is_some_and(|views| {
                views.views.iter().any(|entry| {
                    entry.view_id == view
                        && entry.container_handle == handle
                        && entry.browse.is_none()
                })
            }) {
                return;
            }
            let recursive = panel.fields[3] == "1";
            if recursive && owner.settings.preferences.gameplay.warn_recursive_sort && !confirmed {
                state.pending_sort = state.seen.clone().map(|seen| {
                    (
                        ToolAction::Sort {
                            view,
                            handle,
                            key,
                            descending,
                            confirmed: true,
                        },
                        seen,
                    )
                });
                state.seen = None;
                return;
            }
            if confirmed && (state.pending_sort.take().is_none() || !recursive) {
                state.seen = None;
                return;
            }
            sort_container(play, view, (key, descending), recursive);
            // The question came from the container's menu, not from the sort window.
            if confirmed && request.view.is_some() {
                state.request = None;
            }
        }
        (ToolAction::NestedSort { checked }, ToolSnapshot::Sort(_, _, mode)) if !mode.active() => {
            play.link
                .container_sort_edit(3, u8::from(!checked).to_string());
        }
        // The same per-session mode as the ToggleManualSortMode hotkey (Shift+S).
        (ToolAction::ManualSort { .. }, ToolSnapshot::Sort(_, _, mode)) if mode.selected => {
            play.link.toggle_container_manual_sort();
        }
        _ => {
            return;
        }
    }
    state.seen = None;
}
