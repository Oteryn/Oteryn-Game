//! Authored conditional drops borrow the captured Quest objective and existing corpse MINT.

use crate::combat::LootDefinitionRef;
use crate::combat::LootTableDefinition;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub objective: String,
    #[serde(default)]
    pub encounter_source: Option<String>,
    pub item_source_id: u32,
    pub sources: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub schema: u32,
    pub rules: Vec<Rule>,
}

#[allow(clippy::result_unit_err)]
pub fn rules() -> Result<&'static [Rule], ()> {
    static RULES: OnceLock<Result<Vec<Rule>, ()>> = OnceLock::new();
    RULES
        .get_or_init(|| {
            let document: Document = serde_json::from_str(include_str!(
                "../../../../../content/quests/authored-death-loot.json"
            ))
            .map_err(|_| ())?;
            let objectives =
                oteryn_gameplay_quests::quest::death_objectives::load().map_err(|_| ())?;
            let mut seen = BTreeSet::new();
            if document.schema != 1
                || document.rules.len() > 48
                || document.rules.iter().any(|rule| {
                    !seen.insert(&rule.objective)
                        || !known_objective(rule, objectives)
                        || rule.item_source_id == 0
                        || rule.item_source_id > u32::from(u16::MAX)
                        || rule.sources.is_empty()
                        || rule.sources.len() > 8
                        || rule
                            .sources
                            .iter()
                            .any(|source| source.is_empty() || source.len() > 1024)
                })
            {
                return Err(());
            }
            Ok(document.rules)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(|_| ())
}

pub fn known_objective(
    rule: &Rule,
    objectives: &[oteryn_gameplay_quests::quest::death_objectives::DeathObjective],
) -> bool {
    let Some(source) = &rule.encounter_source else {
        return objectives
            .iter()
            .any(|objective| objective.key == rule.objective);
    };
    // Authored phases are scoped to the active catalogue. Their locked native
    // capture below proves the exact transition and encounter owner together.
    rule.objective
        .starts_with("oteryn:quest-transition/native-kills/")
        && source.starts_with("oteryn:quest-callback/")
        && rule.objective.len() <= 192
        && source.len() <= 192
}

/// The same retained capture is reused after duplicate lethal notifications and requeues.
/// No quest snapshot or roster is reselected while settling an accepted death.
pub fn capture(entry: &mut PendingKillSettlement) {
    let items = selected(entry);
    entry.callback_loot.extend(items.into_iter().map(|id| {
        LootDefinitionRef::new("Item", format!("oteryn:item.tibia.i{id}"), "definition-r1")
    }));
}

pub fn selected(entry: &PendingKillSettlement) -> Vec<u32> {
    let (Some(captured), Ok(rules)) = (&entry.grizzly, rules()) else {
        return Vec::new();
    };
    use crate::durability::quest_state::native_kills::NativeDeathSource;

    let principal = entry.facts.principal.character.as_bytes();
    let keys = captured.loot_objectives(principal);
    let mut seen = BTreeSet::new();
    rules
        .iter()
        .filter_map(|rule| {
            let qualified = match &rule.encounter_source {
                None => keys.contains(&rule.objective.as_str()),
                Some(source) => captured.native.iter().any(|recipient| {
                    &recipient.character == principal
                        && recipient.death.transition == rule.objective
                        && matches!(&recipient.death.source, NativeDeathSource::Encounter(capture) if &capture.source == source)
                }),
            };
            (qualified && seen.insert(rule.item_source_id)).then_some(rule.item_source_id)
        })
        .collect()
}

/// The tail appended by capture has explicit provenance. An unrelated callback that
/// selected the very same Item keeps its original chance and source ordinal.
pub fn append(table: &mut LootTableDefinition, entry: &PendingKillSettlement) {
    append_with_guaranteed_tail(table, &entry.callback_loot, selected(entry).len());
}

pub fn append_with_guaranteed_tail(
    table: &mut LootTableDefinition,
    items: &[LootDefinitionRef],
    guaranteed: usize,
) {
    let first = table.entries.len();
    crate::gameplay_transport::echo_warden::drops::append_callback_loot(table, items);
    if guaranteed > items.len() {
        return;
    }
    for entry in &mut table.entries[first + items.len() - guaranteed..] {
        // The ordinary planner applies a 95..105% factor below a full chance.
        // Reuse the tutorial guarantee's admitted 2M rated probability.
        entry.details.rated_probability_ppm = Some(2_000_000);
    }
}
