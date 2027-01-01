//! The sort, depot and browse tools of the open containers.
mod locker;
mod tools;
use super::super::{
    controls::{ContainerTool, ContainerToolRequest},
    owner::HostOwner,
    ui::Skins,
};
use super::inventory::ToolSnapshot;
use super::modal::ModalGuard;
use bevy::{prelude::*, ui::InteractionDisabled, ui_widgets::Activate};
use oteryn_client_ui_bevy as source;
use tools::project_tools;

#[derive(Resource, Default)]
pub struct ToolUi {
    request: Option<ContainerToolRequest>,
    revision: u64,
    pub root: Option<Entity>,
    seen: Option<ToolSnapshot>,
    pending_sort: Option<(ToolAction, ToolSnapshot)>,
    locker: locker::Locker,
    /// The order each bag of a session was sorted by last; it outlives the bag's window.
    sorted: std::collections::BTreeMap<(u64, oteryn_session::ItemHandle), Order>,
}

/// What a bag is sorted by, and whether from the last to the first.
pub(super) type Order = (oteryn_client_runtime::container_sort::SortKey, bool);

impl ToolUi {
    pub(super) fn order(&self, generation: u64, bag: oteryn_session::ItemHandle) -> Option<Order> {
        self.sorted.get(&(generation, bag)).copied()
    }

    pub(super) fn keep_order(
        &mut self,
        generation: u64,
        bag: oteryn_session::ItemHandle,
        order: Order,
    ) {
        self.sorted.retain(|(session, _), _| *session == generation);
        self.sorted.insert((generation, bag), order);
    }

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
    // Another bag is about to be in this view, and the server would sort that one.
    if play.link.container_view_changes(view) {
        return;
    }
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
pub enum ToolAction {
    Close,
    Change(ContainerTool),
    Browse,
    Seek {
        view: u8,
        handle: oteryn_session::ItemHandle,
        index: u16,
    },
    Search(oteryn_client_runtime::cui3::depot_search::Request),
    /// The item whose places the depot search shows.
    Pick(u32),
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
pub struct ToolControl {
    pub generation: u64,
    pub revision: u64,
    pub tool: ContainerTool,
    pub action: ToolAction,
}

pub fn install(app: &mut App) {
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
    // A pick waits for the page that is being read.
    if let ToolAction::Pick(item) = control.action {
        if !play.view.gameplay_input_blocked(&play.link) {
            play.link.depot_search_look(item);
            state.locker.picked = Some(item);
            state.seen = None;
        }
        return;
    }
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
            ToolSnapshot::Sort(panel, containers, mode),
        ) if !mode.active() => {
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
            state.keep_order(request.generation, handle, (key, descending));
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
