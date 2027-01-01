//! The scrolling lists of the window: categories, items and the offers of both sides.
use super::{
    super::parts::{self, Cells, FillCell, HoverText, List, ListSpec, Picture, Tile},
    state::{SIDES, limit, total},
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::ValueChange;
use oteryn_client_ui::market::{details::DepotCount, market::MarketRow};

pub(super) const NAME: usize = 0;
pub(super) const AMOUNT: usize = 1;
pub(super) const PRICE: usize = 2;
pub(super) const TOTAL: usize = 3;
pub(super) const STATUS: usize = 4;

/// OTClient's `game_market`: 16 px rows, 36 px items.
const ROW: f32 = 16.;
const ITEM: f32 = 36.;
/// A page is asked for this many rows before its end comes into view.
const AHEAD: usize = 8;
const GREY: Color = Color::srgb_u8(128, 128, 128);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    Categories,
    Items,
    Offers(usize),
}

/// The columns with their widths; the first one takes the rest of the table. The original gives a
/// price 85 pixels and the state 70, beside the end date that our server does not send; ours are
/// wider so that high prices and the Polish states are not cut off.
pub(super) fn columns(view: MarketView) -> &'static [(usize, &'static str, f32)] {
    match view {
        MarketView::Browse => &[
            (AMOUNT, "Amount", 130.),
            (PRICE, "Piece Price", 130.),
            (TOTAL, "Total Price", 130.),
        ],
        MarketView::Own => &[
            (NAME, "Item", 100.),
            (AMOUNT, "Amount", 60.),
            (PRICE, "Piece Price", 110.),
            (TOTAL, "Total Price", 110.),
        ],
        MarketView::History => &[
            (NAME, "Item", 100.),
            (AMOUNT, "Amount", 60.),
            (PRICE, "Piece Price", 110.),
            (TOTAL, "Total Price", 110.),
            (STATUS, "Status", 90.),
        ],
    }
}

/// Two pixels before the text of a cell and five behind it.
pub(in crate::bevy_shell::game_ui) const CELL: UiRect = UiRect {
    left: Val::Px(2.),
    right: Val::Px(5.),
    top: Val::ZERO,
    bottom: Val::ZERO,
};
/// Whether the column holds numbers, which stand at its right end.
pub fn number(column: usize) -> bool {
    matches!(column, AMOUNT | PRICE | TOTAL)
}

pub(in crate::bevy_shell::game_ui) fn column(width: f32, first: bool) -> Node {
    Node {
        width: px(width),
        flex_grow: if first { 1. } else { 0. },
        flex_shrink: 1.,
        min_width: px(0.),
        overflow: Overflow::clip(),
        ..default()
    }
}

/// A list that stays through redraws and fills its rows again only for other content.
pub fn list(
    commands: &mut Commands,
    drafts: &mut Drafts,
    parent: Entity,
    (table, number): (Table, u32),
    count: usize,
    selected: Option<usize>,
    content: &impl std::fmt::Debug,
) {
    let height = if table == Table::Items { ITEM } else { ROW };
    let (entity, changed) = drafts.keep_stamped(
        commands,
        parent,
        DraftRole::Table(table, number),
        drafts::stamp(content),
        |commands| {
            let entity = parts::list(
                commands,
                parent,
                ListSpec {
                    cells: Cells::Rows(height),
                    count,
                    selected,
                    remember: None,
                },
            );
            commands
                .entity(entity)
                .try_insert((
                    table,
                    Name::new(match table {
                        Table::Categories => "market.categories",
                        Table::Items => "market.items",
                        Table::Offers(0) => "market.offers.sell",
                        Table::Offers(_) => "market.offers.buy",
                    }),
                ))
                .observe(fill)
                .observe(choose);
            entity
        },
    );
    commands
        .entity(entity)
        .entry::<List>()
        .and_modify(move |mut list| {
            if changed || list.selected() != selected {
                list.show(count, selected);
            }
        });
}

/// The player's choice of a row, by a press or with the arrow keys.
fn choose(
    event: On<ValueChange<usize>>,
    tables: Query<&Table>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    let Ok(table) = tables.get(event.source) else {
        return;
    };
    let Some(key) = state.key.filter(|_| guard.allows(event.source)) else {
        return;
    };
    let kind = match *table {
        Table::Categories => Kind::Category(event.value),
        Table::Items => {
            let Some(index) = state.listed.get(event.value) else {
                return;
            };
            Kind::Item(*index)
        }
        Table::Offers(side) => Kind::Offer(side, event.value),
    };
    // A refused choice puts the mark back where it was.
    if !actions::perform(&owner, &mut state, Action { key, kind }, "") {
        state.dirty = true;
    }
}

fn fill(
    event: On<FillCell>,
    tables: Query<&Table>,
    skin: Res<Skins>,
    mut state: ResMut<State>,
    mut commands: Commands,
) {
    let Ok(table) = tables.get(event.list) else {
        return;
    };
    let commands = &mut commands;
    match *table {
        Table::Categories => {
            let name = event
                .index
                .checked_sub(1)
                .and_then(|index| state.categories.get(index));
            if let Some(name) = name {
                commands.spawn((
                    crate::bevy_shell::ui::ArtSlot::MarketCategory(name.clone()),
                    sheet::styled(
                        "market.category.icon",
                        Node {
                            display: Display::None,
                            ..default()
                        },
                    ),
                    Pickable::IGNORE,
                    ChildOf(event.cell),
                ));
            }
            let caption = widgets::term(state.category_row(event.index).unwrap_or("All"));
            text(commands, &skin, event.cell, caption, None);
        }
        Table::Items => {
            if event.index + AHEAD >= state.listed.len() {
                state.more[0] = true;
            }
            let Some(ware) = state
                .listed
                .get(event.index)
                .and_then(|index| state.wares.get(*index))
            else {
                return;
            };
            let missing = ware.depot_units == 0;
            parts::tile(
                commands,
                &skin,
                event.cell,
                Tile {
                    picture: picture(ware),
                    count: ware.depot_units,
                    disabled: missing,
                    valued: Some(ware.definition),
                    ..default()
                },
            );
            let name = text(
                commands,
                &skin,
                event.cell,
                &ware.name,
                missing.then_some(GREY),
            );
            commands
                .entity(name)
                .try_insert((TextLayout::default(), column(100., true)));
            commands.entity(event.cell).try_insert(HoverText(format!(
                "{}x {}",
                super::super::shared::grouped(ware.depot_units),
                ware.name
            )));
        }
        Table::Offers(side) => offer(commands, &skin, &mut state, &event, side),
    }
}

fn offer(commands: &mut Commands, skin: &Skins, state: &mut State, event: &FillCell, side: usize) {
    let Some(panel) = state.shown.clone().or_else(|| state.seen.clone()) else {
        return;
    };
    let rows = state.rows(&panel, side);
    if panel.view == MarketView::Browse && event.index + AHEAD >= rows.len() {
        state.more[1] = true;
    }
    let Some(row) = rows.get(event.index) else {
        return;
    };
    let ink = (panel.view == MarketView::Browse && beyond(&panel, row)).then_some(GREY);
    for (index, (column, _, width)) in columns(panel.view).iter().enumerate() {
        let value = match *column {
            NAME => state.name(row.definition).to_owned(),
            AMOUNT => super::super::shared::grouped(u64::from(row.amount)),
            PRICE => super::super::shared::grouped(row.price),
            TOTAL => super::super::shared::grouped(total(row)),
            _ => widgets::term(status(row.state)).to_owned(),
        };
        let id = text(commands, skin, event.cell, &value, ink);
        if number(*column) {
            commands
                .entity(id)
                .try_insert(TextLayout::justify(Justify::Right));
        }
        commands.entity(id).try_insert(sheet::styled(
            "market.cell",
            Node {
                padding: CELL,
                ..self::column(*width, index == 0)
            },
        ));
    }
}

/// The offer costs more than the character has, or asks for items the depot lacks.
fn beyond(panel: &MarketPanel, row: &MarketRow) -> bool {
    limit(panel, row) == 0
        && !(Some(&row.side) == SIDES.get(1)
            && panel.details.depot_count(row.definition) == DepotCount::Unknown)
}

/// `market.offers.state` of the server, in OTClient's words.
fn status(state: u8) -> &'static str {
    match state {
        1 => "Active",
        2 => "Accepted",
        3 => "Cancelled",
        4 => "Expired",
        _ => "Ended",
    }
}

pub(super) fn picture(ware: &Ware) -> Picture {
    ware.appearance
        .as_ref()
        .filter(|art| art.catalogue_digest != [0; 32])
        .map_or(Picture::Unknown, |art| Picture::Item {
            appearance: art.object_appearance_id.get(),
            count: 1,
        })
}

pub fn text(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    value: &str,
    ink: Option<Color>,
) -> Entity {
    let entity = commands
        .spawn((
            source::text(value, source::font(skin.font.clone(), false)),
            ChildOf(parent),
        ))
        .id();
    if let Some(ink) = ink {
        commands.entity(entity).try_insert(TextColor(ink));
    }
    entity
}
