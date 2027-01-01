//! The item summary: check boxes of the places, live search, and the list or the grid.
use super::{
    Control, CyclopediaCharacterPanel, HoldingsSearch, Kind, Places, Skins,
    draw::{Draw, grey, value_ink},
    place_switched,
    widgets::{Scene, localized, sized_button},
};
use crate::bevy_shell::game_ui::{
    cyclopedia_frame::comma,
    parts::{Picture, Tile, check_box, tile},
};
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui::InteractionDisabled};
use oteryn_client_runtime::cyclopedia_character::items::{Location, Row, filtered};
use oteryn_client_ui::cyclopedia_character::ItemSummary;
use oteryn_client_ui_bevy as source;

pub(super) const PLACES: [Location; 4] = [
    Location::Inventory,
    Location::Depot,
    Location::Stash,
    Location::Inbox,
];

/// The width of the last column.
const AMOUNT: f32 = 131.;

pub(super) fn editor(commands: &mut Commands, skins: &Skins, search: &str) -> Entity {
    let mut text = bevy::text::EditableText::new(search);
    text.max_characters = Some(filtered::MAX_SEARCH_BYTES);
    commands
        .spawn((
            HoldingsSearch,
            bevy::ui_widgets::TextInput,
            bevy::input_focus::tab_navigation::TabIndex(0),
            text,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            sheet::styled(
                "cyclopedia.holdings.input",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id()
}

/// The row of filters above the items.
pub(super) fn filters(
    draw: &mut Draw,
    parent: Entity,
    control: Control,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) {
    let disabled = !panel.holdings_selected || panel.target.is_some();
    let bar = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.holdings.filters",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    draw.commands
        .entity(bar)
        .try_insert(source::frame(draw.skins.inset.clone(), [1.; 4]));
    let places = draw.node(
        bar,
        sheet::styled(
            "cyclopedia.holdings.places",
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::auto(3),
                grid_template_rows: RepeatedGridTrack::px(2, 20.),
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    let labels = [
        localized("Inventory", "Ekwipunek"),
        localized("Depot", "Depozyt"),
        localized("Supply Stash", "Schowek"),
        localized("Inbox", "Skrzynka"),
    ];
    // The stash stands under the depot.
    let cells = [(1, 1), (2, 1), (2, 2), (3, 1)];
    let shown = PLACES.into_iter().zip(labels).zip(scene.checked);
    for (((place, label), checked), (column, line)) in shown.zip(cells) {
        let choice = check_box(draw.commands, draw.skins, places, label, checked);
        draw.commands
            .entity(choice)
            .try_insert(Control {
                kind: Kind::HoldingsLocation(place),
                ..control
            })
            .observe(place_switched)
            .entry::<Node>()
            .and_modify(move |mut node| {
                node.grid_column = GridPlacement::start(column);
                node.grid_row = GridPlacement::start(line);
            });
        if disabled {
            draw.commands.entity(choice).try_insert(InteractionDisabled);
        }
    }
    let space = draw.node(
        bar,
        sheet::styled(
            "cyclopedia.holdings.space",
            Node {
                flex_grow: 1.,
                ..default()
            },
        ),
    );
    draw.commands.entity(space).try_insert(Pickable::IGNORE);
    let field = draw.node(
        bar,
        sheet::styled(
            "cyclopedia.holdings.search",
            Node {
                flex_shrink: 0.,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    draw.commands
        .entity(field)
        .try_insert(source::frame(draw.skins.inset.clone(), [1.; 4]));
    if let Some(editor) = scene.editor {
        if disabled {
            draw.commands.entity(editor).try_insert(InteractionDisabled);
        } else {
            draw.commands
                .entity(editor)
                .try_remove::<InteractionDisabled>();
        }
        draw.commands.entity(field).add_child(editor);
    }
    let options = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.holdings.options",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ),
    );
    sized_button(
        draw.commands,
        draw.skins,
        options,
        Control {
            kind: Kind::HoldingsLayout,
            ..control
        },
        if scene.grid {
            localized("Show as List", "Pokaż jako listę")
        } else {
            localized("Show as Grid", "Pokaż jako siatkę")
        },
        !panel.selected,
        110.,
    );
}

/// The name the server sent, else the readable end of the item's key.
pub(super) fn name(items: &ItemSummary, key: &str) -> String {
    items.names.get(key).map_or_else(
        || {
            key.rsplit(['/', '.', ':'])
                .next()
                .unwrap_or_default()
                .replace('_', " ")
        },
        String::clone,
    )
}

fn amount(row: &Row, counted: Places) -> u64 {
    row.quantities
        .iter()
        .zip(counted)
        .filter(|(_, counted)| *counted)
        .fold(0, |sum, (amount, _)| sum.saturating_add(*amount))
}

/// The items of the checked places. Returns whether there is one.
pub(super) fn rows(
    draw: &mut Draw,
    parent: Entity,
    panel: &CyclopediaCharacterPanel,
    scene: &Scene,
) -> bool {
    let items = &panel.items;
    let rows: Vec<_> = items
        .rows()
        .into_iter()
        .map(|row| (row, amount(row, scene.counted)))
        .filter(|(_, amount)| *amount > 0)
        .collect();
    if rows.is_empty() {
        return false;
    }
    if scene.grid {
        grid(draw, parent, items, &rows);
        return true;
    }
    let head = draw.table_row(parent, 1, px(16.));
    draw.cell(head, localized("Name", "Nazwa"), Val::Auto, grey(247));
    draw.cell(head, localized("Amount", "Ilość"), px(AMOUNT), grey(247));
    for (index, (row, amount)) in rows.into_iter().enumerate() {
        let line = draw.table_row(parent, index, px(36.));
        let shown = Tile {
            picture: picture_of(row, amount),
            ..default()
        };
        tile(draw.commands, draw.skins, line, shown);
        let name = name(items, &row.definition);
        draw.cell(line, name, Val::Auto, value_ink());
        draw.cell(line, comma(amount), px(AMOUNT), value_ink());
    }
    true
}

fn picture_of(row: &Row, amount: u64) -> Picture {
    Picture::item_key(&row.definition, u32::try_from(amount).unwrap_or(u32::MAX))
}

fn grid(draw: &mut Draw, parent: Entity, items: &ItemSummary, rows: &[(&Row, u64)]) {
    let grid = draw.node(
        parent,
        sheet::styled(
            "cyclopedia.holdings",
            Node {
                display: Display::Grid,
                width: percent(100.),
                grid_template_columns: vec![RepeatedGridTrack::px(
                    GridTrackRepetition::AutoFill,
                    34.,
                )],
                ..default()
            },
        ),
    );
    draw.commands
        .entity(grid)
        .try_insert(Name::new("cyclopedia.holdings"));
    for (row, amount) in rows {
        let shown = Tile {
            picture: picture_of(row, *amount),
            count: *amount,
            hover: format!("{}\n{}", name(items, &row.definition), comma(*amount)),
            ..default()
        };
        tile(draw.commands, draw.skins, grid, shown);
    }
}
