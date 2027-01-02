//! Core part of `gameplay_transport::analyser_party`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod shared;

use crate::content::item_ref::ItemDefinitionIndex;
use oteryn_protocol_oteryn::analyser::AnalyserFact;
use oteryn_protocol_oteryn::analyser::AnalyserImpact;
use oteryn_protocol_oteryn::analyser_party::Member;
use oteryn_protocol_oteryn::analyser_party::NeededPrice;
use oteryn_protocol_oteryn::analyser_party::Price;
use std::collections::BTreeMap;

pub type AccountingSnapshot = (u64, Totals, Option<std::sync::Arc<ItemDefinitionIndex>>);

pub const MAX_ITEMS: usize = 16384;

#[derive(Debug, Clone, Default)]
pub struct Totals {
    pub kills: u64,
    xp: u64,
    raw_xp: u64,
    pub gold: u64,
    damage: u64,
    healing: u64,
    pub loot: BTreeMap<u32, u64>,
    pub supplies: BTreeMap<u32, u64>,
    pub incomplete: bool,
}

fn add(total: &mut u64, value: u64, incomplete: &mut bool) {
    match total.checked_add(value) {
        Some(value) => *total = value,
        None => {
            *total = u64::MAX;
            *incomplete = true;
        }
    }
}

pub fn item(map: &mut BTreeMap<u32, u64>, id: u32, count: u64, incomplete: &mut bool) {
    if !map.contains_key(&id) && map.len() >= MAX_ITEMS {
        *incomplete = true;
        return;
    }
    add(map.entry(id).or_default(), count, incomplete);
}

impl Totals {
    pub(super) fn missing_history() -> Self {
        Self {
            incomplete: true,
            ..Self::default()
        }
    }

    pub fn observe(&mut self, fact: &AnalyserFact) {
        match fact {
            AnalyserFact::Kill { .. } => add(&mut self.kills, 1, &mut self.incomplete),
            AnalyserFact::Experience { raw, gained } => {
                add(&mut self.raw_xp, *raw, &mut self.incomplete);
                add(&mut self.xp, *gained, &mut self.incomplete);
            }
            AnalyserFact::KillLoot {
                corpse_items, gold, ..
            } => {
                add(&mut self.gold, *gold, &mut self.incomplete);
                for row in corpse_items {
                    item(
                        &mut self.loot,
                        row.item_type.get(),
                        u64::from(row.count.get()),
                        &mut self.incomplete,
                    );
                }
            }
            AnalyserFact::SupplyUsed(row) => item(
                &mut self.supplies,
                row.item_type.get(),
                u64::from(row.count.get()),
                &mut self.incomplete,
            ),
            AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => add(
                &mut self.damage,
                u64::from(value.get()),
                &mut self.incomplete,
            ),
            AnalyserFact::Impact(AnalyserImpact::Healing(value)) => add(
                &mut self.healing,
                u64::from(value.get()),
                &mut self.incomplete,
            ),
            // Queue loss does not lose these independent counters.
            AnalyserFact::DamageInput { .. } | AnalyserFact::Dropped(_) => {}
        }
    }
    pub fn member(
        &self,
        handle: u64,
        name: String,
        elapsed_seconds: u64,
        index: Option<&ItemDefinitionIndex>,
        requester: &ItemDefinitionIndex,
        prices: &BTreeMap<u32, Price>,
    ) -> Member {
        let mut row = Member {
            handle,
            name,
            available: true,
            incomplete: self.incomplete,
            elapsed_seconds,
            kills: self.kills,
            xp: self.xp,
            raw_xp: self.raw_xp,
            loot_value: self.gold,
            damage: self.damage,
            healing: self.healing,
            ..Default::default()
        };
        for (supply, items) in [(false, &self.loot), (true, &self.supplies)] {
            for (id, count) in items {
                let identity = std::num::NonZeroU32::new(*id)
                    .and_then(|id| index.and_then(|index| index.definition_at(id)));
                let same = std::num::NonZeroU32::new(*id).is_some_and(|id| {
                    identity.is_some() && identity == requester.definition_at(id)
                });
                let coin = identity
                    .and_then(|(key, _)| crate::domain::currency::Coin::from_production_key(key))
                    .map(|coin| coin.worth());
                let unit = if supply {
                    coin.or_else(|| {
                        if same {
                            prices.get(id).and_then(|p| p.supply)
                        } else {
                            None
                        }
                    })
                } else if coin.is_some() {
                    Some(0)
                } else if same {
                    prices.get(id).and_then(|p| p.loot)
                } else {
                    None
                };
                let (quantity, value, unpriced) = if supply {
                    (
                        &mut row.supplies,
                        &mut row.supply_cost,
                        &mut row.unpriced_supplies,
                    )
                } else {
                    (
                        &mut row.loot_items,
                        &mut row.loot_value,
                        &mut row.unpriced_loot,
                    )
                };
                add(quantity, *count, &mut row.incomplete);
                if let Some(unit) = unit {
                    match count.checked_mul(unit) {
                        Some(amount) => add(value, amount, &mut row.incomplete),
                        None => row.incomplete = true,
                    }
                } else {
                    add(unpriced, *count, &mut row.incomplete);
                    if same {
                        if let Some(needed) = row.needed_prices.iter_mut().find(|p| p.item == *id) {
                            if supply {
                                needed.supply = true;
                            } else {
                                needed.loot = true;
                            }
                        } else if row.needed_prices.len() < 32 {
                            row.needed_prices.push(NeededPrice {
                                item: *id,
                                loot: !supply,
                                supply,
                            });
                        }
                    }
                }
                if identity.is_none() || (!same && coin.is_none()) {
                    row.incomplete = true;
                }
            }
        }
        row
    }
}
