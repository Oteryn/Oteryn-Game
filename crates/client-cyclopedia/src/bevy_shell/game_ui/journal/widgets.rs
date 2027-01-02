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
            sheet::named("journal.window"),
        ))
        .id();
    commands.entity(overlay).add_child(root);
    source::dialog_caption(
        commands,
        root,
        labels::caption("Quest Log"),
        skin.font.clone(),
    );
    let content = commands.spawn(sheet::named("journal.content")).id();
    commands.entity(root).add_child(content);
    let (left, _) = pane(commands, skin, content, ("journal.lines", "Quest Log"));
    // The right half has the name of the chosen quest.
    let (right, head) = pane(commands, skin, content, ("journal.missions", ""));
    commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            QuestTitle,
            ChildOf(head),
        ))
        .try_insert(sheet::text_color("journal.missions.title"));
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
    let hint = commands
        .spawn(source::text(
            labels::caption("Type to search"),
            source::font(skin.font.clone(), false),
        ))
        .try_insert((
            SearchHint,
            sheet::text_color("journal.field.hint"),
            sheet::named("journal.field.hint"),
        ))
        .id();
    commands.entity(search_row).add_child(hint);
    parts::clear_button(commands, skin, search_row, search);
    // Tibia's two check boxes below the search, each with its number of quests.
    for (kind, label, count, counted) in [
        (
            Kind::Completed,
            "Show completed",
            Count::Completed,
            "Quests completed:",
        ),
        (
            Kind::ShowHidden,
            "Show hidden",
            Count::Hidden,
            "Quests hidden:",
        ),
    ] {
        let line = row(commands, left);
        tick(commands, skin, line, (key, kind), label);
        commands.spawn((sheet::named("journal.footer.space"), ChildOf(line)));
        commands.spawn((
            source::text(
                labels::caption(counted),
                source::font(skin.font.clone(), false),
            ),
            ChildOf(line),
        ));
        commands.spawn((
            source::text("0", source::font(skin.font.clone(), false)),
            count,
            ChildOf(line),
        ));
    }
    let missions = scroll(commands, right, false, 1);
    let description = scroll(commands, right, true, 2);
    let detail = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            Detail,
        ))
        .try_insert((
            TextLayout::default(),
            sheet::named("journal.description.text"),
        ))
        .id();
    commands.entity(description).add_child(detail);
    let controls = row(commands, right);
    tick(
        commands,
        skin,
        controls,
        (key, Kind::Track),
        "Show in quest tracker",
    );
    let status = commands
        .spawn((
            source::text("", source::font(skin.font.clone(), false)),
            Status,
        ))
        .try_insert((TextLayout::default(), sheet::named("journal.status")))
        .id();
    commands.entity(controls).add_child(status);
    separator(commands, root);
    let footer = row(commands, root);
    commands
        .entity(footer)
        .try_insert(Name::new("journal.footer"));
    let tracker = (Kind::QuestTracker, "Quest Tracker");
    action(commands, skin, footer, key, tracker.0, tracker.1, 86.);
    commands.spawn((sheet::named("journal.footer.space"), ChildOf(footer)));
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
) -> (Entity, Entity) {
    let pane = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::named(name),
            ChildOf(parent),
        ))
        .id();
    let title = labels::caption(title);
    let head = source::dialog_caption(commands, pane, title, skin.font.clone());
    (pane, head)
}
/// A button whose caption shows its current choice.
fn option(commands: &mut Commands, skin: &Skins, parent: Entity, key: Key, kind: Kind) {
    let button = action(commands, skin, parent, key, kind, "", 200.);
    commands.entity(button).observe(sort_menu);
    commands.spawn((
        source::button_caption("", skin.font.clone()),
        FilterCaption(kind),
        ChildOf(button),
    ));
}
/// A check box that does `kind`; [`refresh_labels`] draws its mark.
fn tick(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (key, kind): (Key, Kind),
    label: &str,
) {
    let line = commands
        .spawn((
            Button,
            TabIndex(0),
            Action { key, kind },
            source::checkbox_row(false),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    commands.spawn((
        source::checkbox_indicator(skin.unchecked.clone()),
        Tick(kind),
        ChildOf(line),
    ));
    commands.spawn((
        source::text(
            labels::caption(label),
            source::font(skin.font.clone(), false),
        ),
        ChildOf(line),
    ));
}
fn separator(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        sheet::named("journal.separator"),
        sheet::background("journal.separator"),
        sheet::border_color("journal.separator"),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(parent),
    ));
}
pub fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = commands.spawn(sheet::named("journal.row")).id();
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
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(scroll);
    scroll
}
pub const DONE: LocalPicture = LocalPicture::whole("images/icon-yes.png", 12, 9);
const PIN: LocalPicture = LocalPicture::whole("images/icon-pin.png", 5, 8);
const EYE: LocalPicture = LocalPicture::whole("images/icon-show-small-on.png", 8, 7);
/// The eye and the pin at the right end of a quest: both on the chosen one, where they are
/// buttons, else the one that applies.
fn marks(commands: &mut Commands, skin: &Skins, line: Entity, key: Key, row: &model::Row) {
    for (kind, on, picture, label) in [
        (
            Kind::HideQuest,
            row.hidden,
            EYE,
            "Hide / restore selected quest",
        ),
        (Kind::Pin, row.pinned, PIN, "Pin / unpin selected quest"),
    ] {
        if !row.selected && !on {
            continue;
        }
        let place = commands
            .spawn((sheet::named("journal.entry.tool"), ChildOf(line)))
            .id();
        if row.selected {
            commands
                .entity(place)
                .try_insert((
                    Button,
                    Action { key, kind },
                    parts::HoverText(labels::caption(label).into()),
                ))
                .observe(activate);
        } else {
            commands.entity(place).try_insert(Pickable::IGNORE);
        }
        parts::exact(commands, skin, place, picture);
    }
}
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
                sheet::named("journal.entry"),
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
            .spawn((sheet::named("journal.entry.mark"), ChildOf(button)))
            .id();
        if row.completed {
            parts::icon(commands, skin, mark, DONE, 12.);
        }
        let label = commands
            .spawn(source::text(
                &row.label,
                source::font(skin.font.clone(), false),
            ))
            .try_insert((TextLayout::default(), sheet::named("journal.entry.text")))
            .id();
        if row.pinned {
            commands
                .entity(label)
                .try_insert(sheet::text_color("journal.entry.pinned"));
        }
        commands.entity(button).add_child(label);
        if let model::RowId::Quest(_) = row.id {
            marks(commands, skin, button, key, row);
        }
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
            sheet::named("journal.field"),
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
            sheet::named("journal.field.text"),
        ))
        .id();
    commands.entity(frame).add_child(entity);
    commands.entity(parent).add_child(frame);
    entity
}
