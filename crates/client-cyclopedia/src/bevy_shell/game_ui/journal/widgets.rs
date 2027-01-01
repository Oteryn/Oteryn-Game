use super::*;
use crate::bevy_shell::game_ui::parts::{self, LocalPicture};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::window_drag::DraggableDialog;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{Button, ScrollArea, TextInput},
};
use oteryn_client_ui::quest_log::QuestPanel;
#[derive(Clone, Copy)]
pub struct Widgets {
    /// The window, which goes when the tab changes.
    pub root: Entity,
    pub search: Entity,
    /// The quests, or the list of spells.
    pub rows: Entity,
    /// The missions, or the details of the spell.
    pub missions: Entity,
}
pub fn build(
    commands: &mut Commands,
    skin: &Skins,
    overlay: Entity,
    key: Key,
    quest: &QuestPanel,
) -> Widgets {
    let root = commands
        .spawn((
            DraggableDialog,
            TabGroup {
                order: 2,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
            sheet::styled(
                "journal.window",
                Node {
                    max_width: percent(96.),
                    max_height: percent(94.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(overlay).add_child(root);
    source::dialog_caption(
        commands,
        root,
        labels::caption("Quest Log"),
        skin.font.clone(),
    );
    let content = commands
        .spawn(sheet::styled(
            "journal.content",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(content);
    let left = pane(commands, skin, content, ("journal.lines", "Quest Lines"));
    let right = pane(commands, skin, content, ("journal.missions", "Missions"));
    let rows = scroll(commands, left, true, 0);
    let options = row(commands, left);
    option(commands, skin, options, key, Kind::Sort);
    let search_row = row(commands, left);
    let search = field(
        commands,
        skin,
        search_row,
        Field::Search,
        &quest.list_search,
        512,
    );
    for (kind, label) in [(Kind::Search, "Search"), (Kind::Refresh, "Refresh")] {
        action(commands, skin, search_row, key, kind, label, 43.);
    }
    // Tibia's two lines of filters below the search.
    let filters = row(commands, left);
    option(commands, skin, filters, key, Kind::Completed);
    let marks = row(commands, left);
    for (parent, kind, label) in [
        (filters, Kind::ShowHidden, "Toggle hidden quests"),
        (marks, Kind::Pin, "Pin / unpin selected quest"),
        (marks, Kind::HideQuest, "Hide / restore selected quest"),
    ] {
        action(commands, skin, parent, key, kind, label, 154.);
    }
    let hint = commands
        .spawn(source::text(
            labels::caption("Search quest ID or known mission text"),
            source::font(skin.font.clone(), true),
        ))
        .id();
    commands.entity(left).add_child(hint);
    let missions = scroll(commands, right, false, 1);
    let description = scroll(commands, right, true, 2);
    let detail = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            Detail,
        ))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "journal.description.text",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(description).add_child(detail);
    let tracker = scroll(commands, right, true, 3);
    let text = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            Tracker,
        ))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "journal.tracker.text",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(tracker).add_child(text);
    let controls = row(commands, right);
    action(
        commands,
        skin,
        controls,
        key,
        Kind::Track,
        if quest.state.mission_tracking {
            "Track / Untrack mission"
        } else {
            "Track / Untrack quest"
        },
        86.,
    );
    let status = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            Status,
        ))
        .try_insert((
            TextLayout::default(),
            sheet::styled(
                "journal.status",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    align_self: AlignSelf::Center,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(controls).add_child(status);
    separator(commands, root);
    let footer = row(commands, root);
    commands
        .entity(footer)
        .try_insert(Name::new("journal.footer"));
    let clean = if quest.state.mission_tracking {
        "Remove completed tracked missions"
    } else {
        "Remove completed tracked quests"
    };
    for (kind, label) in [
        (Kind::ClearTracker, "Clear tracker"),
        (Kind::CleanTracker, clean),
        (Kind::Quests, "Quest Log"),
        (Kind::Spells, "Spells"),
    ] {
        action(commands, skin, footer, key, kind, label, 86.);
    }
    commands.spawn((
        sheet::styled(
            "journal.footer.space",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
        ChildOf(footer),
    ));
    action(commands, skin, footer, key, Kind::Close, "Close", 43.);
    Widgets {
        root,
        search,
        rows,
        missions,
    }
}
/// One of the two equal framed halves, with its title in the frame's head.
fn pane(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (name, title): (&'static str, &str),
) -> Entity {
    let pane = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                name,
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    source::dialog_caption(commands, pane, labels::caption(title), skin.font.clone());
    pane
}
/// A button whose caption shows its current choice.
fn option(commands: &mut Commands, skin: &Skins, parent: Entity, key: Key, kind: Kind) {
    let sort = matches!(kind, Kind::Sort);
    let width = if sort { 200. } else { 154. };
    let button = action(commands, skin, parent, key, kind, "", width);
    if sort {
        commands.entity(button).observe(sort_menu);
    }
    commands.spawn((
        source::button_caption("", skin.font.clone()),
        FilterCaption(kind),
        ChildOf(button),
    ));
}
fn separator(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        sheet::styled(
            "journal.separator",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
        sheet::background("journal.separator"),
        sheet::border_color("journal.separator"),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(parent),
    ));
}
pub fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = commands
        .spawn(sheet::styled(
            "journal.row",
            Node {
                width: percent(100.),
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(row);
    row
}
fn scroll(commands: &mut Commands, parent: Entity, grow: bool, role: u32) -> Entity {
    let scroll = commands
        .spawn((
            ScrollArea,
            sheet::background("journal.list"),
            sheet::border_color("journal.list"),
            crate::bevy_shell::game_ui::dialog::RememberScroll("journal", role),
            sheet::styled(
                "journal.list",
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_basis: if grow { px(0.) } else { Val::Auto },
                    flex_grow: if role == 2 {
                        2.
                    } else if grow {
                        1.
                    } else {
                        0.
                    },
                    // Tibia's list of missions is 200 high however few there are.
                    height: if grow { Val::Auto } else { px(200.) },
                    flex_shrink: 1.,
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(scroll);
    scroll
}
pub const DONE: LocalPicture = LocalPicture::whole("images/icon-yes.png", 12, 9);
pub fn rows(commands: &mut Commands, skin: &Skins, parent: Entity, key: Key, rows: &[model::Row]) {
    for (index, row) in rows.iter().enumerate() {
        let kind = match row.id {
            model::RowId::Quest(id) => Kind::Quest(id),
            model::RowId::Mission(q, m) => Kind::Mission(q, m),
        };
        let button = commands
            .spawn((
                Button,
                TabIndex(0),
                Action { key, kind },
                sheet::styled(
                    "journal.entry",
                    Node {
                        width: percent(100.),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                BackgroundColor(if row.selected {
                    Color::srgb_u8(88, 85, 75)
                } else if index % 2 == 1 {
                    Color::srgb_u8(52, 52, 51)
                } else {
                    Color::NONE
                }),
            ))
            .observe(activate)
            .id();
        if row.selected {
            commands.entity(button).try_insert(Checked);
        }
        // The column of the check marks is there in every line.
        let mark = commands
            .spawn((
                sheet::styled(
                    "journal.entry.mark",
                    Node {
                        flex_shrink: 0.,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ),
                ChildOf(button),
            ))
            .id();
        if row.completed {
            parts::icon(commands, skin, mark, DONE, 12.);
        }
        let label = commands
            .spawn(source::text(
                &row.label,
                source::font(skin.font.clone(), false),
            ))
            .try_insert((
                TextLayout::default(),
                sheet::styled(
                    "journal.entry.text",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        min_width: px(0.),
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(button).add_child(label);
        commands.entity(parent).add_child(button);
    }
}
pub fn action(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    label: &str,
    width: f32,
) -> Entity {
    let button = commands
        .spawn((
            source::button(skin.buttons.clone(), width),
            Action { key, kind },
        ))
        .try_insert(sheet::styled(
            "journal.button",
            Node {
                min_width: px(width),
                max_width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .observe(activate)
        .id();
    if !label.is_empty() {
        let text = commands
            .spawn(source::button_caption(
                labels::caption(label),
                skin.font.clone(),
            ))
            .id();
        commands.entity(button).add_child(text);
    }
    commands.entity(parent).add_child(button);
    button
}
fn field(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    field: Field,
    value: &str,
    limit: usize,
) -> Entity {
    let frame = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "journal.field",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    ..default()
                },
            ),
        ))
        .id();
    let mut editable = EditableText::new(value);
    editable.max_characters = Some(limit);
    let entity = commands
        .spawn((
            field,
            TextInput,
            editable,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            sheet::styled(
                "journal.field.text",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(frame).add_child(entity);
    commands.entity(parent).add_child(frame);
    entity
}
