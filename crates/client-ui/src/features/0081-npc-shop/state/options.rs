use super::LiveShop;
use crate::npc_shop::{NpcTradeSide, Quote};
use oteryn_client_runtime::npc_shop::{
    CharacterInventory, ItemEntry, npc_service::NPC_SHOPPING_BAG_PRICE,
};

/// The weights the server adds and takes for a purchase, in 0.01 oz (content items 3031, 3035,
/// 3043 and 21411).
const COIN_WEIGHT: u128 = 10;
const SHOPPING_BAG_WEIGHT: u128 = 1800;
/// The appearances of the gold, platinum and crystal coin with their worth.
const COINS: [(u16, u64); 3] = [(3031, 1), (3035, 100), (3043, 10_000)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShopOptions {
    pub ignore_capacity: bool,
    pub buy_in_backpacks: bool,
    pub ignore_equipped: bool,
    pub only_owned: bool,
}
impl Default for ShopOptions {
    fn default() -> Self {
        Self {
            ignore_capacity: false,
            buy_in_backpacks: false,
            ignore_equipped: true,
            only_owned: false,
        }
    }
}
impl LiveShop {
    pub fn set_options(&mut self, options: ShopOptions) -> bool {
        if self.pending
            || self.pending_pack_in_backpacks.is_some()
            || (!self.options_selected && (options.buy_in_backpacks || !options.ignore_equipped))
        {
            return false;
        }
        self.options = options;
        true
    }

    pub fn includes_equipment(&self) -> bool {
        self.options_selected && !self.options.ignore_equipped
    }

    pub fn packs_purchase(&self, side: NpcTradeSide) -> bool {
        self.options_selected && self.options.buy_in_backpacks && side == NpcTradeSide::Buy
    }

    pub fn sale_owned(&self, item: u32) -> u64 {
        self.sale_entries()
            .filter(|entry| entry.item_definition_ref.get() == item)
            .map(|entry| u64::from(entry.count.get()))
            .sum()
    }

    /// What the server sells from: the backpack with the bags inside it and, for Sell All with
    /// its option, the worn items.
    pub fn sale_entries(&self) -> impl Iterator<Item = &ItemEntry> {
        let equipped = self
            .inventory
            .as_ref()
            .filter(|_| self.includes_equipment());
        self.backpack_entries().into_iter().chain(
            equipped
                .into_iter()
                .flat_map(|inventory| &inventory.equipment)
                .map(|equipped| &equipped.item),
        )
    }

    /// The entries of the backpack and of every open bag inside it. Containers on the ground
    /// and in the depot have views too, but the server sells nothing from them.
    fn backpack_entries(&self) -> Vec<&ItemEntry> {
        let mut entries: Vec<_> = self
            .inventory
            .iter()
            .flat_map(|inventory| &inventory.entries)
            .collect();
        let mut opened = std::collections::BTreeSet::new();
        let mut next = 0;
        while let Some(entry) = entries.get(next).copied() {
            next += 1;
            if let Some(view) = self.bag_view(entry)
                && opened.insert(entry.handle)
            {
                entries.extend(&view.entries);
            }
        }
        entries
    }

    fn bag_view(
        &self,
        bag: &ItemEntry,
    ) -> Option<&oteryn_client_runtime::npc_shop::container_tree::ContainerView> {
        self.containers
            .views
            .iter()
            .find(|view| view.container_handle == bag.handle && view.browse.is_none())
    }

    /// The count an ordinary sale takes from, without the worn items: the server sells those
    /// only with Sell All.
    pub fn backpack_owned(&self, item: u32) -> u64 {
        self.backpack_entries()
            .into_iter()
            .filter(|entry| entry.item_definition_ref.get() == item)
            .map(|entry| u64::from(entry.count.get()))
            .sum()
    }

    /// Takes a sale of this many pieces from what the server counted in the bags when the shop
    /// opened; it sends no new count. The pieces that the newest inventory lacks were carried
    /// outside the bags.
    pub fn settle_sale(&mut self, item: u32, sold: u32, newest: Option<&CharacterInventory>) {
        let outside = |inventory: Option<&CharacterInventory>| -> u64 {
            inventory.map_or(0, |inventory| {
                let worn = inventory.equipment.iter().map(|worn| &worn.item);
                (inventory.entries.iter().chain(worn))
                    .filter(|entry| entry.item_definition_ref.get() == item)
                    .map(|entry| u64::from(entry.count.get()))
                    .sum()
            })
        };
        let inventory = self.inventory.as_ref();
        let gone = outside(inventory).saturating_sub(outside(newest.or(inventory)));
        let nested = u32::try_from(u64::from(sold).saturating_sub(gone)).unwrap_or(u32::MAX);
        let rows = self.window.offers.iter().zip(&mut self.window.details);
        for (_, row) in rows.filter(|(offer, _)| {
            offer.side == NpcTradeSide::Sell && offer.item_definition_ref == item
        }) {
            row.nested_sell_units = row.nested_sell_units.saturating_sub(nested);
        }
    }

    /// A closed bag in the backpack: the server sells from it, but its contents are unknown
    /// here, so [`Self::backpack_owned`] is no upper bound. An open bag that shows one page of
    /// its contents (`complete` is false) hides the rest the same way.
    pub fn has_closed_bag(
        &self,
        is_bag: impl Fn(u16) -> bool,
        complete: impl Fn(&oteryn_client_runtime::npc_shop::container_tree::ContainerView) -> bool,
    ) -> bool {
        self.backpack_entries()
            .into_iter()
            .any(|entry| match self.bag_view(entry) {
                Some(view) => !complete(view),
                None => is_bag(entry.appearance_id),
            })
    }

    pub(super) fn purchase_bags(&self, quote: Quote, amount: u32) -> u64 {
        let units = u64::from(quote.count) * u64::from(amount);
        if !self.packs_purchase(quote.side) || units == 0 {
            return 0;
        }
        self.quote_index(quote)
            .and_then(|index| self.window.details.get(index))
            .and_then(|detail| detail.packed)
            .map_or(1, |packed| packed.bags(units))
    }

    /// The price with the fee of the shopping bags.
    pub fn purchase_price(&self, quote: Quote, amount: u32) -> u64 {
        (u64::from(quote.price) * u64::from(amount))
            .saturating_add(self.purchase_bags(quote, amount) * NPC_SHOPPING_BAG_PRICE)
    }

    /// The coins that lie in the backpack itself; the server pays from no others.
    fn coins(&self) -> [u64; 3] {
        COINS.map(|(appearance, _)| {
            self.inventory
                .iter()
                .flat_map(|inventory| &inventory.entries)
                .filter(|entry| entry.appearance_id == appearance)
                .map(|entry| u64::from(entry.count.get()))
                .sum()
        })
    }

    /// The server's `buy_weight_fits`: the goods, their bags and the change against the free
    /// capacity and the coins paid. Unknown while the weight or the capacity is.
    fn weight_fits(&self, quote: Quote, amount: u32, coins: [u64; 3]) -> Option<bool> {
        let free = u128::from(self.free_capacity?);
        let goods = self.total_weight(quote, amount)?;
        let bags = u128::from(self.purchase_bags(quote, amount)) * SHOPPING_BAG_WEIGHT;
        let (paid, change) = payment(self.purchase_price(quote, amount), coins);
        Some(
            goods + bags + u128::from(change) * COIN_WEIGHT
                <= free + u128::from(paid) * COIN_WEIGHT,
        )
    }

    /// The largest amount this money and the free capacity allow, at least 1 while the offer
    /// can be bought at all.
    pub fn purchase_limit(&self, quote: Quote, funds: Option<u64>) -> u32 {
        let maximum = self.maximum_amount(quote);
        if maximum == 0 {
            return 0;
        }
        let coins = self.coins();
        let bound = |limit: Option<u128>| {
            limit.map_or(maximum, |limit| u32::try_from(limit).unwrap_or(u32::MAX))
        };
        let money = funds.and_then(|funds| funds.checked_div(quote.price.into()));
        let free = self
            .free_capacity
            .filter(|_| !self.options.ignore_capacity)
            .map(|free| u128::from(free) + u128::from(coins.iter().sum::<u64>()) * COIN_WEIGHT);
        let weight = free
            .zip(self.total_weight(quote, 1))
            .and_then(|(free, weight)| free.checked_div(weight));
        // The bags and the change lower the amount below these bounds.
        let highest = maximum.min(bound(money.map(u128::from))).min(bound(weight));
        (1..=highest)
            .rev()
            .find(|amount| {
                funds.is_none_or(|funds| self.purchase_price(quote, *amount) <= funds)
                    && (self.options.ignore_capacity
                        || self.weight_fits(quote, *amount, coins) != Some(false))
            })
            .unwrap_or(1)
    }
    pub fn total_weight(&self, quote: Quote, amount: u32) -> Option<u128> {
        let weight = self.weights.get(&quote.item).copied().flatten()?;
        Some(u128::from(weight) * u128::from(quote.count) * u128::from(amount))
    }
    /// Whether the coins and the bank cover the price; before they are counted the server decides.
    fn can_pay(&self, quote: Quote, amount: u32) -> bool {
        self.balances.is_none_or(|balance| {
            self.purchase_price(quote, amount)
                <= balance.carried_gold.saturating_add(balance.bank_gold)
        })
    }
    /// Capacity here is a preview. The server still checks custody and free space.
    pub fn can_trade(&self, quote: Quote, amount: u32) -> bool {
        let coins = self.coins();
        let pays_with_coins = quote.price != 0 && coins != [0; 3];
        self.valid_amount(quote, amount)
            && (quote.side != NpcTradeSide::Buy || self.can_pay(quote, amount))
            && (quote.side != NpcTradeSide::Buy
                || self.options.ignore_capacity
                || (!self.inspection_selected
                    || self.free_capacity.is_none()
                    || self.weights.contains_key(&quote.item))
                    && self.weight_fits(quote, amount, coins) != Some(false))
            && (quote.side != NpcTradeSide::Buy
                || self.options.ignore_capacity
                || self.free_slots() != Some(0)
                // Paying can consume an entire direct stack. Let the server plan change
                // and check the final placement whenever the current view could allow it.
                || pays_with_coins)
    }
}

/// The coins a price takes and the coins given back, as the server plans them: the smallest
/// coins first, and what the backpack lacks from the bank.
fn payment(price: u64, coins: [u64; 3]) -> (u64, u64) {
    let mut remaining = price;
    let (mut paid, mut change) = (0, 0);
    for ((_, worth), count) in COINS.into_iter().zip(coins) {
        let burned = count.min(remaining.div_ceil(worth));
        let value = burned * worth;
        change += value.saturating_sub(remaining);
        remaining = remaining.saturating_sub(value);
        paid += burned;
    }
    (paid, change / 100 + change % 100)
}
