//! The areas of `magicalArchives.otui` in the body of the Cyclopedia window.
use super::{detail::Detail, *};
use crate::bevy_shell::game_ui::{
    cyclopedia_frame,
    cyclopedia_navigation::Subject,
    parts::{Cells, ListSpec, SearchSpec, check_box, combo, list, search},
    spell_art,
};
use crate::bevy_shell::ui::sheet;
use crate::play::feature_0287_actor_spell_catalog::view::SPELLBOOK_GROUPS;
use bevy::{input_focus::tab_navigation::TabGroup, text::LineBreak, ui_widgets::ScrollArea};
use std::time::Duration;

/// OTClient's left column, its rows and its gaps.
const LEFT: f32 = 180.;
const ROW: f32 = 20.;
const GAP: f32 = 6.;

fn grey(value: u8) -> Color {
    Color::srgb_u8(value, value, value)
}

fn node(commands: &mut Commands, parent: Entity, node: impl Bundle) -> Entity {
    commands.spawn((node, ChildOf(parent))).id()
}

fn text(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str, ink: u8) -> Entity {
    commands
        .spawn((
            source::text(value, source::font(skin.font.clone(), false)),
            ChildOf(parent),
        ))
        .try_insert((
            TextColor(grey(ink)),
            TextLayout::linebreak(LineBreak::WordOrCharacter),
        ))
        .id()
}

/// A sunken column with its title.
fn section(commands: &mut Commands, skin: &Skins, parent: Entity, title: &str) -> Entity {
    let area = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "archive.section",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(GAP),
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let head = node(
        commands,
        area,
        sheet::styled(
            "archive.section.head",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    text(commands, skin, head, labels::caption(title), 192);
    area
}

fn line(commands: &mut Commands, parent: Entity) -> Entity {
    node(
        commands,
        parent,
        sheet::styled(
            "archive.line",
            Node {
                width: percent(100.),
                min_height: px(ROW),
                flex_shrink: 0.,
                column_gap: px(GAP),
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    )
}

fn options(names: impl Iterator<Item = &'static str>) -> Vec<String> {
    names.map(|name| labels::caption(name).to_owned()).collect()
}

fn choice(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (control, name): (Control, &'static str),
    (options, selected): (Vec<String>, usize),
    width: f32,
) {
    let entity = combo(commands, skin, parent, options, selected, width);
    commands
        .entity(entity)
        .try_insert((control, Name::new(name)))
        .observe(picked);
}

pub fn build(
    commands: &mut Commands,
    skin: &Skins,
    overlay: Entity,
    key: Key,
    book: &SpellbookState,
    panel: &Panel,
) -> widgets::Widgets {
    let window = cyclopedia_frame::panel(
        commands,
        skin,
        overlay,
        key.generation,
        (Subject::MagicalArchive, None),
    );
    // The overlay of the journal has no group of its own.
    commands.entity(window.panel).try_insert(TabGroup {
        order: 2,
        modal: true,
    });
    let content = node(
        commands,
        window.body,
        sheet::styled(
            "archive.content",
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                ..default()
            },
        ),
    );
    let column = |width: Val, grow: f32| Node {
        width,
        flex_grow: grow,
        flex_shrink: 0.,
        flex_basis: if grow > 0. { px(0.) } else { Val::Auto },
        min_width: px(0.),
        height: percent(100.),
        flex_direction: FlexDirection::Column,
        row_gap: px(GAP),
        ..default()
    };
    let left = node(commands, content, column(px(LEFT), 0.));
    let right = node(commands, content, column(Val::Auto, 1.));
    let filters = Filters::of(book, panel, &Archive::default());

    let choose = section(commands, skin, left, "Select Spell");
    choice(
        commands,
        skin,
        choose,
        (Control::Vocation, "archive.vocation"),
        (
            options(VOCATIONS.iter().map(|vocation| vocation.0)),
            filters.vocation,
        ),
        LEFT - 12.,
    );
    let rows = list(
        commands,
        choose,
        ListSpec {
            cells: Cells::Rows(ROW),
            count: 0,
            selected: None,
            remember: None,
        },
    );
    commands
        .entity(rows)
        .try_insert(Name::new("archive.spells"))
        .observe(fill)
        .observe(chosen);
    let server = book.selected;
    let field = search(
        commands,
        skin,
        choose,
        SearchSpec {
            text: if server {
                &book.filter.search
            } else {
                &panel.filter
            },
            max: SEARCH,
            // The server answers each search of the spellbook.
            rest: Duration::from_millis(if server { 350 } else { 0 }),
            ..default()
        },
    );
    commands
        .entity(field)
        .try_insert((Field::Search, Name::new("archive.search")))
        .observe(searched);

    let shown = section(commands, skin, right, "Spell / Rune Information");
    let details = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "archive.details",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(shown),
        ))
        .id();
    let boxes = line(commands, right);
    let button = widgets::action(
        commands,
        skin,
        boxes,
        key,
        Kind::MyVocation,
        "My vocation",
        96.,
    );
    commands
        .entity(button)
        .try_insert(Name::new("archive.my_vocation"));
    if server {
        choice(
            commands,
            skin,
            boxes,
            (Control::Premium, "archive.premium"),
            (options(PREMIUM.into_iter()), filters.premium),
            130.,
        );
    }
    let groups = std::iter::once("All groups").chain(SPELLBOOK_GROUPS.iter().skip(1).copied());
    choice(
        commands,
        skin,
        boxes,
        (Control::Group, "archive.group"),
        (options(groups), filters.group),
        130.,
    );
    let ticks = line(commands, right);
    for (control, name, title, checked) in [
        (
            Control::Learned,
            "archive.learned",
            "Learned only",
            filters.learned,
        ),
        (
            Control::Castable,
            "archive.castable",
            "Only castable level",
            filters.castable,
        ),
    ] {
        let tick = check_box(commands, skin, ticks, labels::caption(title), checked);
        commands
            .entity(tick)
            .try_insert((control, Name::new(name)))
            .observe(ticked);
    }
    let use_it = line(commands, right);
    widgets::action(commands, skin, use_it, key, Kind::Cast, "Cast", 64.);
    for slot in 0..4 {
        let caption = format!("Slot {}", slot + 1);
        widgets::action(
            commands,
            skin,
            use_it,
            key,
            Kind::Assign(slot),
            &caption,
            64.,
        );
    }
    let status = text(commands, skin, window.body, "", 192);
    commands.entity(status).try_insert(Status);
    let validation = text(commands, skin, window.body, "", 192);
    commands.entity(validation).try_insert(Validation);
    widgets::Widgets {
        root: window.panel,
        search: field,
        rows,
        missions: details,
    }
}

/// A line of the spell list.
pub(super) fn row(commands: &mut Commands, skin: &Skins, cell: Entity, name: &str) {
    let area = node(
        commands,
        cell,
        sheet::styled(
            "archive.spell",
            Node {
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    commands.entity(area).try_insert(Pickable::IGNORE);
    commands
        .spawn((
            source::text(name, source::font(skin.font.clone(), false)),
            ChildOf(area),
        ))
        .try_insert(TextColor(grey(192)));
}

pub(super) fn detail(
    commands: &mut Commands,
    skin: &Skins,
    assets: &AssetServer,
    area: Entity,
    detail: Option<&Detail>,
) {
    let Some(detail) = detail else {
        let middle = node(
            commands,
            area,
            sheet::styled(
                "archive.hint",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        let hint = labels::caption("select a spell to view detailed information.");
        text(commands, skin, middle, hint, 144);
        return;
    };
    let head = node(
        commands,
        area,
        sheet::styled(
            "archive.detail.head",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    if let Some(cell) = detail.icon {
        commands.spawn((
            spell_art::image(assets, cell),
            sheet::styled(
                "archive.icon",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(head),
        ));
    }
    let names = node(
        commands,
        head,
        sheet::styled(
            "archive.detail.names",
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ),
    );
    text(commands, skin, names, &detail.name, 246);
    if !detail.words.is_empty() {
        text(commands, skin, names, &format!("'{}'", detail.words), 192);
    }
    for (title, value) in &detail.rows {
        let row = node(
            commands,
            area,
            sheet::styled(
                "archive.detail.row",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        );
        let caption = text(
            commands,
            skin,
            row,
            &format!("{}:", labels::caption(title)),
            144,
        );
        commands.entity(caption).try_insert(sheet::styled(
            "archive.detail.caption",
            Node {
                flex_shrink: 0.,
                ..default()
            },
        ));
        let value = text(commands, skin, row, value, 192);
        commands.entity(value).try_insert(sheet::styled(
            "archive.detail.value",
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                ..default()
            },
        ));
    }
    if !detail.note.is_empty() {
        let note = text(commands, skin, area, &detail.note, 192);
        commands.entity(note).try_insert(sheet::styled(
            "archive.detail.note",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ));
    }
}
