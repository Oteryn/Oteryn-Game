use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MarketView {
    #[default]
    Browse,
    Own,
    History,
}

/// What the server tells about an item definition.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Described {
    pub name: String,
    pub attributes: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketPanel {
    /// Counts the activities the open window went through; each starts without the pages, the
    /// catalogue and the gold of the one before.
    pub scope: u32,
    pub hand_filter: Option<u8>,
    pub hand_positions: std::collections::BTreeMap<u32, Option<u8>>,
    pub hand_pending: Option<u32>,
    /// Lookups without an answer; skipped until the hand filter is used again.
    pub hand_failed: std::collections::BTreeSet<u32>,
    /// Names and attributes the server gave for items the window shows; an item it does not
    /// describe has an empty entry, so it is asked for once.
    pub described: std::collections::BTreeMap<u32, Described>,
    pub describe_pending: Option<u32>,
    pub funds: Option<(u64, u64)>,
    pub funds_pending: bool,
    pub funds_feedback: Option<&'static str>,
    pub coins: CoinPanel,
    pub details: super::details::Details,
    pub selected: bool,
    /// Zero shows both sides; one buy, two sell. Applies to the loaded page.
    pub side_filter: u8,
    pub open: bool,
    pub view: MarketView,
    pub definition: u32,
    pub amount: u32,
    pub price: u64,
    pub sell: bool,
    pub anonymous: bool,
    pub page: u32,
    pub selected_offer: Option<[u8; 16]>,
    pub rows: Vec<market::MarketRow>,
    pub pending: Option<MarketCommand>,
    pub feedback: Option<&'static str>,
}
impl Default for MarketPanel {
    fn default() -> Self {
        Self {
            scope: 0,
            hand_filter: None,
            hand_positions: Default::default(),
            hand_pending: None,
            hand_failed: Default::default(),
            described: Default::default(),
            describe_pending: None,
            funds: None,
            funds_pending: false,
            funds_feedback: None,
            coins: CoinPanel::default(),
            details: Default::default(),
            selected: false,
            side_filter: 0,
            open: false,
            view: MarketView::Browse,
            definition: 0,
            amount: 1,
            price: 1,
            sell: true,
            anonymous: false,
            page: 0,
            selected_offer: None,
            rows: Vec::new(),
            pending: None,
            feedback: None,
        }
    }
}

impl MarketPanel {
    pub fn book_definition(&self) -> Option<u32> {
        self.details
            .retained_book()
            .filter(|&id| id == self.definition)
    }

    pub fn accept_refresh_due(&self) -> bool {
        self.view == MarketView::Browse
            && self.details.accept_refresh == Some((self.definition, self.page))
    }

    pub fn clear_accept_refresh(&mut self) {
        self.details.accept_refresh = None;
    }

    pub fn request_automatic_refresh(&mut self) -> Option<MarketCommand> {
        super::protocol::request_market(self, super::Intent::Refresh, true)
    }

    /// The next page of the shown own offers or history, read without the player's request.
    pub fn request_next_page(&mut self) -> Option<MarketCommand> {
        super::protocol::request_market(self, super::Intent::NextPage, true)
    }

    pub fn request_legacy_book(&mut self, definition: u32) -> Option<MarketCommand> {
        if definition == 0
            || !self.selected
            || self.pending.is_some()
            || self.details.pending.is_some()
        {
            return None;
        }
        self.definition = definition;
        self.view = MarketView::Browse;
        // The previous page belonged to another listing.
        self.page = 0;
        self.rows.clear();
        self.selected_offer = None;
        if self.book_definition() != Some(definition) {
            self.details.refresh_book(definition);
            self.details.statistics = None;
            self.details.book_has_next = false;
        }
        super::protocol::request(self, super::Intent::Browse)
    }

    /// The shared stock gate for sale controls and submission under the mailbox lock.
    pub fn sale_limit(&self, definition: u32, maximum: u32) -> u32 {
        if self.pending.is_some() || self.details.pending.is_some() {
            return 0;
        }
        match self.details.depot_count(definition) {
            super::details::DepotCount::Known(units) => units.min(maximum),
            super::details::DepotCount::Unknown => 0,
        }
    }

    pub fn offer_selectable(&self, row: &market::MarketRow) -> bool {
        row.state == 1
            && (self.view != MarketView::Browse
                || row.side != 1
                || self.sale_limit(row.definition, row.amount) > 0)
    }

    pub fn trade_pending(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|command| command.0.action >= 5)
    }

    pub(super) fn sale_definition(&self, request: market::MarketRequest) -> Option<u32> {
        match request.action {
            6 => Some(request.definition),
            8 => self
                .rows
                .iter()
                .find(|row| row.offer == request.offer && row.side == 1)
                .map(|row| row.definition),
            _ => None,
        }
    }

    pub fn cancel_send(&mut self, request: &MarketCommand) {
        if self.pending.as_ref() == Some(request) {
            self.pending = None;
            self.feedback = Some(tr!("The session has ended"));
        }
    }

    pub fn reset_activity_scope(&mut self) {
        self.pending = None;
        // Negotiated with the session, not per activity.
        let presentation_selected = self.details.presentation_selected;
        self.details = Default::default();
        self.details.presentation_selected = presentation_selected;
        self.hand_pending = None;
        self.hand_positions.clear();
        self.hand_failed.clear();
        self.described.clear();
        self.describe_pending = None;
        self.funds_pending = false;
        self.funds = None;
        self.funds_feedback = None;
        self.scope = self.scope.wrapping_add(1);
    }

    pub fn close(&mut self) {
        self.open = false;
        self.details.invalidate_depot_count();
    }

    pub fn matches_hand_filter(&self, definition: u32) -> bool {
        self.hand_filter
            .is_none_or(|hand| self.hand_positions.get(&definition) == Some(&Some(hand)))
    }
}
