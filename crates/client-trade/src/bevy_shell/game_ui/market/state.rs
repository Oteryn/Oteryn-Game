//! What the open window shows: the loaded pages, the player's choices and the reads that wait.
use super::{
    terms::{ALL_WEAPONS, UNCLASSIFIED, category, weapon},
    *,
};
use oteryn_client_ui::market::{
    details::{DepotCount, Filter},
    market::MarketRow,
};
use std::collections::BTreeMap;

/// The server's page size for the catalogue, the own offers and the history.
pub(super) const PAGE: usize = 32;
/// The most gold that one offer can move.
pub(in crate::bevy_shell::game_ui) const MOST_GOLD: u64 = 999_999_999_999;
/// The table of sell offers comes first; the wire counts a buy offer as 1 and a sell offer as 2.
pub(super) const SIDES: [u8; 2] = [2, 1];

#[derive(Resource, Default)]
pub struct State {
    pub key: Option<Key>,
    pub seen: Option<MarketPanel>,
    /// What the window shows of `seen`: a read on its way takes nothing away.
    pub shown: Option<MarketPanel>,
    pub sections: Option<sections::Sections>,
    /// What the server said last, as it stands above the bottom row.
    pub said: Vec<&'static str>,
    /// The catalogue has no item for the filter.
    pub nothing: bool,
    pub selected: Option<Ware>,
    /// The item whose offer the player writes.
    pub form_item: Option<u32>,
    /// The chosen offer of each table; without a listed one the first row is chosen.
    pub offers: [Option<[u8; 16]>; 2],
    pub amounts: [u32; 2],
    pub prices: [u64; 2],
    /// The column each table is sorted by, and whether it runs down.
    pub sort: [Option<(usize, bool)>; 2],
    pub sell: Option<bool>,
    pub anonymous: bool,
    pub create_amount: u32,
    /// The whole window has to be drawn again.
    pub dirty: bool,
    /// A choice changed, so the window looks for the parts that show it.
    pub changed: bool,
    pub details_tab: bool,
    pub bootstrap_catalogue: bool,
    pub root: Option<Entity>,
    pub caption: Option<Entity>,
    pub body: Option<Entity>,
    pub pending: Option<(Action, Entity, Entity)>,
    pub character_filter: Option<Action>,
    /// Every loaded page of the catalogue, and the rows of it that pass the hand filter.
    pub wares: Vec<Ware>,
    pub listed: Vec<usize>,
    /// The server's names of the categories, in the order of the names the player reads.
    pub categories: Vec<String>,
    /// The player chose the row of all weapons. The server knows no such category, so the
    /// window reads the whole catalogue and lists the weapons of it.
    pub all_weapons: bool,
    /// With a filter of the window itself, pages are read until this many rows are listed.
    pub wanted: usize,
    /// Every loaded page of the own offers or of the history.
    pub personal: Vec<MarketRow>,
    pub personal_view: MarketView,
    pub names: BTreeMap<u32, String>,
    /// The filter of the loaded wares.
    pub filter: Filter,
    /// Choices made while a read is on its way: the newest one follows the answer.
    pub want: Option<Filter>,
    pub next: Option<u32>,
    pub queued: Option<Kind>,
    /// The end of the item list or of an offer table is in view.
    pub more: [bool; 2],
    pub asked_items: Option<(Filter, u32)>,
    pub asked_book: Option<(u32, u32)>,
    pub asked_personal: u32,
    pub asked_stock: Option<u32>,
    pub funds_due: bool,
    /// The coins are read once when the window opens.
    pub coins_due: bool,
    pub purse: purse::Purse,
    pub trading: bool,
    /// Counted up where a field starts blank or a list starts at its top.
    pub search_epoch: u32,
    pub form_epoch: u32,
    pub items_epoch: u32,
}

pub(super) fn busy(panel: &MarketPanel) -> bool {
    panel.details.pending.is_some() || panel.pending.is_some()
}

/// Puts a page behind the earlier ones; the first page starts the list again.
fn join<T: Clone>(all: &mut Vec<T>, page: u32, rows: &[T]) {
    let start = usize::try_from(page).map_or(0, |page| page.saturating_mul(PAGE));
    all.truncate(if start <= all.len() { start } else { 0 });
    all.extend_from_slice(rows);
}

impl State {
    /// Takes over the pages of the newest answers. A list stays as it is while it is read again.
    pub fn collect(&mut self, panel: &MarketPanel) {
        let details = &panel.details;
        // A list that was read again from an earlier page has its later pages to read as well.
        if let Some(seen) = &self.seen {
            if panel.page < seen.page {
                self.asked_personal = 0;
                self.asked_book = None;
            }
            if details.page < seen.details.page {
                self.asked_items = None;
            }
        }
        if !matches!(details.pending, Some(MarketQuery::Catalogue { .. })) {
            if self.filter != details.filter {
                self.filter = details.filter.clone();
                self.items_epoch += 1;
            }
            join(&mut self.wares, details.page, &details.items);
            for ware in &details.items {
                self.names.insert(ware.definition, ware.name.clone());
            }
        }
        if matches!(&details.pending, Some(MarketQuery::Book { page, .. })
            if *page != panel.page.saturating_add(1))
        {
            self.asked_book = None;
        }
        if !details.categories.is_empty() {
            self.categories.clone_from(&details.categories);
            self.categories.retain(|name| name != UNCLASSIFIED);
            self.categories.sort_by(|a, b| category(a).cmp(category(b)));
        }
        for (definition, item) in &panel.described {
            if !item.name.is_empty() {
                self.names.insert(*definition, item.name.clone());
            }
        }
        if panel.view != self.personal_view {
            self.personal_view = panel.view;
            self.personal.clear();
            self.offers = [None; 2];
            self.sort = [None; 2];
            self.asked_personal = 0;
        }
        if panel.view != MarketView::Browse {
            if panel.pending.is_none() {
                join(&mut self.personal, panel.page, &panel.rows);
            } else if panel.page == 0 {
                self.asked_personal = 0;
            }
        }
        // A refused trade empties the book until it is read again; the choices wait for it.
        if !busy(panel) && !panel.accept_refresh_due() {
            for side in 0..SIDES.len() {
                self.settle(panel, side);
            }
        }
        // A sale lowers the count before the catalogue is read again.
        if let Some(definition) = panel.book_definition()
            && let DepotCount::Known(units) = details.depot_count(definition)
        {
            let units = u64::from(units);
            for ware in self.wares.iter_mut().chain(&mut self.selected) {
                if ware.definition == definition {
                    ware.depot_units = units;
                }
            }
        }
        self.listed = (0..self.wares.len())
            .filter(|index| {
                let ware = &self.wares[*index];
                panel.matches_hand_filter(ware.definition)
                    && (!self.all_weapons || ware.categories.iter().any(|name| weapon(name)))
            })
            .collect();
        let asking = details.pending.is_some()
            || panel.hand_pending.is_some()
            || self.all_weapons && details.has_next;
        self.nothing = self.listed.is_empty() && (self.nothing || !asking);
        self.said = sections::said(self, panel);
    }

    /// The panel as the window shows it. The open book and the gold stay while they are read
    /// again.
    pub(super) fn displayed(&self, panel: &MarketPanel) -> MarketPanel {
        let mut shown = panel.clone();
        shown.pending = None;
        shown.details.pending = None;
        let Some(before) = self
            .shown
            .as_ref()
            .filter(|before| before.scope == panel.scope)
        else {
            return shown;
        };
        let definition = panel.book_definition();
        let reading = match &panel.details.pending {
            Some(MarketQuery::Book {
                definition: asked, ..
            }) => Some(*asked) == definition,
            _ => panel.accept_refresh_due(),
        };
        if reading
            && (panel.view, before.view) == (MarketView::Browse, MarketView::Browse)
            && before.book_definition() == definition
        {
            if shown.rows.is_empty() {
                shown.rows.clone_from(&before.rows);
            }
            if shown.details.statistics.is_none() {
                shown
                    .details
                    .statistics
                    .clone_from(&before.details.statistics);
            }
        }
        let counting = panel.funds_pending || self.trading || self.funds_due;
        if counting && shown.funds.is_none() && shown.funds_feedback.is_none() {
            shown.funds = before.funds;
        }
        shown
    }

    /// How many rows the list of categories has: all items, each category and all weapons.
    pub(super) fn category_rows(&self) -> usize {
        1 + self.categories.len() + usize::from(self.categories.iter().any(|name| weapon(name)))
    }

    /// The caption of a row of the categories; `None` for all items.
    pub(super) fn category_row(&self, row: usize) -> Option<&str> {
        let index = row.checked_sub(1)?;
        Some(match self.categories.get(index) {
            Some(name) => category(name),
            None => ALL_WEAPONS,
        })
    }

    /// The chosen offer stays chosen while it is listed. Another offer in its place, or another
    /// price, never takes over the amount the player set.
    fn settle(&mut self, panel: &MarketPanel, side: usize) {
        let chosen = self.chosen(panel, side).map(|(_, row)| row);
        let offer = chosen.as_ref().map(|row| row.offer);
        let price = chosen.map_or(0, |row| row.price);
        if (self.offers[side], self.prices[side]) != (offer, price) {
            self.offers[side] = offer;
            self.prices[side] = price;
            self.amounts[side] = 1;
        }
    }

    /// Another item starts with a blank form and its first offers.
    pub fn select(&mut self, ware: Ware) {
        self.form_item = Some(ware.definition);
        self.selected = Some(ware);
        self.start_item();
        self.details_tab = false;
    }

    /// Nothing the player set for the item before it applies to the open one.
    pub(super) fn start_item(&mut self) {
        self.offers = [None; 2];
        self.amounts = [1; 2];
        self.sort = [None; 2];
        self.clear_form();
    }

    pub fn clear_form(&mut self) {
        self.form_epoch += 1;
        self.create_amount = 1;
        self.asked_stock = None;
        self.dirty = true;
    }

    pub fn sort_by(&mut self, side: usize, column: usize) {
        if let Some(sort) = self.sort.get_mut(side) {
            let down = matches!(*sort, Some((old, false)) if old == column);
            *sort = Some((column, down));
            self.dirty = true;
        }
    }

    pub fn name(&self, definition: u32) -> &str {
        self.names
            .get(&definition)
            .map_or_else(|| widgets::term("Unknown item"), String::as_str)
    }

    /// The offers of one table in the order the player sees.
    pub fn rows(&self, panel: &MarketPanel, side: usize) -> Vec<MarketRow> {
        let browse = panel.view == MarketView::Browse;
        let source = if browse { &panel.rows } else { &self.personal };
        let mut rows: Vec<_> = source
            .iter()
            .filter(|row| {
                Some(&row.side) == SIDES.get(side)
                    && (!browse || Some(row.definition) == panel.book_definition())
            })
            .cloned()
            .collect();
        if let Some((column, down)) = self.sort.get(side).copied().flatten() {
            rows.sort_by(|a, b| {
                let order = match column {
                    tables::NAME => self.name(a.definition).cmp(self.name(b.definition)),
                    tables::AMOUNT => a.amount.cmp(&b.amount),
                    tables::PRICE => a.price.cmp(&b.price),
                    tables::TOTAL => total(a).cmp(&total(b)),
                    _ => a.state.cmp(&b.state),
                };
                if down { order.reverse() } else { order }
            });
        }
        rows
    }

    pub fn chosen(&self, panel: &MarketPanel, side: usize) -> Option<(usize, MarketRow)> {
        let mut rows = self.rows(panel, side);
        let index = self
            .offers
            .get(side)
            .copied()
            .flatten()
            .and_then(|offer| rows.iter().position(|row| row.offer == offer))
            .unwrap_or(0);
        (index < rows.len()).then(|| (index, rows.swap_remove(index)))
    }
}

/// The gold the server last counted for the character, carried and in the bank.
pub fn gold(panel: &MarketPanel) -> Option<u64> {
    panel
        .funds
        .map(|(carried, bank)| carried.saturating_add(bank))
}

/// The gold a trade can use: the server pays from the bank alone.
pub fn bank(panel: &MarketPanel) -> Option<u64> {
    panel.funds.map(|(_, bank)| bank)
}

pub fn total(row: &MarketRow) -> u64 {
    row.price.saturating_mul(u64::from(row.amount))
}

/// How much of this offer the character can take: the gold in the bank bounds a
/// purchase, the depot a sale.
pub(super) fn limit(panel: &MarketPanel, row: &MarketRow) -> u32 {
    let maximum = row.amount.min(64_000);
    if row.price == 0 || row.state != 1 {
        return 0;
    }
    if row.side == 1 {
        return match panel.details.depot_count(row.definition) {
            DepotCount::Known(units) => units.min(maximum),
            DepotCount::Unknown => 0,
        };
    }
    let gold = bank(panel).unwrap_or(u64::MAX).min(MOST_GOLD);
    u32::try_from(gold / row.price).map_or(maximum, |units| units.min(maximum))
}
