//! The window of both pages and the small widgets they share.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::input_focus::tab_navigation::TabIndex;

/// The parts of the window that stay while its pages change.
#[derive(Clone, Copy, Debug)]
pub struct Shell {
    pub root: Entity,
    pub body: Entity,
    pub pager: Entity,
    pub notice: Entity,
}

pub const GREY: Color = Color::srgb_u8(192, 192, 192);
pub const RED: Color = Color::srgb_u8(211, 60, 60);

pub fn node(commands: &mut Commands, parent: Entity, node: impl Bundle) -> Entity {
    commands
        .spawn((node, Pickable::IGNORE, ChildOf(parent)))
        .id()
}

pub fn row(gap: f32) -> Node {
    Node {
        column_gap: px(gap),
        flex_shrink: 0.,
        ..default()
    }
}
pub fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        flex_shrink: 0.,
        ..default()
    }
}

/// A sunken field of the window.
pub fn framed(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    layout: impl Bundle,
) -> Entity {
    let id = node(commands, parent, layout);
    commands
        .entity(id)
        .try_insert(source::frame(skins.inset.clone(), [1.; 4]));
    id
}

/// One line of text.
pub fn label(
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
        sheet::styled(
            "bestiary.paragraph",
            Node {
                max_width: percent(100.),
                ..default()
            },
        ),
    ));
    id
}

/// A button of this width with a caption.
pub fn button(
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
pub fn card(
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
        sheet::styled(
            "bestiary.tile",
            Node {
                width: px(size.x),
                height: px(size.y),
                ..column(0.)
            },
        ),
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
pub fn heading(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) {
    let line = node(
        commands,
        parent,
        sheet::styled(
            "bestiary.heading",
            Node {
                width: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    label(commands, skins, line, value, GREY);
}

/// Writes the notice of a page; without a text it takes no space.
pub fn show_notice(commands: &mut Commands, notice: Entity, text: String) {
    let display = if text.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    commands
        .entity(notice)
        .try_insert(Text::new(text))
        .entry::<Node>()
        .and_modify(move |mut node| node.display = display);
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
    use crate::bevy_shell::game_ui::{
        cyclopedia_frame::frame, cyclopedia_navigation::Subject, cyclopedia_tracker,
    };
    let subject = if charms {
        Subject::Charms
    } else {
        Subject::Bestiary
    };
    let frame = frame(commands, skins, "bestiary", generation, (subject, None));
    commands.entity(frame.overlay).observe(answered);
    if !charms {
        cyclopedia_tracker::toggle_button(commands, skins, frame.footer, generation);
    }
    let window = node(
        commands,
        frame.body,
        sheet::styled(
            "bestiary.content",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                ..column(0.)
            },
        ),
    );
    let body = node(
        commands,
        window,
        sheet::styled(
            "bestiary.body",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_shrink: 1.,
                min_height: px(0.),
                ..column(0.)
            },
        ),
    );
    let line = node(
        commands,
        window,
        sheet::styled(
            "bestiary.notice",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
    );
    let notice = paragraph(commands, skins, line, "");
    show_notice(commands, notice, String::new());
    let bottom = node(
        commands,
        window,
        sheet::styled(
            "bestiary.paging",
            Node {
                // The charms have no pages and no search.
                display: if charms { Display::None } else { Display::Flex },
                width: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::End,
                ..row(0.)
            },
        ),
    );
    commands
        .entity(bottom)
        .try_insert(Name::new("bestiary.paging"));
    let pager = node(
        commands,
        bottom,
        sheet::styled(
            "bestiary.pager",
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    if !charms {
        let field = parts::search(
            commands,
            skins,
            bottom,
            parts::SearchSpec {
                width: px(150.),
                clear: true,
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
            (localized("Search", "Szukaj"), 43.),
            Act::Find,
            true,
        );
        commands.entity(find).try_insert(FindButton);
    }
    Shell {
        root: frame.overlay,
        body,
        pager,
        notice,
    }
}

/// Draws the page into the shell and returns the search of a charm's creatures, if it has one.
pub fn page(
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
