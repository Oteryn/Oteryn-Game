use super::super::{
    super::{parts, shared::grouped},
    tables::{self, Table},
    widgets::{button as navigation, button_node, gap, label, line, separator, spaced, term},
};
use super::*;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::{EditableTextFilter, TextCursorStyle},
    ui_widgets::TextInput,
};

const NAMES: [[&str; 2]; 3] = [
    ["market.offer.accept.sell", "market.offer.accept.buy"],
    ["market.offer.cancel.sell", "market.offer.cancel.buy"],
    ["market.offer.quantity.sell", "market.offer.quantity.buy"],
];

/// The offers of the open item: both tables with their amounts, and the form below.
pub(in super::super) fn browse(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
) {
    let Some(key) = state.key else {
        return;
    };
    for (side, title) in ["Sell Offers:", "Buy Offers:"].into_iter().enumerate() {
        let section = spaced(commands, parent, percent(100.), 5.);
        let head = line(commands, section);
        label(commands, skin, head, title);
        gap(commands, head);
        let chosen = state.chosen(panel, side);
        if let Some((_, row)) = &chosen {
            let maximum = limit(panel, row);
            let value = state.amounts.get(side).copied().unwrap_or(1);
            let price = row.price;
            let sum: Arc<dyn Fn(u32) -> String + Send + Sync> = Arc::new(move |amount| {
                format!(
                    "{}: {}",
                    term("Total"),
                    grouped(price.saturating_mul(u64::from(amount)))
                )
            });
            label(commands, skin, head, "Amount:");
            let holder = holder(commands, head, 430.);
            let entity = drafts.keep(
                commands,
                holder,
                DraftRole::Quantity(side, row.offer),
                |commands| {
                    let entity = parts::amount(
                        commands,
                        skin,
                        holder,
                        parts::AmountSpec {
                            min: maximum.min(1),
                            max: maximum,
                            value,
                            step: 1,
                            total: sum.clone(),
                        },
                    );
                    commands
                        .entity(entity)
                        .try_insert((
                            Name::new(NAMES[2][side]),
                            Quantity::Accept(side),
                            // The total stands beside the slider.
                            Node {
                                width: percent(100.),
                                align_items: AlignItems::Center,
                                column_gap: px(15.),
                                ..default()
                            },
                        ))
                        .observe(change_amount);
                    entity
                },
            );
            commands
                .entity(entity)
                .entry::<Amount>()
                .and_modify(move |mut amount| {
                    amount.limit(maximum.min(1), maximum, value, sum);
                });
            parts::icon(commands, skin, head, COIN, 9.);
        }
        control(
            commands,
            skin,
            head,
            drafts,
            Control {
                key,
                operation: Operation::Accept(side),
            },
            "Accept",
            43.,
            DraftRole::Offer(NAMES[0][side], chosen.as_ref().map(|(_, row)| row.offer)),
        );
        table(commands, skin, section, panel, state, drafts, side);
    }
    form(commands, skin, parent, key, state, drafts);
}

/// The own offers or the history: a sell and a buy table over the whole window.
pub(in super::super) fn personal(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
) {
    let Some(key) = state.key else {
        return;
    };
    for (side, title) in ["Sell Offers", "Buy Offers"].into_iter().enumerate() {
        let head = line(commands, parent);
        commands
            .entity(head)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.min_height = px(20.);
            });
        let count = state.rows(panel, side).len();
        label(commands, skin, head, &format!("{} ({count}):", term(title)));
        gap(commands, head);
        if panel.view == MarketView::Own {
            let offer = state.chosen(panel, side).map(|(_, row)| row.offer);
            control(
                commands,
                skin,
                head,
                drafts,
                Control {
                    key,
                    operation: Operation::Cancel(side),
                },
                "Cancel Offer",
                64.,
                DraftRole::Offer(NAMES[1][side], offer),
            );
        }
        table(commands, skin, parent, panel, state, drafts, side);
    }
}

fn table(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    panel: &MarketPanel,
    state: &State,
    drafts: &mut Drafts,
    side: usize,
) {
    let Some(key) = state.key else {
        return;
    };
    let frame = spaced(commands, parent, percent(100.), 0.);
    let headings = line(commands, frame);
    commands
        .entity(headings)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.column_gap = px(0.);
            // The rows end at the scroll bar.
            node.padding = UiRect::right(px(12.));
        });
    let names: [&[&'static str; 5]; 2] = [
        &["sell.0", "sell.1", "sell.2", "sell.3", "sell.4"],
        &["buy.0", "buy.1", "buy.2", "buy.3", "buy.4"],
    ];
    for (index, (column, title, width)) in tables::columns(panel.view).iter().enumerate() {
        let heading = navigation(
            commands,
            skin,
            headings,
            drafts,
            key,
            (Kind::Sort(side, *column), names[side][*column]),
            title,
            *width,
        );
        commands.entity(heading).try_insert(Node {
            height: px(16.),
            border: px(1.).all(),
            padding: tables::CELL,
            align_items: AlignItems::Center,
            justify_content: if tables::number(*column) {
                JustifyContent::FlexEnd
            } else {
                JustifyContent::FlexStart
            },
            ..tables::column(*width, index == 0)
        });
    }
    let rows = state.rows(panel, side);
    let selected = state.chosen(panel, side).map(|(index, _)| index);
    let number = match panel.view {
        MarketView::Browse => panel.definition,
        MarketView::Own => u32::MAX,
        MarketView::History => u32::MAX - 1,
    };
    let names: Vec<_> = rows
        .iter()
        .filter(|_| panel.view != MarketView::Browse)
        .map(|row| state.name(row.definition))
        .collect();
    let known = (
        &rows,
        names,
        panel.funds,
        panel.details.depot_count(panel.definition),
    );
    tables::list(
        commands,
        drafts,
        frame,
        (Table::Offers(side), number),
        rows.len(),
        selected,
        &known,
    );
}

fn form(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    state: &State,
    drafts: &mut Drafts,
) {
    let sell = selling(state);
    let form = commands
        .spawn((
            Name::new("market.create"),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    label(commands, skin, form, "Create Offer:");
    let area = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(15.),
                ..default()
            },
            ChildOf(form),
        ))
        .id();
    let types = part(commands, area, Val::Auto);
    for (side, caption, name) in [
        (true, "Sell", "market.create.sell"),
        (false, "Buy", "market.create.buy"),
    ] {
        let radio = commands
            .spawn((
                bevy::ui_widgets::Button,
                bevy::picking::hover::Hovered::default(),
                TabIndex(0),
                source::checkbox_row(false),
                Control {
                    key,
                    operation: Operation::Sell(side),
                },
                Name::new(name),
                ChildOf(types),
            ))
            .observe(activate)
            .id();
        if side == sell {
            commands.entity(radio).try_insert(bevy::ui::Checked);
        }
        commands.spawn((
            source::checkbox_indicator(if side == sell {
                skin.checked.clone()
            } else {
                skin.unchecked.clone()
            }),
            crate::bevy_shell::local_art::controls::RadioMark,
            ChildOf(radio),
        ));
        tables::text(commands, skin, radio, term(caption), None);
    }
    gap(commands, area);
    let middle = part(commands, area, px(361.));
    let amounts = line(commands, middle);
    caption(commands, skin, amounts, "Amount:");
    // The slider is 150 wide; the steps and the field stand beside it.
    let holder = holder(commands, amounts, 266.);
    drafts.keep(
        commands,
        holder,
        DraftRole::CreateAmount(state.form_epoch),
        |commands| {
            let entity = parts::amount(
                commands,
                skin,
                holder,
                parts::AmountSpec {
                    min: 1,
                    max: 64_000,
                    value: 1,
                    step: 1,
                    total: no_total(),
                },
            );
            commands
                .entity(entity)
                .try_insert((
                    Name::new("market.create.amount"),
                    Quantity::Create,
                    // Its total is empty and takes no line.
                    Node {
                        width: percent(100.),
                        ..default()
                    },
                ))
                .observe(change_amount);
            entity
        },
    );
    let prices = line(commands, middle);
    caption(
        commands,
        skin,
        prices,
        if sell { "Piece Price:" } else { "Price:" },
    );
    drafts.keep(
        commands,
        prices,
        DraftRole::Price(state.form_epoch),
        |commands| price(commands, skin, prices),
    );

    let right = part(commands, area, px(200.));
    for (title, preview, name) in [
        (
            if sell { "Gross Profit:" } else { "Price:" },
            Preview::Gross,
            "market.create.gross",
        ),
        ("Fee:", Preview::Fee, "market.create.fee"),
        (
            if sell {
                "Total Profit:"
            } else {
                "Total Price:"
            },
            Preview::Total,
            "market.create.total",
        ),
    ] {
        if matches!(preview, Preview::Total) {
            separator(commands, right, -3.);
        }
        sum(commands, skin, right, title, (preview, Name::new(name)));
    }
    let end = line(commands, form);
    let notes = part(commands, end, px(0.));
    commands
        .entity(notes)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_grow = 1.;
            node.row_gap = px(0.);
        });
    for (preview, ink) in [
        (Preview::Hint, None),
        (Preview::Warning, Some(Color::srgb(1., 0.3, 0.3))),
    ] {
        let value = tables::text(commands, skin, notes, "", ink);
        commands
            .entity(value)
            .try_insert((preview, TextLayout::default()));
    }
    drafts.keep(commands, end, DraftRole::Anonymous, |commands| {
        let entity = parts::check_box(commands, skin, end, term("Anonymous"), state.anonymous);
        commands
            .entity(entity)
            .try_insert(Name::new("market.create.anonymous"))
            .observe(change_anonymity);
        entity
    });
    control(
        commands,
        skin,
        end,
        drafts,
        Control {
            key,
            operation: Operation::Create,
        },
        "Create",
        43.,
        DraftRole::Button("market.create.confirm"),
    );
}

/// A column of the form, as high as its lines.
fn part(commands: &mut Commands, parent: Entity, width: Val) -> Entity {
    commands
        .spawn((
            Node {
                width,
                min_width: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}
/// The caption before a field of the form ends where the field starts.
fn caption(commands: &mut Commands, skin: &Skins, parent: Entity, title: &str) {
    let caption = label(commands, skin, parent, title);
    commands
        .entity(caption)
        .try_insert((TextLayout::justify(Justify::Right), fixed(90.)));
}

const COIN: parts::LocalPicture = parts::LocalPicture::whole("images/icon-goldcoin.png", 9, 9);

/// A line of the form's calculation: its title, the gold and the coin.
fn sum(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    title: &str,
    preview: (Preview, Name),
) -> Entity {
    let sums = line(commands, parent);
    let caption = label(commands, skin, sums, title);
    commands
        .entity(caption)
        .try_insert((TextLayout::justify(Justify::Right), fixed(82.)));
    let value = tables::text(commands, skin, sums, "0", None);
    commands.entity(value).try_insert((
        preview,
        TextLayout::justify(Justify::Right),
        tables::column(0., true),
    ));
    parts::icon(commands, skin, sums, COIN, 9.);
    sums
}

fn fixed(width: f32) -> Node {
    Node {
        width: px(width),
        flex_shrink: 0.,
        ..default()
    }
}

/// The amount control takes the width of its parent, and less where the window is narrow.
fn holder(commands: &mut Commands, parent: Entity, width: f32) -> Entity {
    commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_shrink: 1.,
                min_width: px(0.),
                ..fixed(width)
            },
            ChildOf(parent),
        ))
        .id()
}

fn price(commands: &mut Commands, skin: &Skins, parent: Entity) -> Entity {
    let mut text = EditableText::new("");
    text.max_characters = Some(12);
    commands
        .spawn((
            Price,
            Name::new("market.create.price"),
            TextInput,
            text,
            EditableTextFilter::new(|letter| letter.is_ascii_digit()),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            Node {
                height: px(16.),
                padding: UiRect::axes(px(4.), px(1.)),
                ..fixed(150.)
            },
            source::frame(skin.inset.clone(), [1.; 4]),
            ChildOf(parent),
        ))
        .id()
}

// The parent, the action, its caption, width and role differ for every button.
#[allow(clippy::too_many_arguments)]
fn control(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    drafts: &mut Drafts,
    control: Control,
    caption: &str,
    width: f32,
    role: DraftRole,
) {
    let (DraftRole::Button(name) | DraftRole::Offer(name, _)) = role else {
        return;
    };
    let entity = drafts.keep(commands, parent, role, |commands| {
        let entity = commands
            .spawn((
                source::button(skin.buttons.clone(), width),
                Name::new(name),
                InteractionDisabled,
                ChildOf(parent),
            ))
            .try_insert(button_node(width))
            .observe(activate)
            .id();
        commands.spawn((
            source::button_caption(term(caption), skin.font.clone()),
            ChildOf(entity),
        ));
        entity
    });
    commands.entity(entity).try_insert(control);
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, cells, window_app, write};

    #[test]
    fn a_sum_ends_with_the_gold_coin_of_the_player() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            if present {
                write(folder.path(), COIN.art)?;
            }
            let (mut app, skins) = window_app(folder.path());
            parts::draw_pictures(&mut app);
            let parent = app.world_mut().spawn(Node::default()).id();
            let line = sum(
                &mut app.world_mut().commands(),
                &skins,
                parent,
                "Fee:",
                (Preview::Fee, Name::new("fee")),
            );
            app.world_mut().flush();
            app.update();
            let coins = cells(&app, line, COIN.art);
            assert_eq!(coins.len(), usize::from(present));
            let world = app.world();
            let children = world.get::<Children>(line).ok_or("no line")?;
            let last = children.last().ok_or("no coin")?;
            let node = world.get::<Node>(*last).ok_or("no node")?;
            assert_eq!(node.display != Display::None, present);
        }
        Ok(())
    }
}
