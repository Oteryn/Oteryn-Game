use super::*;
use bevy::{
    input_focus::tab_navigation::TabGroup, picking::Pickable, ui::InteractionDisabled,
    ui_widgets::ScrollArea,
};
use oteryn_client_ui_bevy as source;
pub(super) struct Widgets {
    pub overlay: Entity,
    pub panel: Entity,
    pub content: Option<Entity>,
}
pub(super) fn build(commands: &mut Commands, skins: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            Overlay,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("wheel"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(super::super::otui::WHEEL[0]),
                height: px(super::super::otui::WHEEL[1]),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    left: px(12.),
                    right: px(12.),
                    top: px(24.),
                    bottom: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    source::dialog_caption(
        commands,
        panel,
        oteryn_client_ui::tr!("Wheel of Destiny"),
        skins.font.clone(),
    );
    Widgets {
        overlay,
        panel,
        content: None,
    }
}
pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    widgets: &mut Widgets,
    key: Key,
    panel: &WheelPanel,
    fields: &[String; 2],
    (level, inspect_id): (Option<u32>, &str),
) {
    if let Some(content) = widgets.content.take() {
        commands.entity(content).despawn();
    }
    // Keep actions reachable even when the details exceed the viewport.
    let layout = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.,
            min_height: px(0.),
            row_gap: px(6.),
            ..default()
        })
        .id();
    commands.entity(widgets.panel).add_child(layout);
    widgets.content = Some(layout);
    let content = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("wheel", 0),
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                overflow: Overflow::scroll(),
                flex_grow: 1.,
                min_height: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(layout).add_child(content);
    let body = commands
        .spawn(Node {
            column_gap: px(8.),
            flex_shrink: 0.,
            align_items: AlignItems::FlexStart,
            ..default()
        })
        .id();
    commands.entity(content).add_child(body);
    let info = commands
        .spawn(Node {
            width: px(205.),
            flex_shrink: 0.,
            flex_direction: FlexDirection::Column,
            row_gap: px(8.),
            padding: UiRect::all(px(5.)),
            ..default()
        })
        .id();
    commands.entity(body).add_child(info);
    label(
        commands,
        skins,
        info,
        oteryn_client_ui::tr!("Left click: add one point. Right click: remove one point."),
    );
    let metadata = diagram::metadata(panel);
    if let Some(reply) = metadata {
        let ring = level
            .map(|v| v.saturating_sub(50))
            .filter(|points| *points <= reply.unlock_points)
            .map_or_else(
                || {
                    oteryn_client_ui::lfmt!(
                        "Level, task and pilgrimage points: {}",
                        reply.unlock_points
                    )
                },
                |points| {
                    oteryn_client_ui::lfmt!(
                        "Level points: {}   Task and pilgrimage points: {}",
                        points,
                        reply.unlock_points - points
                    )
                },
            );
        label(
            commands,
            skins,
            info,
            oteryn_client_ui::lfmt!(
                "{}   Gem grade bonuses: {}",
                ring,
                reply.available.saturating_sub(reply.unlock_points)
            ),
        );
        let spent: u32 = panel.points.iter().map(|p| u32::from(*p)).sum();
        label(
            commands,
            skins,
            info,
            oteryn_client_ui::lfmt!(
                "Promotion points: {}   Allocated: {}   Remaining: {}",
                reply.available,
                spent,
                reply.available.saturating_sub(spent)
            ),
        );
    }
    if !panel.selected || !panel.diagram.selected {
        label(
            commands,
            skins,
            info,
            oteryn_client_ui::tr!("Wheel allocation is unavailable in this session."),
        );
    } else if metadata.is_none() {
        label(
            commands,
            skins,
            info,
            oteryn_client_ui::tr!(
                "Waiting for current Wheel data. Refresh if the preview is unavailable."
            ),
        );
    }
    if panel.pending.is_some() || panel.diagram.pending.is_some() {
        label(
            commands,
            skins,
            info,
            oteryn_client_ui::tr!("Waiting for the server…"),
        );
    }
    for message in [
        panel.feedback.unwrap_or(""),
        panel.atelier_feedback.unwrap_or(""),
        &panel.diagram.feedback,
        &panel.preset_feedback,
    ] {
        if !message.is_empty() {
            label(commands, skins, info, message);
        }
    }
    if panel.selected {
        button(
            commands,
            skins,
            info,
            Control {
                key,
                kind: Kind::GiftStatus,
            },
            oteryn_client_ui::tr!("Gift of Life status"),
            panel.pending.is_none(),
        );
        if let Some((stage, seconds)) = panel.gift_status {
            let status = match (stage, seconds) {
                (0, _) => oteryn_client_ui::tr!("Gift of Life is locked.").into(),
                (_, 0) => format!("Gift of Life stage {stage} · Ready"),
                _ => format!("Gift of Life stage {stage} · Cooldown {seconds} s"),
            };
            label(commands, skins, info, status);
        }
        if let Some(message) = panel.gift_activation_feedback {
            label(commands, skins, info, message);
        } else if let Some(activation) = panel.gift_activation {
            label(
                commands,
                skins,
                info,
                if activation.0.is_some() {
                    oteryn_client_ui::tr!("Gift of Life has activated.")
                } else {
                    oteryn_client_ui::tr!("No Gift of Life activation recorded.")
                },
            );
        }
        inspect::render(
            commands,
            skins,
            info,
            key,
            inspect_id,
            panel.pending.is_none(),
        );
    }
    if let Some(reply) = diagram::current(panel).filter(|r| !r.draft_valid) {
        label(commands, skins, info, &reply.reason);
    }
    let ready = panel.ready()
        && panel.diagram.pending.is_none()
        && panel.gems.pending.is_none()
        && panel.gems.review.is_none()
        && metadata.is_some_and(|r| r.eligible && r.nodes.len() == 36);
    if let Some(reply) = metadata.filter(|r| r.nodes.len() == 36) {
        let board = commands
            .spawn((
                Node {
                    position_type: PositionType::Relative,
                    width: px(540.),
                    height: px(540.),
                    flex_shrink: 0.,
                    ..default()
                },
                BackgroundColor(Color::srgb_u8(18, 18, 18)),
            ))
            .id();
        commands.entity(body).add_child(board);
        // Use the retained native graph's six-by-six positions and server-provided links.
        if let Some(edges) = diagram::graph::edges(&reply.nodes) {
            for (a, b) in edges {
                if let (Some((x, y)), Some((u, v))) =
                    (diagram::graph::center(a), diagram::graph::center(b))
                {
                    let start = Vec2::new(x as f32, y as f32) * 1.40625;
                    let end = Vec2::new(u as f32, v as f32) * 1.40625;
                    let length = start.distance(end);
                    let mid = (start + end) * 0.5;
                    let edge = commands
                        .spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: px(mid.x - length / 2.),
                                top: px(mid.y - 1.),
                                width: px(length),
                                height: px(2.),
                                ..default()
                            },
                            UiTransform::from_rotation(Rot2::radians(
                                (end.y - start.y).atan2(end.x - start.x),
                            )),
                            BackgroundColor(Color::srgb(0.33, 0.35, 0.4)),
                            Pickable::IGNORE,
                        ))
                        .id();
                    commands.entity(board).add_child(edge);
                }
            }
        }
        for (index, node) in reply.nodes.iter().enumerate() {
            if let Some((x, y)) = diagram::graph::center(index) {
                let color = match node.domain {
                    0 => Color::srgb(0.14, 0.40, 0.22),
                    1 => Color::srgb(0.45, 0.18, 0.16),
                    2 => Color::srgb(0.34, 0.20, 0.45),
                    _ => Color::srgb(0.17, 0.32, 0.45),
                };
                let entity = commands
                    .spawn((
                        Control {
                            key,
                            kind: Kind::Node(index),
                        },
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(x as f32 * 1.40625 - 40.),
                            top: px(y as f32 * 1.40625 - 36.),
                            width: px(80.),
                            height: px(72.),
                            border: UiRect::all(px(1.)),
                            border_radius: BorderRadius::all(px(12.)),
                            padding: UiRect::all(px(3.)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(color),
                        BorderColor::all(if panel.points[index] == node.capacity {
                            Color::srgb(0.95, 0.85, 0.4)
                        } else {
                            Color::srgb(0.5, 0.5, 0.55)
                        }),
                    ))
                    .observe(node_click)
                    .id();
                commands.entity(board).add_child(entity);
                let text = commands
                    .spawn((
                        Text::new(format!(
                            "{}\n{} / {}",
                            node.name, panel.points[index], node.capacity
                        )),
                        TextFont {
                            font: skins.font.clone().into(),
                            font_size: bevy::text::FontSize::Px(11.),
                            ..default()
                        },
                        TextColor(Color::WHITE),
                        TextLayout::justify(Justify::Center),
                        Pickable::IGNORE,
                    ))
                    .id();
                commands.entity(entity).add_child(text);
            }
        }
    } else {
        // Keep the side columns stable while the server is loading or denies access.
        let empty = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                Node {
                    width: px(540.),
                    height: px(540.),
                    padding: UiRect::all(px(20.)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        commands.entity(body).add_child(empty);
        let reason = if panel.pending.is_some() || panel.diagram.pending.is_some() {
            oteryn_client_ui::tr!(
                "Waiting for current Wheel data. Refresh if the preview is unavailable."
            )
        } else {
            panel.feedback.unwrap_or_else(|| {
                oteryn_client_ui::tr!("Wheel allocation is unavailable in this session.")
            })
        };
        label(commands, skins, empty, reason);
    }
    let presets = commands
        .spawn(Node {
            width: px(209.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(body).add_child(presets);
    label(
        commands,
        skins,
        presets,
        oteryn_client_ui::tr!("Point presets"),
    );
    if panel.preset_book.0.is_empty() {
        label(
            commands,
            skins,
            presets,
            oteryn_client_ui::tr!("No saved point presets."),
        );
    }
    for name in panel.preset_book.0.keys() {
        button(
            commands,
            skins,
            presets,
            Control {
                key,
                kind: Kind::Preset(name.clone()),
            },
            name,
            ready,
        );
    }
    if !panel.preset_fields[0].is_empty() {
        label(
            commands,
            skins,
            presets,
            oteryn_client_ui::lfmt!("Selected: {}", panel.preset_fields[0]),
        );
    }
    presets::render(commands, skins, presets, key, panel, fields, ready);
    if let Some(reply) = metadata {
        label(commands, skins, content, diagram::view::text(panel));
        let controls = row(commands, content);
        for (kind, caption) in [
            (Kind::Fill, oteryn_client_ui::tr!("Fill selected slice")),
            (Kind::Empty, oteryn_client_ui::tr!("Empty selected slice")),
        ] {
            button(
                commands,
                skins,
                controls,
                Control { key, kind },
                caption,
                ready,
            );
        }
        for slice_row in reply.nodes.chunks(4).enumerate() {
            let controls = row(commands, content);
            for (column, node) in slice_row.1.iter().enumerate() {
                button(
                    commands,
                    skins,
                    controls,
                    Control {
                        key,
                        kind: Kind::Inspect(slice_row.0 * 4 + column),
                    },
                    &oteryn_client_ui::lfmt!("Inspect {}", node.name),
                    true,
                );
            }
        }
    }
    if let Some(board) = panel.vessel_board.as_ref().filter(|_| panel.atelier_v2) {
        for line in oteryn_client_ui::gem_atelier::vessel_lines(board, |id| {
            panel
                .confirmed_atelier
                .as_ref()
                .and_then(|a| a.gems.iter().find(|g| g.id == id))
                .map_or_else(
                    || "Installed gem".into(),
                    oteryn_client_ui::wheel_allocation::gem_label,
                )
        }) {
            label(commands, skins, content, line);
        }
        if panel.preset_vessels.is_some() {
            for slot in 0..board.slots.len() {
                if panel.preset_vessel_change(slot as u8).is_some() {
                    button(
                        commands,
                        skins,
                        content,
                        Control {
                            key,
                            kind: Kind::PresetVessel(slot as u8),
                        },
                        &format!("Apply preset to vessel {}", slot + 1),
                        ready && !panel.dirty(),
                    );
                }
            }
        }
    }
    atelier::entry(commands, skins, content, key, panel);
    let buttons = row(commands, layout);
    for (kind, caption, enabled) in [
        (
            Kind::Save,
            oteryn_client_ui::tr!("Save"),
            ready && panel.dirty() && diagram::current(panel).is_some_and(|r| r.draft_valid),
        ),
        (
            Kind::Reset,
            oteryn_client_ui::tr!("Reset"),
            ready && metadata.is_some_and(|r| r.removal_permitted),
        ),
        (
            Kind::Refresh,
            oteryn_client_ui::tr!("Refresh"),
            panel.selected && panel.pending.is_none(),
        ),
        (
            Kind::Retry,
            oteryn_client_ui::tr!("Retry"),
            panel.retry.is_some() && panel.pending.is_none() && panel.diagram.pending.is_none(),
        ),
        (Kind::Close, oteryn_client_ui::tr!("Close"), true),
    ] {
        button(
            commands,
            skins,
            buttons,
            Control { key, kind },
            caption,
            enabled,
        );
    }
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            column_gap: px(8.),
            row_gap: px(4.),
            flex_wrap: FlexWrap::Wrap,
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
pub(super) fn label(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
) {
    let entity = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(entity);
}
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    control: Control,
    caption: &str,
    enabled: bool,
) -> Entity {
    let entity = action_button(commands, skins, parent, caption, enabled);
    commands
        .entity(entity)
        .try_insert(control)
        .observe(activate);
    entity
}
pub(super) fn action_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    caption: &str,
    enabled: bool,
) -> Entity {
    let width = (caption.chars().count() as f32 * 7. + 12.).clamp(100., 194.);
    let mut entity = commands.spawn(source::button(skins.buttons.clone(), width));
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.id();
    let text = commands
        .spawn(source::button_caption(caption, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
    entity
}
