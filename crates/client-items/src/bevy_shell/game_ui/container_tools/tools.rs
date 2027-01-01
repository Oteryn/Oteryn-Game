use super::*;
use crate::bevy_shell::game_ui::dialog::RememberScroll;
use crate::bevy_shell::ui::sheet;
pub(super) fn project_tools(
    mut commands: Commands,
    mut owner: NonSendMut<HostOwner>,
    skin: Res<Skins>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut state: ResMut<ToolUi>,
) {
    if let Some(request) = owner.take_container_tool_request()
        && request.generation == owner.generation()
        && let Some(play) = &owner.play
    {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        if request.tool == ContainerTool::Sort {
            play.link
                .seed_container_sort_recursive(owner.settings.preferences.gameplay.sort_recursive);
        }
        state.pending_sort = None;
        state.request = Some(request);
        state.seen = None;
    }
    if owner.play.is_none()
        || state
            .request
            .is_some_and(|request| request.generation != owner.generation())
        || (!owner.input_locked()
            && state.root.is_some_and(|root| guard.allows(root))
            && keys
                .as_ref()
                .is_some_and(|keys| keys.just_pressed(KeyCode::Escape)))
    {
        state.request = None;
    }
    let Some(request) = state.request else {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        state.seen = None;
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    let Some(snapshot) = ToolSnapshot::read(&play.link, request.tool) else {
        return;
    };
    if state.seen.as_ref() == Some(&snapshot) {
        return;
    }
    let Some(revision) = state.revision.checked_add(1) else {
        state.request = None;
        return;
    };
    state.revision = revision;
    let root = *state.root.get_or_insert_with(|| {
        commands
            .spawn((
                super::super::GameModal,
                crate::bevy_shell::ui::window_layout::WindowLayer("container_tools"),
                GlobalZIndex(155),
                Name::new(request.tool.title()),
                bevy::ui_widgets::ScrollArea,
                RememberScroll("container_tools", request.tool as u32),
                crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
                sheet::styled_as(
                    "container_tools.panel",
                    Node {
                        position_type: PositionType::Absolute,
                        left: percent(20.),
                        top: percent(10.),
                        width: percent(60.),
                        max_height: percent(80.),
                        flex_direction: FlexDirection::Column,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                ),
            ))
            .id()
    });
    commands.entity(root).despawn_children();
    source::dialog_caption(&mut commands, root, request.tool.title(), skin.font.clone());
    let text = commands
        .spawn(source::text(
            snapshot.text(),
            source::font(skin.font.clone(), false),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(root).add_child(text);
    if let Some((action, original)) = &state.pending_sort {
        if original == &snapshot {
            tool_button(
                &mut commands,
                &skin,
                root,
                &state,
                "Confirm recursive sort",
                *action,
                snapshot.ready(),
            );
            tool_button(
                &mut commands,
                &skin,
                root,
                &state,
                "Cancel",
                ToolAction::Close,
                true,
            );
            state.seen = Some(snapshot);
            return;
        }
        state.pending_sort = None;
    }
    let mut button = |label: &str, action, enabled| {
        tool_button(&mut commands, &skin, root, &state, label, action, enabled)
    };
    for tool in [
        ContainerTool::BrowseField,
        ContainerTool::Depot,
        ContainerTool::Search,
        ContainerTool::Sort,
    ] {
        button(tool.title(), ToolAction::Change(tool), true);
    }
    let ready = snapshot.ready();
    match &snapshot {
        ToolSnapshot::Browse(panel) => {
            button("Browse selected tile", ToolAction::Browse, ready);
            for view in &panel.views.views {
                if let Some(page) = view.browse {
                    for (label, index, enabled) in [
                        (
                            "Previous page",
                            page.index.saturating_sub(30),
                            page.index > 0,
                        ),
                        (
                            "Next page",
                            page.index.saturating_add(30),
                            page.index.saturating_add(30) < page.total,
                        ),
                    ] {
                        button(
                            label,
                            ToolAction::Seek {
                                view: view.view_id,
                                handle: view.container_handle,
                                index,
                            },
                            ready && enabled,
                        );
                    }
                }
            }
        }
        ToolSnapshot::Search(panel) => {
            use oteryn_client_runtime::cui3::depot_search::{Outcome, Request};
            button(
                "List depot holdings",
                ToolAction::Search(Request::Open { after: 0 }),
                ready,
            );
            if let Some(reply) = &panel.reply {
                if reply.outcome == Outcome::More
                    && let Some(last) = reply.results.last()
                {
                    button(
                        "Next page",
                        ToolAction::Search(Request::Open {
                            after: last.client_id,
                        }),
                        ready,
                    );
                }
                for row in &reply.results {
                    // Tibia Global's depot search: choosing an item looks up where it is stored.
                    button(
                        &format!("Find item {}", row.client_id),
                        ToolAction::Search(Request::Search {
                            client_id: row.client_id,
                        }),
                        ready,
                    );
                    for all in [false, true] {
                        button(
                            &format!(
                                "Retrieve {} of item {}",
                                if all { "all" } else { "one" },
                                row.client_id
                            ),
                            ToolAction::Search(Request::Retrieve {
                                client_id: row.client_id,
                                all,
                            }),
                            ready,
                        );
                    }
                    for tier in &row.tiers {
                        button(
                            &format!("Item {} tier {} details", row.client_id, tier.tier),
                            ToolAction::Search(Request::Detail {
                                client_id: row.client_id,
                                tier: tier.tier,
                            }),
                            ready,
                        );
                    }
                }
            }
        }
        ToolSnapshot::Sort(panel, containers, mode) => {
            button(
                "Sort Nested Containers",
                ToolAction::NestedSort {
                    checked: panel.fields[3] == "1",
                },
                ready && !mode.active(),
            );
            if mode.selected {
                button(
                    "Use Manual Sort Mode",
                    ToolAction::ManualSort {
                        checked: mode.active(),
                    },
                    ready,
                );
            }
            if let Some(views) = &containers.views {
                for view in &views.views {
                    if view.browse.is_some()
                        || request
                            .view
                            .is_some_and(|source| source != (view.view_id, view.container_handle))
                    {
                        continue;
                    }
                    use oteryn_client_runtime::container_sort::SortKey;
                    for (key, label) in [
                        (SortKey::Name, "name"),
                        (SortKey::Weight, "weight"),
                        (SortKey::Expiry, "expiry"),
                        (SortKey::StackSize, "stack size"),
                    ] {
                        for descending in [false, true] {
                            button(
                                &format!(
                                    "Sort container {} by {label} {}",
                                    view.view_id,
                                    if descending {
                                        "descending"
                                    } else {
                                        "ascending"
                                    }
                                ),
                                ToolAction::Sort {
                                    view: view.view_id,
                                    handle: view.container_handle,
                                    key,
                                    descending,
                                    confirmed: false,
                                },
                                ready && !mode.active(),
                            );
                        }
                    }
                }
            }
        }
    }
    button("Close", ToolAction::Close, true);
    state.seen = Some(snapshot);
}
