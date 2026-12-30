//! OTClient's transaction table over the two histories of the server: the bought products and the
//! coin ledger.
use super::super::offers;
use super::*;

struct Row {
    date: u64,
    amount: i128,
    text: String,
}
struct Table {
    rows: Vec<Row>,
    at: usize,
    /// How many pages there are, once the last one is known.
    pages: Option<usize>,
    more: bool,
}
fn table(state: &State) -> Option<Table> {
    if state.page == Page::Ledger {
        let shown = state.ledger.shown()?;
        let rows = shown
            .entries
            .iter()
            .map(|entry| {
                let mut text = offers::words(entry.kind.split('_'));
                if let Some(offer) = &entry.offer_key {
                    let title = offers::title(&state.titles, offer);
                    text = match entry.quantity {
                        Some(count) if count > 1 => format!("{text}: {count}x {title}"),
                        _ => format!("{text}: {title}"),
                    };
                }
                Row {
                    date: entry.created_at,
                    amount: i128::from(entry.available_delta),
                    text: paid(text, &entry.currency),
                }
            })
            .collect();
        let ends = |page: &CoinHistoryPage| page.next_page_cursor.is_empty();
        Some(state.ledger.table(rows, ends))
    } else {
        let shown = state.purchases.shown()?;
        let rows = shown
            .entries
            .iter()
            .map(|entry| Row {
                date: entry.purchased_at_unix_ms / 1000,
                amount: -i128::from(entry.price),
                text: paid(
                    offers::title(&state.titles, &entry.offer_key),
                    &entry.currency,
                ),
            })
            .collect();
        let ends = |page: &StoreHistoryPage| page.next_page_cursor.is_empty();
        Some(state.purchases.table(rows, ends))
    }
}
fn paid(text: String, currency: &str) -> String {
    if currency == cosmetic_tokens::CURRENCY {
        lfmt!("{text} (cosmetic tokens)", text = text)
    } else {
        text
    }
}
impl<T> Pages<T> {
    fn table(&self, rows: Vec<Row>, ends: impl Fn(&T) -> bool) -> Table {
        let ended = self.pages.last().is_some_and(ends);
        Table {
            rows,
            at: self.at,
            pages: ended.then_some(self.pages.len()),
            more: self.at + 1 < self.pages.len() || !ended,
        }
    }
}
pub(super) fn page(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    key: Key,
    state: &State,
    snapshot: &Snapshot,
) {
    let panel = &snapshot.store;
    let ledger = state.page == Page::Ledger;
    let waiting = snapshot.history.pending || panel.coin_history.pending;
    let ready = idle(panel) && !waiting;
    let switches = row(commands, root);
    let bought = idle(panel) && snapshot.history.selected && !snapshot.history.pending;
    let kind = (key, Kind::History(false));
    choice(
        commands,
        skin,
        switches,
        kind,
        tr!("Purchases"),
        bought,
        !ledger,
    );
    let kind = (key, Kind::Ledger(false));
    choice(
        commands,
        skin,
        switches,
        kind,
        tr!("Coins"),
        idle(panel),
        ledger,
    );
    let list = scrolled(commands, root, if ledger { 6 } else { 5 });
    commands
        .entity(list)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.row_gap = px(0.);
        });
    let texts = [tr!("Date"), tr!("Balance"), tr!("Description")];
    entry(commands, skin, list, texts, source::TEXT_COLOR, HEADER);
    let table = table(state);
    if let Some(table) = &table {
        for (index, row) in table.rows.iter().enumerate() {
            let amount = grouped(u64::try_from(row.amount.unsigned_abs()).unwrap_or(u64::MAX));
            let sign = if row.amount < 0 { "-" } else { "" };
            entry(
                commands,
                skin,
                list,
                [
                    &offers::date(row.date),
                    &format!("{sign}{amount}"),
                    &row.text,
                ],
                if row.amount < 0 { RED } else { GREEN },
                Color::srgba(1., 1., 1., if index % 2 == 0 { 0. } else { 0.07 }),
            );
        }
        if table.rows.is_empty() {
            label(commands, skin, list, tr!("No transactions"));
        }
    }
    if !ledger && !snapshot.history.feedback.is_empty() {
        label(commands, skin, root, &snapshot.history.feedback);
    }
    if waiting && !panel.pending {
        label(
            commands,
            skin,
            root,
            oteryn_client_ui::tr!("Waiting for the server…"),
        );
    }
    let foot = row(commands, root);
    let (at, pages, more) = table.as_ref().map_or((0, None, false), |table| {
        (table.at, table.pages, table.more)
    });
    let back = ready && at > 0;
    button(
        commands,
        skin,
        foot,
        key,
        Kind::HistoryBack,
        tr!("Prev Page"),
        back,
    );
    if table.is_some() {
        let text = pages.map_or_else(
            || lfmt!("Page {}", at + 1),
            |pages| lfmt!("Page {}/{pages}", at + 1, pages = pages),
        );
        label(commands, skin, foot, &text);
    }
    let next = if ledger {
        Kind::Ledger(true)
    } else {
        Kind::History(true)
    };
    button(
        commands,
        skin,
        foot,
        key,
        next,
        tr!("Next Page"),
        ready && more,
    );
}
const HEADER: Color = Color::srgb_u8(54, 54, 54);
fn entry(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    texts: [&str; 3],
    balance: Color,
    fill: Color,
) {
    let row = commands
        .spawn((
            Node {
                width: percent(100.),
                min_height: px(18.),
                column_gap: px(8.),
                padding: UiRect::axes(px(4.), px(2.)),
                flex_shrink: 0.,
                ..default()
            },
            BackgroundColor(fill),
            ChildOf(parent),
        ))
        .id();
    for (index, text) in texts.into_iter().enumerate() {
        let entity = label(commands, skin, row, text);
        let node = match index {
            0 => Node {
                width: px(148.),
                flex_shrink: 0.,
                ..default()
            },
            1 => Node {
                width: px(87.),
                flex_shrink: 0.,
                ..default()
            },
            _ => Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_width: px(0.),
                ..default()
            },
        };
        commands.entity(entity).try_insert(node);
        if index == 1 {
            commands
                .entity(entity)
                .try_insert((TextLayout::justify(Justify::Right), TextColor(balance)));
        }
    }
}
