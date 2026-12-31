//! Catalogue and completed prices are server projections, separate from loaded quotes.
use oteryn_client_runtime::market::CommandStatus;
use oteryn_client_runtime::market::market_details::STATISTICS_RATE_LIMITED;
pub use oteryn_client_runtime::market::market_details::{Filter, Query, Reply, Statistics, Ware};
use oteryn_client_runtime::raw_feature::FeatureCommand;

#[path = "details_shortcut.rs"]
mod shortcut;
pub use shortcut::OpenBook;

/// The Market panel owns the loaded offer rows, the pending command and the
/// matching book's depot count. Every sale uses [super::MarketPanel::sale_limit].
///
/// | Event | Precondition | Next state |
/// | --- | --- | --- |
/// | 1. Reselect, refresh or page the same book | Existing count for the item | Preserve it, including a confirmed sale debit. Replace the offer rows on a correlated book reply. |
/// | 2. Open a different book or activate a fresh catalogue row | Fresh catalogue stock evidence for that item | Seed the count from the matching row or complete Depot-only evidence. Otherwise start at `Unknown`. |
/// | 3. Open or reopen from toolbar or Task Board | Market selected and open, details slot free, no trade or shortcut awaiting completion | Bootstrap can refresh the displayed catalogue. An unknown Browse book with a sale entry point, or one the player chose to sell from, reads stock if its lookup can advance. Sales require a resolved positive count. |
/// | 4. Fresh catalogue reply includes the retained item | Any tab, including My Offers after Apply | Replace the retained count with the row's units, including zero. |
/// | 5. Complete exact Depot-only page omits the item | Page zero and no next page | Set `Known(0)`. |
/// | 6. Search, combined filter or incomplete page omits the item | No applicable stock evidence | Preserve the count. An unknown Browse book can scan Depot-only pages without changing the displayed filter or page. |
/// | 7. Stock lookup reply or refusal | Correlated and survived invalidation | Use matching units, continue on the next page, or establish zero at the end of the scan. A refusal stops automatic lookup until fresh evidence or invalidation. |
/// | 8. Close or confirm a depot move, including restock | Any stock state | Invalidate the count and catalogue evidence, including in-flight stock. Retain any pending sale across close and reopen. |
/// | 9. Submit or confirm a sale | A sale holds the market command slot through confirmation, including while closed | Confirmation debits known stock, invalidates catalogue evidence and reduces or removes the filled row before requesting the refreshed book. |
/// | 10. Refuse a sale | Any view, including while closed | Release the slot. Code 6 clears the selection and quantity, invalidates the stale page and schedules a correlated refresh. Its reply determines whether the order closed or has a live remainder. Retain the definition and page while closed or a shortcut holds the read slot. A different book or scope supersedes the refresh. Insufficient items invalidate stock. |
/// | 11. Refuse an Accept purchase with code 6 | Accept selected offer or confirmed row purchase | Clear the selection and quantity. Confirmation has already consumed the quote. Use the same refresh and deferral as a refused sale. |
/// | 12. Catalogue filter or page omits the selected book's ware | The retained book owns that definition | Keep its selection and display data for Details, Current Offers and Offers, including across personal tabs. |
/// | 13. Return to Wares or reset session, activity or native window state | Wares clears the book definition. Scope reset replaces Details. Close resets the native selection and invalidates stock. | Clear the corresponding book ownership or native selection. |
/// | 14. Refuse a book, catalogue or statistics read, then run an automatic read | Bootstrap, stock lookup or another automatic refresh follows the refusal | Preserve the refusal through the automatic request and reply. The next explicit query clears it. A Stash book retains the requested definition even if it is refused. |
///
/// Fresh stock evidence must match the pending query and survive any intervening
/// invalidation. Pending reads, pending commands, unknown stock and known zero
/// all yield a zero sale limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DepotCount {
    Known(u32),
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub presentation_selected: bool,
    pub filter: Filter,
    pub categories: Vec<String>,
    pub items: Vec<Ware>,
    pub page: u32,
    pub has_next: bool,
    pub book_has_next: bool,
    /// The first page of the shown book; later pages follow it in the rows.
    book_first_page: u32,
    pub statistics: Option<Statistics>,
    pub pending: Option<Query>,
    pub feedback: Option<&'static str>,
    /// A refused Accept invalidated the loaded page and still needs a read.
    pub(super) accept_refresh: Option<(u32, u32)>,
    pending_automatic: bool,
    pending_book_source: BookSource,
    pending_catalogue_stock: CatalogueRead,
    catalogue_stock_current: bool,
    shortcut_book: Option<u32>,
    book_stock: BookStock,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BookSource {
    #[default]
    Refresh,
    Shortcut,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct BookStock {
    definition: u32,
    count: DepotCount,
    lookup_page: Option<u32>,
    /// The player asked to sell this book's item, so its stock is worth a lookup.
    sale_requested: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CatalogueRead {
    #[default]
    None,
    Visible,
    Lookup {
        current: bool,
    },
}

impl Details {
    /// Where a repeated read of the shown book starts.
    pub fn book_first_page(&self) -> u32 {
        self.book_first_page
    }

    pub(super) fn retained_book(&self) -> Option<u32> {
        (self.book_stock.definition != 0).then_some(self.book_stock.definition)
    }

    pub fn depot_count(&self, definition: u32) -> DepotCount {
        if self.book_stock.definition == definition {
            self.book_stock.count
        } else {
            DepotCount::Unknown
        }
    }

    pub(super) fn refresh_book(&mut self, definition: u32) {
        if self.book_stock.definition == definition {
            return;
        }
        let count = if definition != 0 && self.catalogue_stock_current {
            catalogue_depot_count(
                &self.filter,
                &self.items,
                definition,
                self.page,
                self.has_next,
            )
        } else {
            DepotCount::Unknown
        };
        self.shortcut_book = None;
        self.accept_refresh = None;
        self.book_stock = BookStock {
            definition,
            count,
            lookup_page: (count == DepotCount::Unknown).then_some(0),
            sale_requested: false,
        };
    }

    pub fn invalidate_depot_count(&mut self) {
        self.book_stock.count = DepotCount::Unknown;
        self.book_stock.lookup_page = Some(0);
        self.invalidate_catalogue_stock();
    }

    fn invalidate_catalogue_stock(&mut self) {
        self.catalogue_stock_current = false;
        self.pending_catalogue_stock = match self.pending_catalogue_stock {
            CatalogueRead::Lookup { .. } => CatalogueRead::Lookup { current: false },
            _ => CatalogueRead::None,
        };
    }

    pub(super) fn record_sale(&mut self, definition: u32, amount: u32) {
        self.invalidate_catalogue_stock();
        if let DepotCount::Known(units) = self.depot_count(definition) {
            self.book_stock.count = DepotCount::Known(units.saturating_sub(amount));
        }
    }

    fn finish_catalogue_read(
        &mut self,
        read: CatalogueRead,
        filter: &Filter,
        items: &[Ware],
        page: u32,
        has_next: bool,
    ) {
        let definition = self.book_stock.definition;
        if matches!(read, CatalogueRead::Lookup { current: false }) {
            return;
        }
        if read == CatalogueRead::Visible {
            self.catalogue_stock_current = true;
        }
        if definition == 0 || read == CatalogueRead::None {
            return;
        }
        let count = catalogue_depot_count(filter, items, definition, page, has_next);
        match (count, read) {
            (DepotCount::Known(_), _) => self.book_stock.count = count,
            (DepotCount::Unknown, CatalogueRead::Lookup { .. }) if !has_next => {
                self.book_stock.count = DepotCount::Known(0);
            }
            _ => {}
        }
        self.book_stock.lookup_page = match self.book_stock.count {
            DepotCount::Known(_) => None,
            DepotCount::Unknown if matches!(read, CatalogueRead::Lookup { .. }) => {
                page.checked_add(1)
            }
            DepotCount::Unknown => Some(0),
        };
    }

    fn refuse_catalogue_read(&mut self, read: CatalogueRead) {
        if matches!(
            read,
            CatalogueRead::Visible | CatalogueRead::Lookup { current: true }
        ) {
            self.book_stock.lookup_page = None;
        }
    }
}

fn depot_filter() -> Filter {
    Filter {
        depot_only: true,
        ..Filter::default()
    }
}

fn catalogue_depot_count(
    filter: &Filter,
    items: &[Ware],
    definition: u32,
    page: u32,
    has_next: bool,
) -> DepotCount {
    if let Some(ware) = items.iter().find(|ware| ware.definition == definition) {
        return DepotCount::Known(u32::try_from(ware.depot_units).unwrap_or(u32::MAX));
    }
    if *filter == depot_filter() && page == 0 && !has_next {
        DepotCount::Known(0)
    } else {
        DepotCount::Unknown
    }
}

pub fn shortcut_book(panel: &super::MarketPanel) -> Option<u32> {
    let definition = panel.definition;
    (panel.view == super::MarketView::Browse
        && definition != 0
        && (panel.details.shortcut_book == Some(definition)
            || (panel.details.book_stock.definition == definition
                && !panel
                    .details
                    .items
                    .iter()
                    .any(|ware| ware.definition == definition))))
    .then_some(definition)
}

fn encode(query: &Query) -> Option<FeatureCommand> {
    Some(FeatureCommand {
        capability: super::market::CAPABILITY_MARKET_V1,
        kind: oteryn_client_runtime::market::market_details::COMMAND_TYPE_MARKET_DETAILS,
        payload: oteryn_client_runtime::market::market_details::encode_query(query).ok()?,
    })
}

pub fn request(panel: &mut super::MarketPanel, query: Query) -> Option<FeatureCommand> {
    request_read(panel, query, false)
}

pub fn request_automatic(panel: &mut super::MarketPanel, query: Query) -> Option<FeatureCommand> {
    request_read(panel, query, true)
}

fn continues_book(panel: &super::MarketPanel, definition: u32, page: u32) -> bool {
    panel.view == super::MarketView::Browse
        && panel.book_definition() == Some(definition)
        && panel.details.statistics.is_some()
        && panel.page.checked_add(1) == Some(page)
}

fn request_read(
    panel: &mut super::MarketPanel,
    mut query: Query,
    automatic: bool,
) -> Option<FeatureCommand> {
    if !panel.selected || panel.details.pending.is_some() {
        return None;
    }
    if let Some(pending) = &panel.pending {
        // A read of the same purchase page can reconcile its display while
        // the receipt still owns the trade slot.
        let purchase_book = pending.0.action == 8
            && panel.sale_definition(pending.0).is_none()
            && matches!(query, Query::Book { definition, page }
                if definition == panel.definition
                    && (page == panel.page || page == panel.details.book_first_page));
        if !purchase_book && (panel.trade_pending() || matches!(query, Query::Book { .. })) {
            return None;
        }
    }
    if !panel.details.presentation_selected
        && let Query::Catalogue { filter, .. } = &mut query
    {
        filter.forge_tier = None;
    }
    let command = encode(&query)?;
    match &query {
        Query::Catalogue { filter, .. } if *filter != panel.details.filter => {
            panel.details.filter = filter.clone();
            panel.details.items.clear();
            panel.details.catalogue_stock_current = false;
            panel.details.categories.clear();
            panel.details.page = 0;
            panel.details.has_next = false;
        }
        Query::Catalogue { .. } => {}
        // The shown rows stay while the next page of the same book is read.
        Query::Book { definition, page } if continues_book(panel, *definition, *page) => {}
        Query::Book { .. } => {
            panel.selected_offer = None;
            panel.rows.clear();
            panel.details.statistics = None;
        }
        Query::Statistics { definition } => {
            if panel
                .details
                .statistics
                .as_ref()
                .is_some_and(|s| s.definition != *definition)
            {
                panel.details.statistics = None;
            }
        }
    }
    if panel.open && matches!(query, Query::Catalogue { .. }) {
        panel.details.pending_catalogue_stock = CatalogueRead::Visible;
    }
    panel.details.pending = Some(query);
    panel.details.pending_book_source = BookSource::Refresh;
    panel.details.pending_automatic = automatic;
    if !automatic {
        panel.details.feedback = None;
    }
    Some(command)
}

/// Loads the open book's stock for a sale when neither its rows nor the listed wares did.
/// Choosing Sell again retries a refused lookup.
pub fn request_sale_stock(panel: &mut super::MarketPanel) -> bool {
    let open = panel.view == super::MarketView::Browse && panel.book_definition().is_some();
    let book = &mut panel.details.book_stock;
    if !open || book.count != DepotCount::Unknown {
        return false;
    }
    book.sale_requested = true;
    book.lookup_page.get_or_insert(0);
    true
}

/// Select the next read under the same panel lock used to start and settle sales.
pub fn request_stock_refresh(
    panel: &mut super::MarketPanel,
    bootstrap: bool,
) -> Option<FeatureCommand> {
    if !panel.selected || !panel.open || panel.trade_pending() || panel.details.pending.is_some() {
        return None;
    }
    let details = &panel.details;
    let book = &details.book_stock;
    let lookup = (panel.view == super::MarketView::Browse
        && panel.definition != 0
        && book.definition == panel.definition
        && book.count == DepotCount::Unknown
        && (panel
            .rows
            .iter()
            .any(|row| row.side == 1 && row.state == 1 && row.definition == book.definition)
            || details
                .items
                .iter()
                .any(|ware| ware.definition == book.definition)
            || book.sale_requested))
        .then_some(book.lookup_page)
        .flatten();
    if !details.catalogue_stock_current && (bootstrap || lookup.is_some()) {
        return request_automatic(
            panel,
            Query::Catalogue {
                filter: details.filter.clone(),
                page: details.page,
            },
        );
    }
    let page = lookup?;
    let query = Query::Catalogue {
        filter: depot_filter(),
        page,
    };
    let command = encode(&query)?;
    panel.details.pending = Some(query);
    panel.details.pending_catalogue_stock = CatalogueRead::Lookup { current: true };
    panel.details.pending_automatic = true;
    Some(command)
}

pub fn cancel_request(panel: &mut super::MarketPanel, feedback: &'static str) {
    panel.details.pending = None;
    let automatic = std::mem::take(&mut panel.details.pending_automatic);
    if !automatic || panel.details.feedback.is_none() {
        panel.details.feedback = Some(feedback);
    }
    let read = std::mem::take(&mut panel.details.pending_catalogue_stock);
    panel.details.refuse_catalogue_read(read);
}

pub fn request_catalogue_book(
    panel: &mut super::MarketPanel,
    definition: u32,
) -> Option<FeatureCommand> {
    request(
        panel,
        Query::Book {
            definition,
            page: 0,
        },
    )
}

pub fn request_stash_book(
    panel: &mut super::MarketPanel,
    definition: u32,
) -> Option<FeatureCommand> {
    let command = request(
        panel,
        Query::Book {
            definition,
            page: 0,
        },
    )?;
    panel.view = super::MarketView::Browse;
    panel.definition = definition;
    panel.page = 0;
    panel.details.book_has_next = false;
    panel.details.refresh_book(definition);
    panel.details.shortcut_book = Some(definition);
    panel.details.pending_book_source = BookSource::Shortcut;
    Some(command)
}

fn decode_reply(status: CommandStatus, bytes: &[u8]) -> Result<Reply, &'static str> {
    match status {
        CommandStatus::Accepted | CommandStatus::DuplicateReplay => {
            oteryn_client_runtime::market::market_details::decode_reply(bytes)
                .map_err(|_| "Invalid market projection")
        }
        CommandStatus::Rejected => Err("The server rejected the market query"),
        CommandStatus::DuplicateOutcomeExpired => {
            Err("The previous market query result expired. Please try again.")
        }
    }
}

fn apply_book(panel: &mut super::MarketPanel, book: Reply, source: BookSource) {
    if let Reply::Book {
        definition,
        page,
        rows,
        statistics,
        has_next,
    } = book
    {
        if continues_book(panel, definition, page) {
            for row in rows {
                // An offer that moved to this page since the last read is already shown, with
                // the amount it had then.
                if let Some(shown) = panel.rows.iter_mut().find(|shown| shown.offer == row.offer) {
                    *shown = row;
                } else {
                    panel.rows.push(row);
                }
            }
            panel.page = page;
            panel.details.statistics = Some(statistics);
            panel.details.book_has_next = has_next;
            return;
        }
        panel.details.refresh_book(definition);
        panel.details.book_first_page = page;
        panel.details.accept_refresh = None;
        panel.selected_offer = None;
        panel.view = super::MarketView::Browse;
        panel.definition = definition;
        panel.details.shortcut_book = (source == BookSource::Shortcut
            || !panel
                .details
                .items
                .iter()
                .any(|ware| ware.definition == definition))
        .then_some(definition);
        panel.page = page;
        panel.rows = rows;
        panel.details.statistics = Some(statistics);
        panel.details.book_has_next = has_next;
    }
}

pub fn apply(
    panel: &mut super::MarketPanel,
    command: &FeatureCommand,
    status: CommandStatus,
    bytes: &[u8],
) -> bool {
    let Ok(query) = oteryn_client_runtime::market::market_details::decode_query(&command.payload)
    else {
        return false;
    };
    if panel.details.pending.as_ref() != Some(&query) {
        return false;
    }
    panel.details.pending = None;
    let book_source = std::mem::take(&mut panel.details.pending_book_source);
    let read = std::mem::take(&mut panel.details.pending_catalogue_stock);
    let preserve_feedback =
        std::mem::take(&mut panel.details.pending_automatic) && panel.details.feedback.is_some();
    let reply = match decode_reply(status, bytes) {
        Ok(reply) => reply,
        Err(feedback) => {
            panel.details.refuse_catalogue_read(read);
            if !preserve_feedback {
                panel.details.feedback = Some(feedback);
            }
            return false;
        }
    };
    match (query, reply) {
        (
            query @ Query::Book { .. },
            book @ Reply::Book {
                definition, page, ..
            },
        ) if query == (Query::Book { definition, page }) => {
            apply_book(panel, book, book_source);
        }
        (
            Query::Catalogue {
                filter,
                page: expected,
            },
            Reply::Catalogue {
                items,
                categories,
                page,
                has_next,
            },
        ) if page == expected => {
            panel
                .details
                .finish_catalogue_read(read, &filter, &items, page, has_next);
            if !matches!(read, CatalogueRead::Lookup { .. }) {
                panel.details.items = items;
                panel.details.categories = categories;
                panel.details.page = page;
                panel.details.has_next = has_next;
            }
        }
        (Query::Statistics { definition }, Reply::Statistics(statistics))
            if definition == statistics.definition =>
        {
            panel.details.statistics = Some(statistics);
        }
        (query, Reply::Refused { code }) => {
            panel.details.refuse_catalogue_read(read);
            if preserve_feedback {
                return false;
            }
            panel.details.feedback = Some(match (query, code) {
                (Query::Catalogue { filter, .. }, 9) if filter.forge_tier.is_some() => {
                    "Tier-filtered catalogue unavailable. Close any active trade and try again."
                }
                (Query::Catalogue { .. }, 9) => "Market metadata is unavailable",
                (Query::Statistics { .. }, STATISTICS_RATE_LIMITED) => {
                    "Too many market statistics requests. Please wait and try again."
                }
                _ => super::protocol::refusal(code),
            });
            return false;
        }
        _ => {
            panel.details.refuse_catalogue_read(read);
            if !preserve_feedback {
                panel.details.feedback = Some("Market query refused or mismatched");
            }
            return false;
        }
    }
    true
}
pub fn statistics_text(panel: &super::MarketPanel) -> String {
    let Some(stats) = panel
        .details
        .statistics
        .as_ref()
        .filter(|s| s.definition == panel.definition)
    else {
        return "30-day completed trades: not loaded".into();
    };
    if stats.trades == 0 {
        return "30-day completed trades: none; prices unavailable".into();
    }
    let side = |name, value: &oteryn_client_runtime::market::market_details::PriceSummary| {
        let price = |v: Option<u64>| v.map_or_else(|| "—".into(), |v| v.to_string());
        format!(
            "{name}: {} trades · {} units · min {} · max {} · average {}",
            value.trades,
            value.units,
            price(value.minimum),
            price(value.maximum),
            price(value.average)
        )
    };
    format!(
        "30-day completed trades (server snapshot): {} · {} units · min {} · max {} · average {}\r\n{}\r\n{}",
        stats.trades,
        stats.units,
        stats.minimum.map_or_else(|| "—".into(), |v| v.to_string()),
        stats.maximum.map_or_else(|| "—".into(), |v| v.to_string()),
        stats.average.map_or_else(|| "—".into(), |v| v.to_string()),
        side("Buy offers", &stats.buy),
        side("Sell offers", &stats.sell)
    )
}
