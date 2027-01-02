//! The window of the Tibia Coins in the look of the Market: two tables of offers with their
//! amounts, the form below, and the pages in the bottom row.
use super::{
    super::{
        dialog::dialog_frame,
        market::look::{
            CELL, COIN, button_node, column, gap, label, line, separator, spaced, term, text,
        },
        parts::{self, AmountSpec, Cells, ListSpec, LocalPicture},
        shared::grouped,
    },
    *,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::{EditableTextFilter, TextCursorStyle},
    ui_widgets::TextInput,
};
use oteryn_client_ui::market::CoinEntry;
use std::sync::Arc;

const TIBIA_COIN: LocalPicture =
    LocalPicture::whole("images/icon-tibiacointransferable.png", 12, 12);

/// The columns of a table: title, width and whether numbers stand in it. The first one takes the
/// rest of the table.
type Columns = &'static [(&'static str, f32, bool)];
const MARKET: Columns = &[
    ("Name", 100., false),
    ("Amount", 70., true),
    ("Piece Price", 120., true),
    ("Total Price", 130., true),
    ("Ends At", 140., false),
];
const OWN: Columns = &[
    ("Amount", 100., true),
    ("Piece Price", 130., true),
    ("Total Price", 130., true),
    ("Status", 110., false),
    ("Ends At", 140., false),
];
const HISTORY: Columns = &[
    ("Date", 100., false),
    ("Description", 320., false),
    ("Amount", 100., true),
];

/// The overlay and the window with its caption, which stay while the content is drawn again.
pub(super) fn shell(commands: &mut Commands, skin: &Skins) -> (Entity, Entity) {
    let root = commands
        .spawn((
            GameModal,
            GlobalZIndex(160),
            sheet::named("coin_market.overlay"),
            sheet::background("coin_market.overlay"),
        ))
        .id();
    let frame = commands
        .spawn((
            dialog_frame(skin.frame.clone()),
            TabGroup {
                order: 6,
                modal: true,
            },
            sheet::named("coin_market.panel"),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(commands, frame, term("Coin Market"), skin.font.clone());
    (root, frame)
}

pub(super) fn build(commands: &mut Commands, skin: &Skins, frame: Entity, state: &State) {
    let body = commands
        .spawn((sheet::named("coin_market.content"), ChildOf(frame)))
        .id();
    match state.tab {
        Tab::Market => {
            offers(commands, skin, body, state);
            form(commands, skin, body, state);
        }
        Tab::Own => offers(commands, skin, body, state),
        Tab::History => {
            let count = (state.drawn.as_ref()).map_or(0, |panel| panel.history.len());
            table(
                commands,
                skin,
                body,
                HISTORY,
                (Table::History, "coin_market.history"),
                (count, None),
            );
        }
    }
    let notice = (state.said.as_deref())
        .or_else(|| {
            (state.drawn.as_ref())
                .filter(|_| !state.trading)
                .and_then(CoinPanel::notice)
        })
        .unwrap_or_default();
    let notice = text(commands, skin, frame, term(notice), None);
    commands
        .entity(notice)
        .try_insert((TextLayout::default(), sheet::named("coin_market.notice")));
    separator(commands, frame, 0.);
    let footer = line(commands, frame);
    for (tab, caption, name) in [
        (Tab::Market, "Market", "coin_market.tab.market"),
        (Tab::Own, "My Offers", "coin_market.tab.own"),
        (Tab::History, "Offer History", "coin_market.tab.history"),
    ] {
        button(
            commands,
            skin,
            footer,
            state,
            Operation::Open(tab),
            (caption, name),
        );
    }
    gap(commands, footer);
    if state.unresolved {
        for (operation, caption, name) in [
            (
                Operation::Check,
                "Check pending status",
                "coin_market.check",
            ),
            (Operation::Retry, "Try Again", "coin_market.retry"),
        ] {
            button(commands, skin, footer, state, operation, (caption, name));
        }
    }
    button(
        commands,
        skin,
        footer,
        state,
        Operation::Close,
        ("Close", "coin_market.close"),
    );
}

/// Both tables of the offers, with the amounts to accept or the button that cancels.
fn offers(commands: &mut Commands, skin: &Skins, parent: Entity, state: &State) {
    let sides = [
        (
            "Sell Offers:",
            "coin_market.offers.sell",
            "coin_market.accept.sell",
            "coin_market.cancel.sell",
        ),
        (
            "Buy Offers:",
            "coin_market.offers.buy",
            "coin_market.accept.buy",
            "coin_market.cancel.buy",
        ),
    ];
    let own = state.tab == Tab::Own;
    for (side, (title, list, accept, cancel)) in sides.into_iter().enumerate() {
        let rows = state.rows(side).len();
        let section = spaced(commands, "coin_market.section", parent, percent(100.), 5.);
        let head = line(commands, section);
        label(commands, skin, head, title);
        gap(commands, head);
        if own {
            button(
                commands,
                skin,
                head,
                state,
                Operation::Cancel(side),
                ("Cancel Offer", cancel),
            );
        } else {
            if rows > 0 {
                label(commands, skin, head, "Amount:");
                amount(commands, skin, head, state, Quantity::Accept(side));
                parts::icon(commands, skin, head, COIN, 9.);
            }
            button(
                commands,
                skin,
                head,
                state,
                Operation::Accept(side),
                ("Accept", accept),
            );
        }
        table(
            commands,
            skin,
            section,
            if own { OWN } else { MARKET },
            (Table::Offers(side), list),
            (rows, state.choice(side).map(|(row, ..)| row)),
        );
    }
}

fn table(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    columns: Columns,
    (table, name): (Table, &'static str),
    (count, selected): (usize, Option<usize>),
) {
    let frame = spaced(commands, "coin_market.table", parent, percent(100.), 0.);
    let headings = commands
        .spawn((sheet::named("coin_market.headings"), ChildOf(frame)))
        .id();
    row(
        commands,
        skin,
        headings,
        columns,
        columns.iter().map(|(title, ..)| term(title).to_owned()),
    );
    let role = match table {
        Table::Offers(0) => 0,
        Table::Offers(_) => 1,
        Table::History => 2,
    };
    let list = parts::list(
        commands,
        frame,
        ListSpec {
            cells: Cells::Rows(16.),
            count,
            selected,
            remember: Some(("coin_market", role)),
        },
    );
    commands
        .entity(list)
        .try_insert((table, Name::new(name)))
        .observe(fill)
        .observe(choose);
}

/// The texts of a row in the columns of its table.
fn row(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    columns: Columns,
    values: impl IntoIterator<Item = String>,
) {
    for (index, ((_, width, number), value)) in columns.iter().zip(values).enumerate() {
        let cell = text(commands, skin, parent, &value, None);
        commands.entity(cell).try_insert(sheet::styled(
            "coin_market.cell",
            Node {
                padding: CELL,
                ..column(*width, index == 0)
            },
        ));
        if *number {
            commands
                .entity(cell)
                .try_insert(TextLayout::justify(Justify::Right));
        }
    }
}
pub(super) fn offer(
    commands: &mut Commands,
    skin: &Skins,
    cell: Entity,
    tab: Tab,
    offer: &CoinOffer,
) {
    let numbers = [
        grouped(offer.remaining),
        grouped(offer.price),
        grouped(offer.price.saturating_mul(offer.remaining)),
    ];
    let end = offer.expires.map_or_else(String::new, |seconds| {
        let date = oteryn_client_ui::house::format_ownership_date(seconds.saturating_mul(1_000));
        date.trim_end_matches(" UTC").to_owned()
    });
    if tab == Tab::Own {
        let status = term(match offer.state {
            0..=2 => "Active",
            4 => "Accepted",
            _ => "Ended",
        });
        let values = numbers.into_iter().chain([status.to_owned(), end]);
        row(commands, skin, cell, OWN, values);
    } else {
        let values = (std::iter::once(offer.name.clone()))
            .chain(numbers)
            .chain([end]);
        row(commands, skin, cell, MARKET, values);
    }
}
pub(super) fn entry(commands: &mut Commands, skin: &Skins, cell: Entity, entry: &CoinEntry) {
    let values = [entry.when.clone(), entry.kind.clone(), entry.coins.clone()];
    row(commands, skin, cell, HISTORY, values);
}

/// An amount of coins; its total stands beside the slider. `reckon` sets the limits.
fn amount(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    state: &State,
    quantity: Quantity,
) {
    let (holder, name, value) = match quantity {
        Quantity::Accept(0) => (
            "coin_market.amount_box",
            "coin_market.amount.sell",
            state.amounts[0],
        ),
        Quantity::Accept(_) => (
            "coin_market.amount_box",
            "coin_market.amount.buy",
            state.amounts[1],
        ),
        Quantity::Create => (
            "coin_market.create.amount_box",
            "coin_market.amount.create",
            state.amounts[2],
        ),
    };
    let holder = commands.spawn((sheet::named(holder), ChildOf(parent))).id();
    let amount = parts::amount(
        commands,
        skin,
        holder,
        AmountSpec {
            min: value.min(STEP),
            max: MOST,
            value,
            step: STEP,
            total: Arc::new(|_| String::new()),
        },
    );
    commands
        .entity(amount)
        .try_insert((quantity, sheet::named(name)))
        .observe(change_amount)
        .entry::<Amount>()
        .and_modify(|mut amount| amount.snap());
}

fn form(commands: &mut Commands, skin: &Skins, parent: Entity, state: &State) {
    let sell = !state.buying;
    let form = commands
        .spawn((sheet::named("coin_market.create_form"), ChildOf(parent)))
        .id();
    label(commands, skin, form, "Create Offer:");
    let area = commands
        .spawn((sheet::named("coin_market.create.columns"), ChildOf(form)))
        .id();
    let types = part(commands, area, "coin_market.create.types");
    for (side, caption, name) in [
        (true, "Sell", "coin_market.create.sell"),
        (false, "Buy", "coin_market.create.buy"),
    ] {
        let radio = commands
            .spawn((
                bevy::ui_widgets::Button,
                bevy::picking::hover::Hovered::default(),
                TabIndex(0),
                source::checkbox_row(false),
                control(state, Operation::Sell(side)),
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
        label(commands, skin, radio, caption);
    }
    gap(commands, area);
    let middle = part(commands, area, "coin_market.create.fields");
    let amounts = line(commands, middle);
    title(commands, skin, amounts, "Amount:");
    amount(commands, skin, amounts, state, Quantity::Create);
    let prices = line(commands, middle);
    title(
        commands,
        skin,
        prices,
        if sell { "Piece Price:" } else { "Price:" },
    );
    price(commands, skin, prices, &state.price);

    let right = part(commands, area, "coin_market.create.sums");
    for (caption, sum, name) in [
        (
            if sell { "Gross Profit:" } else { "Price:" },
            Sum::Gross,
            "coin_market.create.gross",
        ),
        ("Fee:", Sum::Fee, "coin_market.create.fee"),
        (
            if sell {
                "Total Profit:"
            } else {
                "Total Price:"
            },
            Sum::Total,
            "coin_market.create.total",
        ),
    ] {
        if matches!(sum, Sum::Total) {
            separator(commands, right, -3.);
        }
        let sums = line(commands, right);
        title(commands, skin, sums, caption);
        let value = text(commands, skin, sums, "0", None);
        commands.entity(value).try_insert((
            sum,
            Name::new(name),
            TextLayout::justify(Justify::Right),
            column(0., true),
        ));
        parts::icon(commands, skin, sums, COIN, 9.);
    }
    let end = line(commands, form);
    gap(commands, end);
    parts::icon(commands, skin, end, TIBIA_COIN, 12.);
    button(
        commands,
        skin,
        end,
        state,
        Operation::Create,
        ("Create", "coin_market.create"),
    );
}
/// A column of the form, as high as its lines.
fn part(commands: &mut Commands, parent: Entity, name: &'static str) -> Entity {
    commands.spawn((sheet::named(name), ChildOf(parent))).id()
}
/// The title before a field or a sum ends where that starts.
fn title(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) {
    let title = label(commands, skin, parent, value);
    commands.entity(title).try_insert((
        TextLayout::justify(Justify::Right),
        sheet::named("coin_market.create.title"),
    ));
}
fn price(commands: &mut Commands, skin: &Skins, parent: Entity, value: &str) {
    let mut field = EditableText::new(value);
    field.max_characters = Some(12);
    commands.spawn((
        Price,
        TextInput,
        field,
        EditableTextFilter::new(|letter| letter.is_ascii_digit()),
        source::font(skin.font.clone(), false),
        TextColor(source::TEXT_COLOR),
        TextLayout::no_wrap(),
        TextCursorStyle::default(),
        TabIndex(0),
        sheet::named("coin_market.price"),
        source::frame(skin.inset.clone(), [1.; 4]),
        ChildOf(parent),
    ));
}

fn control(state: &State, operation: Operation) -> Control {
    Control {
        generation: state.generation,
        binding: state.binding,
        revision: state.revision,
        operation,
    }
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    state: &State,
    operation: Operation,
    (caption, name): (&str, &'static str),
) {
    let button = commands
        .spawn((
            source::button(skin.buttons.clone(), 43.),
            control(state, operation),
            Name::new(name),
            ChildOf(parent),
        ))
        .try_insert(button_node(43.))
        .observe(activate)
        .id();
    // `reckon` frees a trade once its terms are complete.
    if matches!(
        operation,
        Operation::Accept(_) | Operation::Cancel(_) | Operation::Create
    ) {
        commands.entity(button).try_insert(InteractionDisabled);
    }
    commands.spawn((
        source::button_caption(term(caption), skin.font.clone()),
        ChildOf(button),
    ));
}
