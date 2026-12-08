use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MarketView {
    #[default]
    Browse,
    Own,
    History,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarketPanel {
    pub hand_filter: Option<u8>,
    pub hand_positions: std::collections::BTreeMap<u32, Option<u8>>,
    pub hand_pending: Option<u32>,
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
            hand_filter: None,
            hand_positions: Default::default(),
            hand_pending: None,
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

    pub(super) fn sale_pending(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|command| self.sale_definition(command.0).is_some())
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

    pub fn close(&mut self) {
        self.open = false;
        self.details.invalidate_depot_count();
    }

    pub fn matches_hand_filter(&self, definition: u32) -> bool {
        self.hand_filter
            .is_none_or(|hand| self.hand_positions.get(&definition) == Some(&Some(hand)))
    }
}
