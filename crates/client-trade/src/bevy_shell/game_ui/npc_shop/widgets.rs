use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    ui::window_layout::{Scaled, window},
    window_drag::DraggableDialog,
};
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    picking::Pickable,
    text::TextCursorStyle,
    ui_widgets::{Button, ScrollArea, TextInput},
};
#[derive(Clone, Copy)]
pub struct Widgets {
    pub rows: Entity,
    pub status: Entity,
    pub price: Entity,
    pub price_row: Entity,
    pub amount: amount::Widgets,
    pub balance: Entity,
    pub trade_caption: Entity,
    pub trade: Entity,
    /// Where the picture of the chosen goods stands.
    pub chosen: Entity,
    pub sell_all: Entity,
    pub conversation: conversation::Widgets,
    pub frame: frame::Widgets,
}
/// The appearance of a gold coin.
const GOLD_COIN: u16 = 3031;
pub fn build(
    commands: &mut Commands,
    skin: &Skins,
    generation: u64,
    options_selected: bool,
) -> Widgets {
    // The talk and the trade share this one retained window; the trade widens it.
    let panel = commands
        .spawn((
            Panel,
            DraggableDialog,
            Name::new("npc-shop.dialog"),
            TabGroup {
                order: 3,
                modal: false,
            },
            GlobalZIndex(60),
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
            window(
                "npc",
                sheet::layout(
                    "npc-shop.dialog",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(20.),
                        top: px(60.),
                        max_width: percent(96.),
                        max_height: percent(90.),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
            ),
        ))
        .id();
    let content = commands
        .spawn((
            sheet::styled(
                "npc-shop.content",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    let details = commands
        .spawn((
            sheet::styled(
                "npc-shop.details",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(content),
        ))
        .id();
    let talk = commands
        .spawn((
            ScrollArea,
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.talk",
                Node {
                    width: percent(100.),
                    min_height: px(0.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(details),
        ))
        .id();
    let status = label(commands, skin, details, "");
    commands.entity(status).try_insert(sheet::styled(
        "npc-shop.status",
        Node {
            width: percent(100.),
            flex_shrink: 0.,
            display: Display::None,
            ..default()
        },
    ));
    let conversation = conversation::build(commands, skin, (panel, details, talk), generation);
    // The line between the talk and the trade goes with the trade.
    let trade = commands
        .spawn((
            sheet::styled(
                "npc-shop.trade-pane",
                Node {
                    flex_shrink: 0.,
                    display: Display::None,
                    ..default()
                },
            ),
            sheet::border_color("npc-shop.trade-pane"),
            ChildOf(content),
        ))
        .id();
    let goods = commands
        .spawn((
            Scaled {
                width: Some(frame::TRADE),
                ..default()
            },
            sheet::styled(
                "npc-shop.trade",
                Node {
                    width: px(frame::TRADE),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    min_height: px(0.),
                    ..default()
                },
            ),
            ChildOf(trade),
        ))
        .id();
    let top = row(commands, goods);
    let currency = column(commands, top, Val::Auto);
    label(
        commands,
        skin,
        currency,
        context_caption("Currency:", "Waluta:"),
    );
    label(
        commands,
        skin,
        currency,
        context_caption("Gold Coin", "Złota moneta"),
    );
    let coin = slot(commands, skin, top);
    artwork(commands, skin, coin, Some(GOLD_COIN), 100);
    let sides = column(commands, top, px(43.));
    for (side, caption) in [
        (NpcTradeSide::Buy, context_caption("Buy", "Kup")),
        (NpcTradeSide::Sell, context_caption("Sell", "Sprzedaj")),
    ] {
        let kind = Kind::Side(side);
        let button = action(commands, skin, sides, generation, kind, caption, 43.);
        height(commands, button, 17.);
    }
    let rows = commands
        .spawn((
            ScrollArea,
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.goods",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    ..default()
                },
            ),
            ChildOf(goods),
        ))
        .id();
    let search = row(commands, goods);
    let (words, editor) = field(commands, skin, search, (Field::Search, "", 80), 20.);
    let hint = context_caption("Type to search", "Wpisz, by szukać");
    frame::hint(commands, skin, words, editor, hint);
    let clear = action(
        commands,
        skin,
        search,
        generation,
        Kind::ClearSearch,
        "×",
        20.,
    );
    commands
        .entity(clear)
        .try_insert(Name::new("npc-shop.clear-search"));
    let bottom = row(commands, goods);
    let numbers = column(commands, bottom, Val::Auto);
    let amount = amount::build(commands, skin, numbers);
    let line = row(commands, numbers);
    label(commands, skin, line, context_caption("Amount:", "Ilość:"));
    field(commands, skin, line, (Field::Amount, "1", 10), 16.);
    let price_row = value_row(commands, numbers);
    commands.entity(price_row).try_insert((
        Name::new("npc-shop.price"),
        HoverText(String::new()),
        Pickable::default(),
    ));
    label(
        commands,
        skin,
        price_row,
        context_caption("Price:", "Cena:"),
    );
    let price = label(commands, skin, price_row, "");
    let line = value_row(commands, numbers);
    label(commands, skin, line, context_caption("Gold:", "Złoto:"));
    let balance = label(commands, skin, line, context_caption("Unknown", "Nieznane"));
    let orders = column(commands, bottom, px(43.));
    commands
        .entity(orders)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.align_items = AlignItems::End;
            node.row_gap = px(6.);
        });
    // The picture of the chosen goods answers a click with their description.
    let look = action(commands, skin, orders, generation, Kind::Look, "", 34.);
    height(commands, look, 34.);
    commands.entity(look).try_insert((
        Name::new("npc-shop.look"),
        HoverText(context_caption("Look", "Obejrzyj").into()),
    ));
    let chosen = commands
        .spawn((
            sheet::styled("npc-shop.look.holder", Node::default()),
            Pickable::IGNORE,
            ChildOf(look),
        ))
        .id();
    let trade_button = action(commands, skin, orders, generation, Kind::Trade, "", 43.);
    let trade_caption = commands
        .spawn((
            source::button_caption(context_caption("Buy", "Kup"), skin.font.clone()),
            ChildOf(trade_button),
        ))
        .id();
    let sell_all = action(
        commands,
        skin,
        goods,
        generation,
        Kind::SellAll,
        context_caption("Sell all", "Sprzedaj wszystko"),
        frame::TRADE,
    );
    commands
        .entity(sell_all)
        .try_insert(HoverText(String::new()))
        .entry::<Node>()
        .and_modify(|mut node| node.width = percent(100.));
    let frame = frame::build(commands, skin, panel, generation, options_selected);
    Widgets {
        rows,
        status,
        price,
        price_row,
        amount,
        balance,
        trade_caption,
        trade,
        chosen,
        sell_all,
        conversation,
        frame,
    }
}
fn height(commands: &mut Commands, button: Entity, height: f32) {
    commands
        .entity(button)
        .entry::<Node>()
        .and_modify(move |mut node| node.height = px(height));
}
/// A column of `width`, or of the room that is left.
fn column(commands: &mut Commands, parent: Entity, width: Val) -> Entity {
    let rest = width == Val::Auto;
    commands
        .spawn((
            sheet::styled(
                "npc-shop.column",
                Node {
                    width: if rest { px(0.) } else { width },
                    flex_grow: if rest { 1. } else { 0. },
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id()
}
/// A caption at the left and its value at the right.
fn value_row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = row(commands, parent);
    commands
        .entity(row)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::SpaceBetween);
    row
}
fn slot(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.slot",
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}
/// The picture of `count` goods, or a question mark while the server has not shown them.
pub(super) fn artwork(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    appearance: Option<u16>,
    count: u32,
) {
    let Some(appearance) = appearance else {
        label(commands, skin, parent, "?");
        return;
    };
    commands.spawn((
        super::super::projection::ItemArtwork {
            key: (appearance, count, 0),
            show_count: false,
        },
        ImageNode {
            color: Color::NONE,
            ..default()
        },
        sheet::styled("npc-shop.artwork", Node::default()),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}
// The list's own context: where it stands, what it lists and what is chosen.
#[allow(clippy::too_many_arguments)]
pub fn rows(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    rows: &[Quote],
    shop: &LiveShop,
    pictures: &std::collections::BTreeMap<u32, u16>,
    selection: Option<Quote>,
) {
    for quote in rows {
        let button = commands
            .spawn((
                Button,
                Action {
                    generation,
                    kind: Kind::Select(*quote),
                },
                TabIndex(0),
                Scaled {
                    min_height: Some(35.),
                    ..default()
                },
                sheet::styled(
                    "npc-shop.offer",
                    Node {
                        width: percent(100.),
                        min_height: px(35.),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                ),
                BackgroundColor(if selection == Some(*quote) {
                    Color::srgb_u8(88, 88, 88)
                } else {
                    Color::NONE
                }),
            ))
            .observe(activate)
            .observe(menu::offer)
            .id();
        commands.entity(parent).add_child(button);
        let picture = pictures.get(&quote.item);
        let icon = commands
            .spawn((
                source::frame(skin.inset.clone(), [1.; 4]),
                Name::new(if picture.is_some() {
                    "npc-shop.picture"
                } else {
                    "Item appearance unavailable"
                }),
                Scaled::square(32.),
                sheet::styled_as(
                    "npc-shop.offer.picture",
                    Node {
                        width: px(32.),
                        height: px(32.),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        artwork(commands, skin, icon, picture.copied(), quote.count);
        commands.entity(button).add_child(icon);
        let caption = commands
            .spawn((
                sheet::styled(
                    "npc-shop.offer.text",
                    Node {
                        width: px(0.),
                        flex_grow: 1.,
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        let name = shop
            .quote_name(*quote)
            .unwrap_or(context_caption("Unknown item", "Nieznany przedmiot"))
            .to_owned();
        for (price, text) in [(false, name), (true, goods::price(shop, *quote))] {
            let text = label(commands, skin, caption, &text);
            commands.entity(text).try_insert((
                goods::Line {
                    quote: *quote,
                    price,
                },
                TextColor(goods::color(shop, *quote)),
            ));
        }
        commands.entity(button).add_child(caption);
    }
    if rows.is_empty() {
        label(commands, skin, parent, "No matching offers");
    }
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = commands
        .spawn(sheet::styled(
            "npc-shop.row",
            Node {
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(row);
    row
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) -> Entity {
    let label = commands
        .spawn((
            source::text(text, source::font(skin.font.clone(), false)),
            sheet::styled(
                "npc-shop.label",
                Node {
                    max_width: percent(100.),
                    ..default()
                },
            ),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(label);
    label
}
pub fn action(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    kind: Kind,
    label: &str,
    width: f32,
) -> Entity {
    let button = commands
        .spawn((
            source::button(skin.buttons.clone(), width),
            Action { generation, kind },
        ))
        .try_insert(sheet::styled(
            "npc-shop.action",
            Node {
                width: px(width),
                max_width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn((source::button_caption(label, skin.font.clone()),))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(parent).add_child(button);
    button
}
fn field(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    (field, value, limit): (Field, &str, usize),
    height: f32,
) -> (Entity, Entity) {
    let frame = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.field",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    height: px(height),
                    ..default()
                },
            ),
        ))
        .id();
    let mut text = EditableText::new(value);
    text.max_characters = Some(limit);
    let editor = commands
        .spawn((
            field,
            TextInput,
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            sheet::styled(
                "npc-shop.field.text",
                Node {
                    width: percent(100.),
                    height: px(height),
                    padding: UiRect::axes(px(4.), px((height - 14.) / 2.)),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(frame).add_child(editor);
    commands.entity(parent).add_child(frame);
    (frame, editor)
}

// Carried counts affect captions, search results and the only-owned filter.
pub(super) fn inventory_changed_rows(
    previous: &mut RenderedOffers,
    current: &LiveShop,
) -> Option<Vec<Quote>> {
    let before = previous
        .shop
        .inventory
        .as_ref()
        .map(|inventory| &inventory.entries);
    let after = current
        .inventory
        .as_ref()
        .map(|inventory| &inventory.entries);
    let unchanged = if current.includes_equipment() {
        previous.shop.inventory == current.inventory
    } else {
        before == after
    };
    if unchanged && previous.shop.containers == current.containers {
        return None;
    }
    let same_count = |item| {
        previous.shop.inventory.is_some() == current.inventory.is_some()
            && previous.shop.sale_owned(item) == current.sale_owned(item)
            && previous.shop.owned(item) == current.owned(item)
    };
    if !current
        .window
        .offers
        .iter()
        .filter(|offer| previous.side.is_none_or(|side| offer.side == side))
        .all(|offer| same_count(offer.item_definition_ref))
    {
        let rows = catalogue_rows(current, previous.side, &previous.query, previous.sort);
        if previous.query.trim().is_empty()
            || rows != previous.rows
            || !rows.iter().all(|row| same_count(row.item))
        {
            return Some(rows);
        }
    }
    previous.shop.inventory.clone_from(&current.inventory);
    previous.shop.containers.clone_from(&current.containers);
    None
}
