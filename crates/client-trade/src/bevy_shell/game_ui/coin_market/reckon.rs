//! What the character can trade now: the limits of the amounts, the sums of the form and the
//! buttons that can be pressed. The server decides every trade.
use super::{
    super::{
        dialog::Controls,
        market::look::{MOST_GOLD, fee, signed, term},
        shared::grouped,
    },
    *,
};
use std::sync::Arc;

/// The gold in the bank and the transferable coins; nothing for what is not known yet.
#[derive(Clone, Copy)]
struct Purse {
    gold: Option<u64>,
    coins: Option<u64>,
}
impl Purse {
    fn of(play: &ActivePlay, spent: bool) -> Self {
        let funds = play.link.market_panel().funds.filter(|_| !spent);
        Self {
            gold: funds.map(|(_, bank)| bank),
            coins: play.link.store_coins().and_then(|(_, moving)| moving),
        }
    }
    /// How many coins of this offer the character can take.
    fn takes(self, offer: &CoinOffer) -> u32 {
        if offer.price == 0 || offer.state > 1 {
            return 0;
        }
        let own = if offer.sell {
            self.gold.map(|gold| gold / offer.price)
        } else {
            self.coins
        };
        small(offer.remaining.min(own.unwrap_or(u64::MAX)))
    }
    /// How many coins a new offer can have: the coins bound a sale, the gold in the bank a
    /// purchase with its fee.
    fn offers(self, buying: bool, price: u64) -> u32 {
        if !buying {
            return small(self.coins.unwrap_or(u64::MAX));
        }
        let Some(gold) = self.gold.filter(|_| price > 0) else {
            return MOST;
        };
        let mut amount = small(gold / price) / STEP * STEP;
        while amount > 0 && !self.pays(true, price, amount) {
            amount -= STEP;
        }
        amount
    }
    fn pays(self, buying: bool, price: u64, amount: u32) -> bool {
        let gross = price.saturating_mul(u64::from(amount));
        let cost = fee(gross).saturating_add(if buying { gross } else { 0 });
        self.gold.is_none_or(|gold| cost <= gold)
    }
}
/// An amount control with its limits and the offer they are for.
type Bound = (Entity, u32, u32, Option<String>);
fn small(coins: u64) -> u32 {
    u32::try_from(coins).map_or(MOST, |coins| coins.min(MOST))
}
/// The ends of a slider in steps of 25. The rest of an offer below one step goes as a whole.
fn ends(most: u32, rest: bool) -> (u32, u32) {
    if most >= STEP {
        (STEP, most / STEP * STEP)
    } else if rest {
        (most, most)
    } else {
        (0, 0)
    }
}
fn whole(amount: u32, rest: u32) -> bool {
    amount > 0 && (amount.is_multiple_of(STEP) || amount == rest && rest < STEP)
}

// The fields of the window decide about its limits, its sums and its buttons together.
#[allow(clippy::too_many_arguments)]
pub(super) fn reckon(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut amounts: Query<(Entity, &Quantity, &mut Amount)>,
    prices: Query<&EditableText, With<Price>>,
    mut sums: Query<(&Sum, &mut Text)>,
    controls: Controls<Control>,
    mut bounds: Local<Vec<Bound>>,
) {
    let (Some(play), Some(panel), true) = (&owner.play, state.seen.clone(), state.root.is_some())
    else {
        return;
    };
    let purse = Purse::of(play, state.spent);
    let price = (prices.single().ok())
        .filter(|field| !crate::bevy_shell::pending_text::editing(field))
        .and_then(|field| field.value().to_string().parse::<u64>().ok())
        .unwrap_or(0);
    let offers = [0, 1].map(|side| state.choice(side).map(|(_, _, offer)| offer));
    bounds.retain(|(entity, ..)| amounts.contains(*entity));
    let mut ready = [false; 3];
    for (entity, quantity, mut amount) in &mut amounts {
        let (place, most, offer) = match *quantity {
            Quantity::Accept(side) => {
                let offer = offers.get(side).and_then(Option::as_ref);
                (side, offer.map_or(0, |offer| purse.takes(offer)), offer)
            }
            Quantity::Create => (2, purse.offers(state.buying, price), None),
        };
        // Only the whole rest of an offer can be less than a step.
        let rest = offer.is_some_and(|offer| offer.remaining == u64::from(most));
        let (min, max) = ends(most, rest);
        let bound = (entity, min, max, offer.map(|offer| offer.offer.clone()));
        if !bounds.contains(&bound) {
            bounds.retain(|(known, ..)| *known != entity);
            bounds.push(bound);
            let value = state.amounts.get(place).copied().unwrap_or(STEP);
            let piece = offer.map(|offer| offer.price);
            amount.limit(
                min,
                max,
                value,
                Arc::new(move |amount| {
                    piece.map_or_else(String::new, |piece| {
                        let total = piece.saturating_mul(u64::from(amount));
                        format!("{}: {}", term("Total"), grouped(total))
                    })
                }),
            );
        }
        let value = amount.value();
        if let Some(kept) = state.amounts.get_mut(place)
            && *kept != value
        {
            *kept = value;
        }
        ready[place] = value <= max && whole(value, if rest { most } else { 0 });
    }

    let amount = state.amounts[2];
    let gross = u128::from(price) * u128::from(amount);
    let beyond = gross > u128::from(MOST_GOLD);
    let gross = price.saturating_mul(u64::from(amount));
    let charge = if gross == 0 { 0 } else { fee(gross) };
    for (sum, mut text) in &mut sums {
        let total = if state.buying {
            i128::from(gross) + i128::from(charge)
        } else {
            i128::from(gross) - i128::from(charge)
        };
        let next = match sum {
            Sum::Gross | Sum::Total if beyond => term("TOO LARGE").to_owned(),
            Sum::Gross => signed(gross.into()),
            Sum::Fee => grouped(charge),
            Sum::Total => signed(total),
        };
        if text.0 != next {
            text.0 = next;
        }
    }

    let waits = panel.pending.is_some();
    let free = panel.confirmed.is_none() || waits;
    for (entity, control, disabled, waiting) in &controls {
        let allowed = match control.operation {
            Operation::Close
            | Operation::Open(_)
            | Operation::Sell(_)
            | Operation::Retry
            | Operation::Check => true,
            Operation::Accept(side) => free && ready.get(side) == Some(&true),
            Operation::Cancel(side) => {
                let open = offers.get(side).and_then(Option::as_ref);
                free && open.is_some_and(|offer| offer.state == 1)
            }
            Operation::Create => {
                free && ready[2] && price > 0 && !beyond && purse.pays(state.buying, price, amount)
            }
        };
        let holds = waits && !matches!(control.operation, Operation::Close | Operation::Sell(_));
        if !allowed {
            if !disabled || waiting {
                commands
                    .entity(entity)
                    .try_insert(InteractionDisabled)
                    .try_remove::<source::Waiting>();
            }
        } else if holds {
            // It waits for the answer and looks the same.
            if !disabled || !waiting {
                commands
                    .entity(entity)
                    .try_insert((InteractionDisabled, source::Waiting));
            }
        } else if disabled || waiting {
            commands
                .entity(entity)
                .try_remove::<(InteractionDisabled, source::Waiting)>();
        }
    }
}

#[cfg(test)]
#[test]
fn coins_go_in_steps_of_25_within_the_gold_and_the_coins() {
    let offer = |sell, remaining| CoinOffer {
        offer: String::new(),
        name: String::new(),
        sell,
        remaining,
        price: 100,
        state: 1,
        expires: None,
    };
    let purse = Purse {
        gold: Some(7_600),
        coins: Some(60),
    };
    assert_eq!(ends(purse.takes(&offer(true, 100)), true), (25, 75));
    assert_eq!(ends(purse.takes(&offer(false, 100)), true), (25, 50));
    assert_eq!(ends(purse.takes(&offer(true, 10)), true), (10, 10));
    // 75 coins cost 7,500 gold and the fee of 187: too much for the bank.
    assert_eq!(purse.offers(true, 100), 50);
    assert_eq!(ends(purse.offers(false, 100), false), (25, 50));
    assert!(whole(50, 60) && whole(10, 10) && !whole(30, 60) && !whole(0, 0));
}
