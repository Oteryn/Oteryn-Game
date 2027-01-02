//! The analyser settings that a character gets back at the next login.
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::analyser::{
    PriceSource,
    display::{Rate, Section},
    tracking::MAX_TRACKED,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Remembered {
    targets: BTreeMap<String, u64>,
    hidden: BTreeSet<String>,
    impact_session: bool,
    input_session: bool,
    boss_name_order: bool,
    auto_track_value: u64,
    /// The items tracked by hand; automatic ones belong to one hunt.
    tracked: BTreeSet<u32>,
    only_tracked: bool,
    /// The chosen source of each loot price, and its last price.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    loot_prices: BTreeMap<u32, (String, Option<u64>)>,
    /// The items whose source behind an own value is the market.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    loot_market: BTreeSet<u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    supply_prices: BTreeMap<u32, u64>,
}

const SOURCES: [PriceSource; 3] = [PriceSource::Merchant, PriceSource::Market, PriceSource::Own];

impl PlayLink {
    /// `None` until the server has opened the analysers.
    pub fn analyser_settings(&self) -> Option<serde_json::Value> {
        let panel = &lock(&self.mailbox).analyser;
        if !panel.selected {
            return None;
        }
        let display = &panel.display;
        let settings = Remembered {
            targets: display
                .targets
                .iter()
                .map(|(rate, target)| (format!("{rate:?}"), *target))
                .collect(),
            hidden: display
                .hidden
                .iter()
                .map(|section| format!("{section:?}"))
                .collect(),
            impact_session: display.impact_session,
            input_session: display.input_session,
            boss_name_order: display.boss_name_order,
            auto_track_value: panel.auto_track_value,
            tracked: panel
                .loot_tracked
                .difference(&panel.auto_tracked)
                .copied()
                .collect(),
            only_tracked: panel.loot_only_tracked,
            loot_prices: panel
                .loot_sources
                .iter()
                .map(|(item, source)| {
                    let price = panel.loot_prices.get(item).copied();
                    (*item, (format!("{source:?}"), price))
                })
                .collect(),
            loot_market: panel.loot_market.clone(),
            supply_prices: panel.supply_prices.clone(),
        };
        serde_json::to_value(settings).ok()
    }

    pub fn analyser_restore_settings(&self, saved: serde_json::Value) {
        let Ok(saved) = serde_json::from_value::<Remembered>(saved) else {
            return;
        };
        let panel = &mut lock(&self.mailbox).analyser;
        let display = &mut panel.display;
        display.targets = Rate::CONTROLS
            .iter()
            .filter_map(|(_, rate, _)| {
                let target = saved.targets.get(&format!("{rate:?}"))?;
                (*target > 0).then_some((*rate, *target))
            })
            .collect();
        display.hidden = Section::CONTROLS
            .iter()
            .map(|(_, section, _)| *section)
            .filter(|section| saved.hidden.contains(&format!("{section:?}")))
            .collect();
        display.impact_session = saved.impact_session;
        display.input_session = saved.input_session;
        display.boss_name_order = saved.boss_name_order;
        panel.auto_track_value = saved.auto_track_value;
        panel.loot_only_tracked = saved.only_tracked;
        panel.loot_tracked.extend(
            saved
                .tracked
                .into_iter()
                .filter(|item| *item != 0)
                .take(MAX_TRACKED),
        );
        let prices = std::sync::Arc::make_mut(&mut panel.loot_prices);
        for (item, (name, price)) in saved.loot_prices {
            let source = SOURCES
                .into_iter()
                .find(|source| format!("{source:?}") == name);
            let Some(source) = source.filter(|_| item != 0) else {
                continue;
            };
            panel.loot_sources.insert(item, source);
            if let Some(price) = price {
                prices.insert(item, price);
            }
        }
        panel.loot_market.extend(saved.loot_market);
        panel.supply_prices.extend(saved.supply_prices);
    }
}
