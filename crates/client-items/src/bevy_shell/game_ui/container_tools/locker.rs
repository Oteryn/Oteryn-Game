//! The depot search of the locker: every stored item as a picture, a name filter, and beside them
//! where the picked item lies with the buttons that bring it to the player.
use super::*;
use crate::bevy_shell::{
    game_ui::{
        dialog::{RememberScroll, dialog_frame},
        item_facts,
        parts::{self, Picture, SearchSpec, Tile},
    },
    gameplay_dialogs::popup::context_caption as say,
    ui::{sheet, window_layout},
};
use crate::play::PlayLink;
use bevy::{
    input_focus::tab_navigation::TabGroup,
    ui_widgets::{ScrollArea, ValueChange},
};
use oteryn_client_runtime::cui3::depot_search::{ItemLocation, Request, SearchResult};
use oteryn_client_ui::{depot_search::DepotSearchPanel, lfmt};

/// What the player chose in the window, and the part of it that an answer rebuilds.
#[derive(Default)]
pub(super) struct Locker {
    pub(super) picked: Option<u32>,
    filter: String,
    names: item_facts::Names,
    body: Option<Entity>,
}

fn definition(client_id: u32) -> Option<u32> {
    PlayLink::key_definition(&format!("oteryn:item.tibia.i{client_id}"))
}

/// Asks for the names of the listed items; a new one draws the window again.
pub(super) fn names(state: &mut ToolUi, link: &PlayLink) {
    let listed: Vec<u32> = (link.depot_search_panel().listed.iter())
        .filter_map(|item| definition(item.client_id))
        .collect();
    let names = link.item_names(&listed);
    if names != state.locker.names {
        state.locker.names = names;
        state.seen = None;
    }
}

fn name(locker: &Locker, client_id: u32) -> String {
    definition(client_id).map_or_else(
        || format!("Item {client_id}"),
        |definition| item_facts::label(&locker.names, definition),
    )
}

fn stored(item: &SearchResult) -> u64 {
    u64::from(item.depot) + u64::from(item.stash) + u64::from(item.inbox)
}

fn filtered(
    event: On<ValueChange<String>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut state: ResMut<ToolUi>,
) {
    if guard.allows(event.source) && !owner.input_locked() {
        state.locker.filter = event.value.trim().to_lowercase();
        state.seen = None;
    }
}

/// Draws the window; the search field stays when an answer changes the rest.
pub(super) fn show(
    commands: &mut Commands,
    skins: &Skins,
    state: &mut ToolUi,
    panel: &DepotSearchPanel,
) {
    let body = match (state.root, state.locker.body) {
        (Some(_), Some(body)) => {
            commands.entity(body).despawn_children();
            body
        }
        _ => frame(commands, skins, state),
    };
    let columns = column(
        commands,
        body,
        "locker_search.columns",
        FlexDirection::Row,
        true,
    );
    items(commands, skins, state, panel, columns);
    let side = column(
        commands,
        columns,
        "locker_search.side",
        FlexDirection::Column,
        false,
    );
    match state.locker.picked {
        Some(item) => places(commands, skins, state, panel, side, item),
        None => text(
            commands,
            skins,
            side,
            say("Select an item.", "Wybierz przedmiot."),
        ),
    }
    let footer = column(
        commands,
        body,
        "locker_search.footer",
        FlexDirection::Row,
        false,
    );
    let status = if let Some(feedback) = &panel.feedback {
        feedback.as_str()
    } else if !panel.selected {
        say(
            "The depot search is unavailable.",
            "Wyszukiwanie jest niedostępne.",
        )
    } else if panel.pending {
        say("Waiting for the server…", "Oczekiwanie na serwer…")
    } else {
        ""
    };
    let line = text_node(commands, skins, footer, status);
    commands
        .entity(line)
        .entry::<Node>()
        .and_modify(|mut node| node.flex_grow = 1.);
    button(
        commands,
        skins,
        state,
        footer,
        say("Close", "Zamknij"),
        ToolAction::Close,
        true,
    );
}

fn frame(commands: &mut Commands, skins: &Skins, state: &mut ToolUi) -> Entity {
    let overlay = commands
        .spawn((
            super::super::GameModal,
            window_layout::WindowLayer("locker_search"),
            Name::new(ContainerTool::Search.title()),
            GlobalZIndex(166),
            TabGroup {
                order: 3,
                modal: true,
            },
            sheet::styled_as(
                "locker_search.overlay",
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
            ChildOf(overlay),
            crate::bevy_shell::window_drag::DraggableDialog,
            dialog_frame(skins.frame.clone()),
            sheet::styled(
                "locker_search.panel",
                window_layout::window(
                    "locker_search",
                    Node {
                        max_width: percent(95.),
                        max_height: percent(95.),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                )
                .1,
            ),
        ))
        .id();
    source::dialog_caption(
        commands,
        window,
        say("Search Locker", "Przeszukaj depozyt"),
        skins.font.clone(),
    );
    let line = column(
        commands,
        window,
        "locker_search.top",
        FlexDirection::Row,
        false,
    );
    text(commands, skins, line, say("Search", "Szukaj"));
    let field = parts::search(
        commands,
        skins,
        line,
        SearchSpec {
            width: px(245.),
            clear: true,
            ..default()
        },
    );
    commands
        .entity(field)
        .try_insert(Name::new("locker_search.field"))
        .observe(filtered);
    let body = column(
        commands,
        window,
        "locker_search.body",
        FlexDirection::Column,
        true,
    );
    state.root = Some(overlay);
    state.locker.body = Some(body);
    body
}

fn items(
    commands: &mut Commands,
    skins: &Skins,
    state: &ToolUi,
    panel: &DepotSearchPanel,
    parent: Entity,
) {
    let frame = column(
        commands,
        parent,
        "locker_search.list_frame",
        FlexDirection::Row,
        true,
    );
    commands
        .entity(frame)
        .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    let list = commands
        .spawn((
            ChildOf(frame),
            ScrollArea,
            RememberScroll("locker_search", 0),
            sheet::styled(
                "locker_search.list",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_wrap: FlexWrap::Wrap,
                    align_content: AlignContent::FlexStart,
                    ..default()
                },
            ),
        ))
        .id();
    parts::scrollbar(commands, frame, list);
    let mut empty = true;
    for item in &panel.listed {
        let name = name(&state.locker, item.client_id);
        if !name.to_lowercase().contains(&state.locker.filter) {
            continue;
        }
        empty = false;
        let count = stored(item);
        let entity = parts::tile(
            commands,
            skins,
            list,
            Tile {
                picture: picture(item.client_id, count),
                count,
                selected: state.locker.picked == Some(item.client_id),
                hover: name.clone(),
                button: true,
                ..default()
            },
        );
        commands
            .entity(entity)
            .try_insert(Name::new(format!("{name} × {count}")));
        if let Some(control) = control(state, ToolAction::Pick(item.client_id)) {
            commands
                .entity(entity)
                .try_insert(control)
                .observe(tool_activate);
        }
    }
    if empty && !panel.pending {
        text(
            commands,
            skins,
            list,
            say("No matching items", "Brak pasujących przedmiotów"),
        );
    }
}

fn picture(client_id: u32, count: u64) -> Picture {
    u16::try_from(client_id).map_or(Picture::Unknown, |appearance| Picture::Item {
        appearance,
        count: u32::try_from(count).unwrap_or(u32::MAX),
    })
}

/// The picked item: its picture and name, the stacks by place, and the two buttons.
fn places(
    commands: &mut Commands,
    skins: &Skins,
    state: &ToolUi,
    panel: &DepotSearchPanel,
    side: Entity,
    item: u32,
) {
    let listed = panel.listed.iter().find(|row| row.client_id == item);
    let located = panel.located.as_ref().filter(|row| row.client_id == item);
    let image = parts::picture(commands, skins, side, &picture(item, 1), 32.);
    commands
        .entity(image)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::FlexStart);
    text(commands, skins, side, &name(&state.locker, item));
    let list = commands
        .spawn((
            ChildOf(side),
            ScrollArea,
            RememberScroll("locker_search", 1),
            sheet::styled(
                "locker_search.places",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    let known = located.or(listed);
    if let Some(row) = known {
        for (place, count) in [
            (say("Depot", "Depozyt"), row.depot),
            (say("Supply Stash", "Magazyn"), row.stash),
            (say("Inbox", "Skrzynka odbiorcza"), row.inbox),
        ] {
            if count > 0 {
                text(commands, skins, list, &format!("{place}: {count}"));
            }
        }
        for tier in row.tiers.iter().filter(|tier| tier.tier > 0) {
            let label = lfmt!("Tier {tier}", tier = tier.tier);
            text(commands, skins, list, &format!("{label}: {}", tier.count));
        }
        for (place, count) in boxes(&row.locations) {
            text(commands, skins, list, &format!("{place}: {count}"));
        }
    } else if !panel.pending {
        text(
            commands,
            skins,
            list,
            say("No longer stored", "Już go tu nie ma"),
        );
    }
    let enabled = panel.selected && !panel.pending && known.is_some_and(|row| stored(row) > 0);
    for (caption, all) in [
        (say("Retrieve one", "Pobierz jeden"), false),
        (say("Retrieve all", "Pobierz wszystkie"), true),
    ] {
        button(
            commands,
            skins,
            state,
            side,
            caption,
            ToolAction::Search(Request::Retrieve {
                client_id: item,
                all,
            }),
            enabled,
        );
    }
}

/// The stacks of each depot box together, in the order the server lists them.
fn boxes(locations: &[ItemLocation]) -> Vec<(String, u64)> {
    let mut boxes: Vec<(String, u64)> = Vec::new();
    for location in locations {
        let Some(depot) = location.depot_box else {
            continue;
        };
        let place = lfmt!("Depot town {}, box {}", depot.town_id, depot.box_number);
        let count = u64::from(location.quantity);
        match boxes.iter_mut().find(|(known, _)| *known == place) {
            Some((_, sum)) => *sum += count,
            None => boxes.push((place, count)),
        }
    }
    boxes
}

fn control(state: &ToolUi, action: ToolAction) -> Option<ToolControl> {
    let request = state.request?;
    Some(ToolControl {
        generation: request.generation,
        revision: state.revision,
        tool: request.tool,
        action,
    })
}

fn button(
    commands: &mut Commands,
    skins: &Skins,
    state: &ToolUi,
    parent: Entity,
    caption: &str,
    action: ToolAction,
    enabled: bool,
) {
    let Some(control) = control(state, action) else {
        return;
    };
    let width = if matches!(action, ToolAction::Close) {
        43.
    } else {
        130.
    };
    let entity = commands
        .spawn((
            ChildOf(parent),
            source::button(skins.buttons.clone(), width),
            control,
        ))
        .observe(tool_activate)
        .id();
    // A longer translation widens its button.
    commands
        .entity(entity)
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.width = Val::Auto;
            node.min_width = px(width);
            node.padding = px(4.).horizontal();
        });
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    commands.spawn((
        ChildOf(entity),
        source::button_caption(caption, skins.font.clone()),
    ));
}

fn column(
    commands: &mut Commands,
    parent: Entity,
    name: &'static str,
    flex_direction: FlexDirection,
    grows: bool,
) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            sheet::styled(
                name,
                Node {
                    flex_direction,
                    flex_grow: f32::from(u8::from(grows)),
                    flex_basis: if grows { px(0.) } else { Val::Auto },
                    flex_shrink: f32::from(u8::from(grows)),
                    align_items: if matches!(flex_direction, FlexDirection::Row) && !grows {
                        AlignItems::Center
                    } else {
                        AlignItems::Stretch
                    },
                    ..default()
                },
            ),
        ))
        .id()
}

fn text_node(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) -> Entity {
    commands
        .spawn((
            ChildOf(parent),
            source::text(value, source::font(skins.font.clone(), false)),
        ))
        .id()
}

fn text(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) {
    text_node(commands, skins, parent, value);
}
