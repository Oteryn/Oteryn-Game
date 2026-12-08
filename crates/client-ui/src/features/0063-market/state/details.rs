//! Catalogue and completed prices are server projections, separate from loaded quotes.
use oteryn_client_runtime::market::CommandStatus;
use oteryn_client_runtime::market::market_details::STATISTICS_RATE_LIMITED;
pub use oteryn_client_runtime::market::market_details::{Filter, Query, Reply, Statistics, Ware};
use oteryn_client_runtime::raw_feature::FeatureCommand;

/// Stock knowledge for the current Market book. Select, Accept and the depot label
/// read this count for the order's item.
///
/// | Event | Precondition | Next state |
/// | --- | --- | --- |
/// | Reselect, refresh or page the same book during one Market open (I1) | `Known(n)`, including a sale debit | Keep `Known(n)` |
/// | Open a book or enter a different definition | Fresh catalogue evidence for that item | `Known(units)` or `Known(0)` from that evidence |
/// | Open, reopen or reselect with no fresh stock projection (I2) | Count is `Unknown` | Request the catalogue. Keep Select and Accept disabled while it is pending |
/// | Catalogue reply | Fresh, matching request contains the open book item | `Known(units)` from its row |
/// | Catalogue reply (I3) | Fresh, exact Depot-only filter with no other predicate, page 0, no next page, open item omitted | `Known(0)`, regardless of other wares on the page |
/// | Resolved catalogue omits the open item without proving zero (I2) | Count is still `Unknown` and the stock projection is fresh | Allow the order-quantity fallback for the off-page item |
/// | Other reply, refusal or omission without stock evidence | No applicable stock evidence | Keep the count. A refusal supplies no fallback evidence |
/// | Confirmed depot move or Market close (I1) | Any count | `Unknown`, with cached and in-flight stock evidence invalidated |
/// | Confirmed sale | Same item and `Known(n)` | `Known(n.saturating_sub(amount))`, with cached and in-flight stock evidence invalidated |
/// | Confirmed sale | Count is `Unknown` or belongs to a different item | Keep the count and invalidate cached and in-flight stock evidence |
/// | Return to Wares or reset the session/activity scope | The book is removed | Clear the book's count |
///
/// A stock reply is fresh when it matches the pending query and page, was requested
/// during this Market open, and survived any intervening stock invalidation.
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
    // A move or close invalidates both the cached page and stock from an in-flight query.
    pending_catalogue_stock: bool,
    catalogue_stock_current: bool,
    shortcut_book: Option<u32>,
    // The form definition can change independently of the loaded book.
    book_depot: (u32, DepotCount),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BookSource {
    #[default]
    Refresh,
    Shortcut,
}

impl Details {
    pub fn depot_count(&self, definition: u32) -> DepotCount {
        if self.book_depot.0 == definition {
            self.book_depot.1
        } else {
            DepotCount::Unknown
        }
    }

    pub fn catalogue_stock_current(&self) -> bool {
        self.catalogue_stock_current
    }

    pub fn book_stock_unknown(&self, definition: u32) -> bool {
        definition != 0 && self.book_depot == (definition, DepotCount::Unknown)
    }

    pub fn depot_sale_limit(&self, definition: u32, maximum: u32) -> u32 {
        if self.pending.is_some() {
            return 0;
        }
        match self.depot_count(definition) {
            DepotCount::Known(units) => units.min(maximum),
            DepotCount::Unknown
                if self.book_depot.0 == definition
                    && self.catalogue_stock_current
                    && !self.items.iter().any(|ware| ware.definition == definition) =>
            {
                maximum
            }
            DepotCount::Unknown => 0,
        }
    }

    pub(super) fn refresh_book(&mut self, definition: u32) {
        if matches!(self.depot_count(definition), DepotCount::Known(_)) {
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
        self.book_depot = (definition, count);
    }

    pub fn invalidate_depot_count(&mut self) {
        self.book_depot.1 = DepotCount::Unknown;
        self.invalidate_catalogue_stock();
    }

    fn invalidate_catalogue_stock(&mut self) {
        self.catalogue_stock_current = false;
        self.pending_catalogue_stock = false;
    }

    pub(super) fn record_sale(&mut self, definition: u32, amount: u32) {
        self.invalidate_catalogue_stock();
        if let DepotCount::Known(units) = self.depot_count(definition) {
            self.book_depot.1 = DepotCount::Known(units.saturating_sub(amount));
        }
    }

    fn update_catalogue_stock(
        &mut self,
        definition: u32,
        filter: &Filter,
        items: &[Ware],
        page: u32,
        has_next: bool,
    ) {
        self.catalogue_stock_current = std::mem::take(&mut self.pending_catalogue_stock);
        if !self.catalogue_stock_current || definition == 0 {
            return;
        }
        let count = catalogue_depot_count(filter, items, definition, page, has_next);
        if matches!(count, DepotCount::Known(_)) {
            self.book_depot.1 = count;
        }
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
    let depot_only = Filter {
        depot_only: true,
        ..Filter::default()
    };
    if *filter == depot_only && page == 0 && !has_next {
        DepotCount::Known(0)
    } else {
        DepotCount::Unknown
    }
}

pub fn shortcut_book(panel: &super::MarketPanel) -> Option<u32> {
    panel.details.shortcut_book.filter(|&definition| {
        panel.view == super::MarketView::Browse && panel.definition == definition
    })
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
    if !panel.selected || panel.details.pending.is_some() {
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
    panel.details.pending_catalogue_stock = panel.open && matches!(query, Query::Catalogue { .. });
    panel.details.pending = Some(query);
    panel.details.pending_book_source = BookSource::Refresh;
    panel.details.feedback = None;
    Some(command)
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
    let reply = match decode_reply(status, bytes) {
        Ok(reply) => reply,
        Err(feedback) => {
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
            let definition = if panel.view == super::MarketView::Browse
                && panel.details.book_depot.0 == panel.definition
            {
                panel.definition
            } else {
                0
            };
            panel
                .details
                .update_catalogue_stock(definition, &filter, &items, page, has_next);
            panel.details.items = items;
            panel.details.categories = categories;
            panel.details.page = page;
            panel.details.has_next = has_next;
        }
        (Query::Statistics { definition }, Reply::Statistics(statistics))
            if definition == statistics.definition =>
        {
            panel.details.statistics = Some(statistics);
        }
        (query, Reply::Refused { code }) => {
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
