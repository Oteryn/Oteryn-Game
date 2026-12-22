//! Names the purchase a trade result and an inventory change belong to (capability 629).
use super::{EntityRef, LiveShop, Quote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purchase {
    /// The merchant it was ordered from; another merchant's shop does not show it.
    pub(super) npc: EntityRef,
    /// "5 × Rope", as it was ordered.
    units: String,
    command_id: Option<u64>,
    accepted: Option<bool>,
    delivered: bool,
}

impl Purchase {
    pub(super) fn new(npc: EntityRef, units: String) -> Self {
        Self {
            npc,
            units,
            command_id: None,
            accepted: None,
            delivered: false,
        }
    }
    pub(super) fn settle(&mut self, accepted: bool) {
        self.accepted.get_or_insert(accepted);
    }
    /// An order dropped without a reply or a delivery has no outcome to show.
    pub(super) fn is_settled(&self) -> bool {
        self.delivered || self.accepted.is_some()
    }
}

impl LiveShop {
    pub(super) fn units_text(&self, quote: Quote, amount: u32) -> String {
        let units = u64::from(quote.count) * u64::from(amount);
        let name = self
            .quote_name(quote)
            .map_or_else(|| format!("item #{}", quote.item), str::to_owned);
        format!("{units} × {name}")
    }
    /// Binds the queued purchase to the command that carries it.
    pub fn purchase_sent(&mut self, command_id: u64) {
        if let Some(purchase) = self
            .purchase
            .as_mut()
            .filter(|purchase| purchase.accepted.is_none())
        {
            purchase.command_id = Some(command_id);
        }
    }
    /// The inventory now holds the items of these purchase commands.
    pub fn purchases_delivered(&mut self, command_ids: &[u64]) {
        if let Some(purchase) = &mut self.purchase
            && purchase
                .command_id
                .is_some_and(|id| command_ids.contains(&id))
        {
            purchase.delivered = true;
        }
    }
    #[must_use]
    pub fn purchase_text(&self) -> Option<String> {
        let purchase = self.purchase.as_ref()?;
        let units = &purchase.units;
        Some(match (purchase.delivered, purchase.accepted) {
            (true, _) => lfmt!("Bought {}: now in your inventory", units),
            (false, Some(true)) => lfmt!("Bought {}", units),
            (false, Some(false)) => lfmt!("Not bought: {}", units),
            (false, None) => lfmt!("Buying {}", units),
        })
    }
}
