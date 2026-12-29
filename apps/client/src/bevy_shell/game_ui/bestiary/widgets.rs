//! The window of both pages and the small widgets they share.
use super::*;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};

/// The parts of the window that stay while its pages change.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shell {
    pub root: Entity,
    pub body: Entity,
    pub pager: Entity,
    pub notice: Entity,
}

pub(in crate::bevy_shell::game_ui) const GREY: Color = Color::srgb_u8(192, 192, 192);
pub(in crate::bevy_shell::game_ui) const RED: Color = Color::srgb_u8(211, 60, 60);

pub(in crate::bevy_shell::game_ui) fn node(
    commands: &mut Commands,
    parent: Entity,
    node: Node,
) -> Entity {
    commands
        .spawn((node, Pickable::IGNORE, ChildOf(parent)))
        .id()
}

pub(in crate::bevy_shell::game_ui) fn row(gap: f32) -> Node {
    Node {
        column_gap: px(gap),
        flex_shrink: 0.,
        ..default()
    }
}
pub(in crate::bevy_shell::game_ui) fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        flex_shrink: 0.,
        ..default()
    }
}

/// A sunken field of the window.
pub(in crate::bevy_shell::game_ui) fn framed(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    layout: Node,
) -> Entity {
    let id = node(commands, parent, layout);
    commands
        .entity(id)
        .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    id
}

/// One line of text.
pub(in crate::bevy_shell::game_ui) fn label(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
    color: Color,
) -> Entity {
    commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            ChildOf(parent),
        ))
        .try_insert((TextColor(color), TextLayout::no_wrap(), Pickable::IGNORE))
        .id()
}

/// Text that breaks into lines at the width of its parent.
pub(in crate::bevy_shell::game_ui) fn paragraph(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
) -> Entity {
    let id = label(commands, skins, parent, value, GREY);
    commands.entity(id).try_insert((
        TextLayout::default(),
        Node {
            max_width: percent(100.),
            ..default()
        },
    ));
    id
}

/// A button of this width with a caption.
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (caption, width): (&str, f32),
    act: Act,
    disabled: bool,
) -> Entity {
    let id = commands
        .spawn((
            Does(act),
            source::button(skins.buttons.clone(), width),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    if !caption.is_empty() {
        commands.spawn((
            source::button_caption(caption, skins.font.clone()),
            ChildOf(id),
        ));
    }
    if disabled {
        commands.entity(id).try_insert(InteractionDisabled);
    }
    id
}

/// A whole card the player can click.
pub(super) fn card(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    size: Vec2,
    act: Option<Act>,
) -> Entity {
    let id = framed(
        commands,
        skins,
        parent,
        Node {
            width: px(size.x),
            height: px(size.y),
            padding: px(3.).all(),
            ..column(0.)
        },
    );
    if let Some(act) = act {
        commands
            .entity(id)
            .try_insert((
                Does(act),
                bevy::ui_widgets::Button,
                bevy::picking::hover::Hovered::default(),
                TabIndex(0),
                Pickable::default(),
            ))
            .observe(activate);
    }
    id
}

/// The line at the top of a card or panel, in its middle.
pub(in crate::bevy_shell::game_ui) fn heading(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: &str,
) {
    let line = node(
        commands,
        parent,
        Node {
            width: percent(100.),
            height: px(16.),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            flex_shrink: 0.,
            ..default()
        },
    );
    label(commands, skins, line, value, GREY);
}

pub(super) fn search_text(text: &str) -> EditableText {
    let mut editor = EditableText::new(text);
    editor.max_characters = Some(80);
    editor
}

pub(super) fn shell(
    commands: &mut Commands,
    skins: &Skins,
    generation: u64,
    charms: bool,
) -> Shell {
    use crate::bevy_shell::game_ui::cyclopedia_navigation::{Subject, bar};
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("bestiary"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .observe(answered)
        .id();
    let window = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(super::super::otui::CYCLOPEDIA[0]),
                height: px(super::super::otui::CYCLOPEDIA[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(34.),
                    bottom: px(8.),
                    left: px(14.),
                    right: px(14.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let (title, subject) = if charms {
        (localized("Charms", "Amulety"), Subject::Charms)
    } else {
        (localized("Bestiary", "Bestiariusz"), Subject::Bestiary)
    };
    source::dialog_caption(commands, window, title, skins.font.clone());
    bar(commands, skins, window, generation, subject);
    let body = node(
        commands,
        window,
        Node {
            width: percent(100.),
            flex_grow: 1.,
            flex_shrink: 1.,
            min_height: px(0.),
            ..column(5.)
        },
    );
    let line = node(
        commands,
        window,
        Node {
            width: percent(100.),
            height: px(14.),
            overflow: Overflow::clip(),
            flex_shrink: 0.,
            ..default()
        },
    );
    let notice = label(commands, skins, line, "", GREY);
    let bottom = node(
        commands,
        window,
        Node {
            width: percent(100.),
            height: px(20.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::End,
            ..row(2.)
        },
    );
    let pager = node(
        commands,
        bottom,
        Node {
            position_type: PositionType::Absolute,
            width: percent(100.),
            height: px(20.),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    if !charms {
        let field = parts::search(
            commands,
            skins,
            bottom,
            parts::SearchSpec {
                width: px(130.),
                ..default()
            },
        );
        commands
            .entity(field)
            .try_insert(CreatureSearch)
            .observe(typed_creature);
        let find = button(
            commands,
            skins,
            bottom,
            (localized("Search", "Szukaj"), 40.),
            Act::Find,
            true,
        );
        commands.entity(find).try_insert(FindButton);
    }
    let close = (localized("Close", "Zamknij"), 45.);
    button(commands, skins, bottom, close, Act::Close, false);
    Shell {
        root,
        body,
        pager,
        notice,
    }
}

/// Draws the page into the shell and returns the search of a charm's creatures, if it has one.
pub(super) fn page(
    commands: &mut Commands,
    skins: &Skins,
    shell: Shell,
    model: &model::Model,
    (view, targets, picked): (&View, usize, Option<usize>),
) -> Option<Entity> {
    match model {
        model::Model::Grid(grid) => {
            pages::grid(commands, skins, shell.body, grid);
            pages::pager(
                commands,
                skins,
                shell.pager,
                (grid.page, grid.pages),
                grid.back,
            );
            None
        }
        model::Model::Detail(detail) => {
            detail::page(commands, skins, shell.body, detail);
            pages::pager(commands, skins, shell.pager, (0, 1), true);
            None
        }
        model::Model::Charms(charms) => Some(charm_page::page(
            commands,
            skins,
            shell.body,
            charms,
            (view, targets, picked),
        )),
    }
}
