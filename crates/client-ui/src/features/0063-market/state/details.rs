//! Catalogue and completed prices are server projections, separate from loaded quotes.
use oteryn_client_runtime::market::CommandStatus;
use oteryn_client_runtime::market::market_details::STATISTICS_RATE_LIMITED;
pub use oteryn_client_runtime::market::market_details::{Filter, Query, Reply, Statistics, Ware};
use oteryn_client_runtime::raw_feature::FeatureCommand;

/// The Market panel owns the loaded offer rows, the pending command and the
/// matching book's depot count. Every sale uses [super::MarketPanel::sale_limit].
///
/// | Event | Precondition | Next state |
/// | --- | --- | --- |
/// | 1. Reselect, refresh or page the same book | Existing count for the item | Preserve it, including a confirmed sale debit. Replace the offer rows on a correlated book reply. |
/// | 2. Open a different book or activate a fresh catalogue row | Fresh catalogue stock evidence for that item | Seed the count from the matching row or complete Depot-only evidence. Otherwise start at `Unknown`. |
/// | 3. Open or reopen from toolbar or Task Board | Market selected and open, details slot free, no trade or shortcut awaiting completion | Bootstrap can refresh the displayed catalogue. An unknown Browse book with a sale entry point reads stock if its lookup can advance. Sales require a resolved positive count. |
/// | 4. Fresh catalogue reply includes the retained item | Any tab, including My Offers after Apply | Replace the retained count with the row's units, including zero. |
/// | 5. Complete exact Depot-only page omits the item | Page zero and no next page | Set `Known(0)`. |
/// | 6. Search, combined filter or incomplete page omits the item | No applicable stock evidence | Preserve the count. An unknown Browse book can scan Depot-only pages without changing the displayed filter or page. |
/// | 7. Stock lookup reply or refusal | Correlated and survived invalidation | Use matching units, continue on the next page, or establish zero at the end of the scan. A refusal stops automatic lookup until fresh evidence or invalidation. |
/// | 8. Close or confirm a depot move, including restock | Any stock state | Invalidate the count and catalogue evidence, including in-flight stock. Retain any pending sale across close and reopen. |
/// | 9. Submit or confirm a sale | A sale holds the market command slot through confirmation, including while closed | Confirmation debits known stock, invalidates catalogue evidence and reduces or removes the filled row before requesting the refreshed book. |
/// | 10. Refuse a sale | Any view, including while closed | Release the slot. Remove an unavailable order or invalidate stock on insufficient items. Other refusals preserve the remaining evidence. |
/// | 11. Return to Wares or reset the session/activity scope | Wares clears the book definition. Scope reset replaces Details and can retain the panel definition and rows. | Clear book stock ownership. |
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
    pub statistics: Option<Statistics>,
    pub pending: Option<Query>,
    pub feedback: Option<&'static str>,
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
        self.book_stock = BookStock {
            definition,
            count,
            lookup_page: (count == DepotCount::Unknown).then_some(0),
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

/// A Task Board shortcut owns the reply slot until its correlated reply drains.
/// Keep this in the mailbox so waiting, buffering and cancellation leave the panel intact.
#[derive(Debug, Default)]
pub struct OpenBook {
    pending: Option<Query>,
    discard: bool,
    ready: Option<Reply>,
}

impl OpenBook {
    #[must_use]
    pub fn is_waiting(&self) -> bool {
        self.pending.is_some()
    }

    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.is_waiting() || self.ready.is_some()
    }

    pub fn request(
        &mut self,
        panel: &super::MarketPanel,
        definition: u32,
    ) -> Option<FeatureCommand> {
        if self.is_busy()
            || !panel.selected
            || panel.pending.is_some()
            || panel.details.pending.is_some()
        {
            return None;
        }
        let query = Query::Book {
            definition,
            page: 0,
        };
        let command = encode(&query)?;
        self.pending = Some(query);
        Some(command)
    }

    pub fn cancel(&mut self) {
        self.discard = self.is_waiting();
        self.ready = None;
    }

    /// Returns whether the shortcut consumed the reply, or its Task Board feedback.
    pub fn receive(
        &mut self,
        command: &FeatureCommand,
        status: CommandStatus,
        bytes: &[u8],
    ) -> Result<bool, &'static str> {
        let Some(expected) = &self.pending else {
            return Ok(false);
        };
        let wire = oteryn_client_runtime::market::market_details::decode_query(&command.payload);
        if wire.as_ref().ok() != Some(expected) {
            return Ok(false);
        }
        let expected = self.pending.take();
        if std::mem::take(&mut self.discard) {
            return Ok(true);
        }
        match (expected, decode_reply(status, bytes)?) {
            (
                Some(query),
                book @ Reply::Book {
                    definition, page, ..
                },
            ) if query == (Query::Book { definition, page }) => {
                self.ready = Some(book);
                Ok(true)
            }
            (_, Reply::Refused { code }) => Err(super::protocol::refusal(code)),
            _ => Err("Market query refused or mismatched"),
        }
    }

    pub fn finish(&mut self, panel: &mut super::MarketPanel, present: bool) -> bool {
        if !present {
            self.cancel();
            return false;
        }
        let Some(book) = self.ready.take() else {
            return false;
        };
        apply_book(panel, book, BookSource::Shortcut);
        panel.details.feedback = None;
        panel.open = true;
        true
    }
}

fn encode(query: &Query) -> Option<FeatureCommand> {
    Some(FeatureCommand {
        capability: super::market::CAPABILITY_MARKET_V1,
        kind: oteryn_client_runtime::market::market_details::COMMAND_TYPE_MARKET_DETAILS,
        payload: oteryn_client_runtime::market::market_details::encode_query(query).ok()?,
    })
}

pub fn request(panel: &mut super::MarketPanel, mut query: Query) -> Option<FeatureCommand> {
    if !panel.selected || panel.details.pending.is_some() || panel.sale_pending() {
        return None;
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
    panel.details.feedback = None;
    Some(command)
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
                .any(|ware| ware.definition == book.definition)))
    .then_some(book.lookup_page)
    .flatten();
    if !details.catalogue_stock_current && (bootstrap || lookup.is_some()) {
        return request(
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
    Some(command)
}

pub fn cancel_request(panel: &mut super::MarketPanel) {
    panel.details.pending = None;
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
    request_open_book(panel, definition, BookSource::Shortcut)
}

fn request_open_book(
    panel: &mut super::MarketPanel,
    definition: u32,
    source: BookSource,
) -> Option<FeatureCommand> {
    let command = request(
        panel,
        Query::Book {
            definition,
            page: 0,
        },
    )?;
    panel.details.pending_book_source = source;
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
        panel.details.refresh_book(definition);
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
    let reply = match decode_reply(status, bytes) {
        Ok(reply) => reply,
        Err(feedback) => {
            panel.details.refuse_catalogue_read(read);
            panel.details.feedback = Some(feedback);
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
            panel.details.feedback = Some("Market query refused or mismatched");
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
