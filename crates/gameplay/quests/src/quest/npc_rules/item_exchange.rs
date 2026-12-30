//! Closed, reusable storage-and-plain-item source plans. Durable owners supply custody.
use super::*;
use crate::quest::rule_bindings::NPC_RULES;
use std::collections::BTreeSet;

#[cfg(test)]
#[path = "item_exchange_fluid_tests.rs"]
mod fluid_tests;

const BIGFOOT: &str = NPC_RULES.bigfoot;
const GNOMERAL: &str = NPC_RULES.gnomeral;
const MATCHMAKER_ACCEPT: &str = NPC_RULES.matchmaker_accept;

const WAGER: u64 = NPC_RULES.wager;

fn bigfoot_daily_contact(npc: &str) -> bool {
    [GNOMERAL, NPC_RULES.commander].contains(&npc)
}

/// Crystal gnomeral.lua:85 chooses one of the seven crystal appearances.
pub(in crate::quest) fn matchmaker_target(draw: u8) -> Option<u16> {
    (draw < NPC_RULES.crystals).then(|| NPC_RULES.first_crystal + u16::from(draw))
}

impl NpcRuleCatalog {
    /// The locked inventory query loads all subtypes for each distinct definition.
    /// Outfit effects and the fixed Olrik wager use their dedicated durable participants.
    /// Bigfoot daily tools and promotion effects use the same fenced participants.
    pub fn item_exchange_keys(&self, npc: &str) -> Option<Vec<String>> {
        let mut keys: Vec<_> = self
            .item_exchange_inputs(npc)?
            .into_iter()
            .map(|key| key.item)
            .collect();
        keys.dedup();
        Some(keys)
    }

    fn item_exchange_inputs(&self, npc: &str) -> Option<BTreeSet<NpcItemKey>> {
        let plain = |item: &String| NpcItemKey {
            item: item.clone(),
            subtype: None,
        };
        self.equipped_requirements(npc)?;
        let mut keys = BTreeSet::new();
        let mut items = false;
        for rule in self
            .programs
            .iter()
            .flat_map(|program| &program.document.rules)
            .filter(|rule| rule.npc == npc)
        {
            for guard in &rule.guards {
                match guard {
                    NpcRuleGuard::Storage { .. }
                    | NpcRuleGuard::StorageTime { .. }
                    | NpcRuleGuard::CalendarMonth { .. }
                    | NpcRuleGuard::CalendarWindow { .. }
                    | NpcRuleGuard::HourlyWindow { .. }
                    | NpcRuleGuard::Level { .. }
                    | NpcRuleGuard::Vocation { .. }
                    | NpcRuleGuard::Premium { .. }
                    | NpcRuleGuard::Outfit { .. }
                    | NpcRuleGuard::Sex { .. }
                    | NpcRuleGuard::Equipped { .. } => {}
                    NpcRuleGuard::Item {
                        item,
                        count: 1..=100,
                        subtype: None,
                        op: NpcComparison::Ge | NpcComparison::Lt,
                    } => {
                        keys.insert(plain(item));
                        // An item can qualify a topic without being consumed.
                        items |= [NPC_RULES.eshaya, NPC_RULES.noodles].contains(&npc);
                    }
                    NpcRuleGuard::Money {
                        amount: WAGER,
                        include_bank: true,
                    } if rule.key == NPC_RULES.olrik_roll => {}
                    NpcRuleGuard::ItemTotal {
                        items: ingredients, ..
                    } => {
                        keys.extend(ingredients.iter().map(plain));
                        items = true;
                    }
                    _ => return None,
                }
            }
            let bigfoot_daily = rule.quest == BIGFOOT && bigfoot_daily_contact(npc);
            let mut grants = 0;
            for effect in &rule.effects {
                match effect {
                    NpcRuleEffect::GnomallyRenown { .. }
                        if rule.quest == BIGFOOT && npc == NPC_RULES.gnomally =>
                    {
                        keys.insert(NpcItemKey {
                            item: NPC_RULES.token.into(),
                            subtype: None,
                        });
                        items = true;
                    }
                    NpcRuleEffect::Set { .. }
                    | NpcRuleEffect::SetNowPlus { .. }
                    | NpcRuleEffect::Add { .. }
                    | NpcRuleEffect::SetTopic { .. }
                    | NpcRuleEffect::EndConversation { .. }
                    | NpcRuleEffect::Experience { .. }
                    | NpcRuleEffect::DamagePlayer { .. }
                    | NpcRuleEffect::Achievement { .. } => {}
                    // Transit uses the dedicated placement proof and is never
                    // evaluated by the plain inventory planner.
                    NpcRuleEffect::Teleport { .. } => {}
                    NpcRuleEffect::MagicEffect { effect }
                        if effect == "CONST_ME_TELEPORT"
                            && rule
                                .effects
                                .iter()
                                .any(|effect| matches!(effect, NpcRuleEffect::Teleport { .. })) => {
                    }
                    NpcRuleEffect::Outfit { .. } | NpcRuleEffect::OutfitAddon { .. } => {
                        items = true;
                    }
                    NpcRuleEffect::TakeItem {
                        item,
                        count: count @ 1..=100,
                        subtype,
                        optional,
                    } if !optional || (bigfoot_daily && *count == 1 && subtype.is_none()) => {
                        keys.insert(NpcItemKey {
                            item: item.clone(),
                            subtype: *subtype,
                        });
                        items = true;
                    }
                    NpcRuleEffect::TakeMoney {
                        amount: WAGER,
                        include_bank: true,
                    } if rule.key == NPC_RULES.olrik_roll => {
                        items = true;
                    }
                    // Separate payment topics do not supply item keys. The
                    // selected plan must still prove its payment owner below.
                    NpcRuleEffect::TakeMoney { .. } => {}
                    // No owner takes this fee yet, so the rule answers that the money is missing.
                    NpcRuleEffect::TakeMoney {
                        include_bank: false,
                        ..
                    } if rule.quest == crate::quest::isle_of_evil::QUEST => {}
                    NpcRuleEffect::TakeAllItems { items: ingredients } => {
                        keys.extend(ingredients.iter().map(plain));
                        items = true;
                    }
                    NpcRuleEffect::GiveItem {
                        count: 1..=100,
                        subtype: None,
                        ..
                    } => {
                        grants += 1;
                        items = true;
                    }
                    NpcRuleEffect::MagicEffect { effect }
                        if bigfoot_daily && effect == "CONST_ME_MAGIC_BLUE" => {}
                    NpcRuleEffect::BigfootMatchmakerTarget
                        if bigfoot_daily && npc == GNOMERAL && rule.key == MATCHMAKER_ACCEPT => {}
                    _ => return None,
                }
            }
            // Arkulius refuses five gem and five soil kinds and takes one more item.
            if grants > 20 || keys.len() > 11 {
                return None;
            }
        }
        items.then_some(keys)
    }

    pub fn optimistic_item_inventory(&self, npc: &str) -> Option<NpcInventorySnapshot> {
        Some(NpcInventorySnapshot {
            items: self
                .item_exchange_inputs(npc)?
                .into_iter()
                .map(|key| (key, 100))
                .collect(),
            money: if npc == NPC_RULES.olrik { WAGER } else { 0 },
            equipped: self.equipped_requirements(npc)?,
            ..NpcInventorySnapshot::default()
        })
    }

    /// This is a preview or an evaluation over the locked inventory snapshot;
    /// only the fenced durable item participant may apply the resulting effects.
    pub fn plan_item_exchange(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        self.plan_item_exchange_with_draw(input, || None)
    }

    /// The caller supplies a command-bound draw for Gnomeral's native target selection.
    pub fn plan_item_exchange_with_draw(
        &self,
        input: &NpcRuleInput<'_>,
        matchmaker_draw: impl FnOnce() -> Option<u8>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        self.item_exchange_keys(input.npc)
            .ok_or_else(|| NpcRuleError::MissingNativeResolution("plain item exchange".into()))?;
        // Keep storage-only branches on their existing owner. Only inventory-owned
        // guards and effects select the plain item planner with the same atomic cap.
        match self.plan_storage(input) {
            Err(NpcRuleError::MissingNativeResolution(_)) => {
                let mut resolutions = BTreeMap::new();
                if input.npc == GNOMERAL
                    && let Some(target) = matchmaker_draw().and_then(matchmaker_target)
                {
                    resolutions.insert(
                        MATCHMAKER_ACCEPT.into(),
                        vec![NpcRuleEffect::Set {
                            track: NPC_RULES.matchmaker.into(),
                            value: i64::from(target),
                        }],
                    );
                }
                let mut plan = evaluate::plan(self, input, &resolutions, false)?;
                if let Some(plan) = &plan
                    && plan
                        .effects
                        .iter()
                        .any(|effect| matches!(effect, NpcRuleEffect::TakeMoney { .. }))
                    && plan.selected_rule_keys.as_slice() != [NPC_RULES.olrik_roll]
                {
                    return Err(NpcRuleError::MissingNativeResolution("payment".into()));
                }
                if let Some(plan) = &mut plan
                    && plan.quest == BIGFOOT
                    && bigfoot_daily_contact(input.npc)
                {
                    // The evaluator omits absent tools. Each remaining removal must
                    // consume the same quantity from the locked snapshot at commit.
                    for effect in &mut plan.effects {
                        if let NpcRuleEffect::TakeItem { optional, .. } = effect {
                            *optional = false;
                        }
                    }
                }
                Ok(plan)
            }
            result => result,
        }
    }
}

impl NpcRuleCatalog {
    /// Bounded custody discovery for outfit sources. Unsupported effects in a
    /// different branch do not admit them: the selected plan is checked below.
    pub fn outfit_exchange_keys(&self, npc: &str) -> Option<Vec<String>> {
        let rules = self
            .programs
            .iter()
            .flat_map(|p| &p.document.rules)
            .filter(|r| r.npc == npc)
            .collect::<Vec<_>>();
        if !rules.iter().any(|r| {
            r.effects.iter().any(|e| {
                matches!(
                    e,
                    NpcRuleEffect::Outfit { .. } | NpcRuleEffect::OutfitAddon { .. }
                )
            })
        }) {
            return None;
        }
        let mut keys = BTreeSet::new();
        for rule in rules {
            for guard in &rule.guards {
                match guard {
                    NpcRuleGuard::Storage { .. }
                    | NpcRuleGuard::StorageTime { .. }
                    | NpcRuleGuard::CalendarMonth { .. }
                    | NpcRuleGuard::CalendarWindow { .. }
                    | NpcRuleGuard::HourlyWindow { .. }
                    | NpcRuleGuard::Level { .. }
                    | NpcRuleGuard::Vocation { .. }
                    | NpcRuleGuard::Premium { .. }
                    | NpcRuleGuard::Outfit { .. }
                    | NpcRuleGuard::Sex { .. }
                    | NpcRuleGuard::CyclopediaAreas { .. } => {}
                    NpcRuleGuard::Item {
                        item,
                        subtype: None,
                        ..
                    } => {
                        keys.insert(item.clone());
                    }
                    _ => return None,
                }
            }
            for effect in &rule.effects {
                if let NpcRuleEffect::TakeItem { item, .. } = effect {
                    keys.insert(item.clone());
                }
            }
        }
        (keys.len() <= 8).then(|| keys.into_iter().collect())
    }

    /// Whether a Spike rule of `npc` answers `message` to the question which mission to report.
    #[must_use]
    pub fn answers_spike_report(&self, npc: &str, message: &str) -> bool {
        self.programs
            .iter()
            .flat_map(|program| &program.document.rules)
            .filter(|rule| rule.npc == npc && rule.key.starts_with("oteryn:quest-npc/spike/"))
            .filter(|rule| {
                rule.topics
                    .as_ref()
                    .is_some_and(|topics| topics.contains(&1))
            })
            .flat_map(|rule| &rule.keywords)
            .any(|keyword| message.trim().eq_ignore_ascii_case(keyword))
    }

    pub fn plan_outfit_exchange(
        &self,
        input: &NpcRuleInput<'_>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        self.plan_outfit_exchange_with_areas(input, None)
    }

    pub fn plan_outfit_exchange_with_areas(
        &self,
        input: &NpcRuleInput<'_>,
        completed_areas: Option<&BTreeSet<u32>>,
    ) -> Result<Option<NpcRulePlan>, NpcRuleError> {
        self.outfit_exchange_keys(input.npc)
            .ok_or_else(|| NpcRuleError::MissingNativeResolution("outfit source custody".into()))?;
        let plan = evaluate::plan_with_areas(self, input, false, completed_areas)?;
        if let Some(plan) = &plan {
            let gifts = plan
                .effects
                .iter()
                .filter(|effect| matches!(effect, NpcRuleEffect::GiveItem { .. }))
                .count();
            if gifts > 1
                || plan
                    .effects
                    .iter()
                    .any(|effect| !outfit_effect_owned(effect))
            {
                return Err(NpcRuleError::MissingNativeResolution(
                    "unowned outfit source effect".into(),
                ));
            }
        }
        Ok(plan)
    }
}

fn outfit_effect_owned(effect: &NpcRuleEffect) -> bool {
    match effect {
        NpcRuleEffect::Set { .. }
        | NpcRuleEffect::Add { .. }
        | NpcRuleEffect::SetNowPlus { .. }
        | NpcRuleEffect::SetTopic { .. }
        | NpcRuleEffect::EndConversation { .. }
        | NpcRuleEffect::Experience { .. }
        | NpcRuleEffect::Achievement { .. }
        | NpcRuleEffect::Outfit { .. }
        | NpcRuleEffect::OutfitAddon { .. }
        | NpcRuleEffect::TakeItem {
            count: 1..=100,
            subtype: None,
            optional: false,
            ..
        }
        | NpcRuleEffect::GiveItem {
            count: 1..=100,
            subtype: None,
            ..
        } => true,
        NpcRuleEffect::MapMark { mark, .. } => *mark == crate::quest::map_marks::NPC_RULE_CROSS,
        NpcRuleEffect::MagicEffect { effect } => effect == "CONST_ME_MAGIC_BLUE",
        _ => false,
    }
}
