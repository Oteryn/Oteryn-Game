use super::*;
use crate::bevy_shell::window_drag::DraggableDialog;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    picking::Pickable,
    text::TextCursorStyle,
    ui_widgets::{Button, ScrollArea, TextInput},
};
#[derive(Clone, Copy)]
pub(super) struct Widgets {
    pub rows: Entity,
    pub status: Entity,
    pub price: Entity,
    pub amount: amount::Widgets,
    pub balance: Entity,
    pub trade_caption: Entity,
    pub trade: Entity,
    pub shop_controls: Entity,
    pub conversation: conversation::Widgets,
}
pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    generation: u64,
    options_selected: bool,
) -> Widgets {
    // NpcDialog.qml: width600/minHeight350; NpcTrade.qml: addonWidth180 and35px offer rows.
    // The transcript and optional trade addon share this one retained NPC dialog.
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
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            crate::bevy_shell::ui::window_layout::window(
                "npc",
                Node {
                    position_type: PositionType::Absolute,
                    right: px(20.),
                    top: px(60.),

                    max_width: percent(96.),
                    max_height: percent(90.),
                    padding: UiRect {
                        top: px(25.),
                        bottom: px(10.),
                        left: px(10.),
                        right: px(10.),
                    },
                    flex_direction: FlexDirection::Column,
                    row_gap: px(5.),
                    ..default()
                },
            ),
        ))
        .id();
    source::dialog_caption(commands, panel, "NPC", skin.font.clone());
    let content = commands
        .spawn(Node {
            width: percent(100.),
            min_height: px(0.),
            flex_grow: 1.,
            column_gap: px(10.),
            ..default()
        })
        .id();
    commands.entity(panel).add_child(content);
    let details = commands
        .spawn(Node {
            flex_grow: 1.,
            min_width: px(0.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(content).add_child(details);
    let details_scroll = commands
        .spawn((
            ScrollArea,
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                padding: px(5.).all(),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(details).add_child(details_scroll);
    let conversation = conversation::build(commands, skin, details, details_scroll, generation);
    let status = label(commands, skin, details_scroll, "");
    commands.entity(status).try_insert((
        TextLayout::default(),
        Node {
            width: percent(100.),
            ..default()
        },
    ));
    let shop_controls = commands
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            ..default()
        })
        .id();
    commands.entity(details).add_child(shop_controls);
    if !options_selected {
        label(
            commands,
            skin,
            shop_controls,
            "Buy in backpacks: unavailable from this server. Purchases use your existing backpack.",
        );
    }
    action(
        commands,
        skin,
        shop_controls,
        generation,
        Kind::OpenBackpack,
        "Open backpack",
        130.,
    );
    let trade = commands
        .spawn((
            Name::new("npc-shop.trade"),
            crate::bevy_shell::ui::window_layout::Scaled {
                width: Some(180.),
                ..default()
            },
            Node {
                width: px(180.),
                min_width: px(150.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                min_height: px(0.),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(trade);
    let tabs = row(commands, trade);
    action(
        commands,
        skin,
        tabs,
        generation,
        Kind::Side(NpcTradeSide::Buy),
        "Buy",
        83.,
    );
    action(
        commands,
        skin,
        tabs,
        generation,
        Kind::Side(NpcTradeSide::Sell),
        "Sell",
        83.,
    );
    let rows = commands
        .spawn((
            ScrollArea,
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                min_height: px(60.),
                flex_grow: 1.,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
        ))
        .id();
    commands.entity(trade).add_child(rows);
    let options = action(
        commands,
        skin,
        trade,
        generation,
        Kind::Options,
        crate::bevy_shell::gameplay_dialogs::popup::context_caption("Options", "Opcje"),
        83.,
    );
    commands
        .entity(options)
        .try_insert(Name::new("npc-shop.options"))
        .observe(menu::options);
    label(commands, skin, trade, "Search");
    field(commands, skin, trade, Field::Search, "", 80);
    label(commands, skin, trade, "Amount");
    field(commands, skin, trade, Field::Amount, "1", 10);
    let amount = amount::build(commands, skin, trade);
    label(commands, skin, trade, "Price");
    let price = label(commands, skin, trade, "");
    label(commands, skin, trade, "Gold");
    let balance = label(commands, skin, trade, "Unknown");
    let actions = row(commands, trade);
    let trade_button = action(commands, skin, actions, generation, Kind::Trade, "", 82.);
    let trade_caption = commands
        .spawn((source::button_caption("Buy", skin.font.clone()),))
        .id();
    commands.entity(trade_button).add_child(trade_caption);
    action(commands, skin, actions, generation, Kind::Look, "Look", 82.);
    action(
        commands,
        skin,
        trade,
        generation,
        Kind::SellAll,
        "Sell all",
        100.,
    );
    action(
        commands,
        skin,
        trade,
        generation,
        Kind::Cyclopedia,
        "Cyclopedia",
        100.,
    );
    let footer = row(commands, panel);
    action(
        commands,
        skin,
        footer,
        generation,
        Kind::Close,
        "Close",
        60.,
    );
    Widgets {
        rows,
        status,
        price,
        amount,
        balance,
        trade_caption,
        trade,
        shop_controls,
        conversation,
    }
}
// The list's own context: where it stands, what it lists and what is chosen.
#[allow(clippy::too_many_arguments)]
pub(super) fn rows(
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
                Name::new("npc-shop.offer"),
                crate::bevy_shell::ui::window_layout::Scaled {
                    min_height: Some(35.),
                    ..default()
                },
                Node {
                    width: percent(100.),
                    min_height: px(35.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    column_gap: px(3.),
                    ..default()
                },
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
                crate::bevy_shell::ui::window_layout::Scaled::square(32.),
                Node {
                    width: px(32.),
                    height: px(32.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        if let Some(appearance) = picture {
            commands.entity(icon).with_child((
                super::super::projection::ItemArtwork {
                    key: (*appearance, quote.count, 0),
                    show_count: false,
                },
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                Node {
                    width: px(32.),
                    height: px(32.),
                    ..default()
                },
                Pickable::IGNORE,
            ));
        } else {
            label(commands, skin, icon, "?");
        }
        commands.entity(button).add_child(icon);
        let caption = commands
            .spawn((
                Node {
                    min_width: px(0.),
                    width: px(0.),
                    flex_grow: 1.,
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        let name = shop.quote_name(*quote).unwrap_or("Unknown item").to_owned();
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
        .spawn(Node {
            column_gap: px(5.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(row);
    row
}
fn label(commands: &mut Commands, skin: &Skins, parent: Entity, text: &str) -> Entity {
    let label = commands
        .spawn((
            source::text(text, source::font(skin.font.clone(), false)),
            Node {
                max_width: percent(100.),
                ..default()
            },
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(label);
    label
}
fn action(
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
        .try_insert(Node {
            width: px(width),
            max_width: percent(100.),
            height: px(20.),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        })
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
    field: Field,
    value: &str,
    limit: usize,
) {
    let frame = commands
        .spawn((
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                width: percent(100.),
                height: px(24.),
                flex_shrink: 0.,
                ..default()
            },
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
            Node {
                width: percent(100.),
                height: px(24.),
                padding: px(3.).all(),
                ..default()
            },
        ))
        .id();
    commands.entity(frame).add_child(editor);
    commands.entity(parent).add_child(frame);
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
