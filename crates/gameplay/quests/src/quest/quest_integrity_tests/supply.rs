use super::{Finding, TestResult, array_field, finding, indexed_records, repository, text_field};
use crate::quest::QuestStateCatalogue;
use crate::quest::authored_bindings::{BoundQuest, Trigger, hits::HitSource};
use crate::quest::reward_callbacks::{ItemReward, RewardCallback};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) struct Supply {
    items: BTreeSet<String>,
    creatures: BTreeSet<String>,
    npcs: BTreeSet<String>,
}

impl Supply {
    pub(super) fn load(
        catalogue: &QuestStateCatalogue,
        callbacks: &[RewardCallback],
    ) -> TestResult<Self> {
        let mut supply = Self {
            items: BTreeSet::new(),
            creatures: BTreeSet::new(),
            npcs: BTreeSet::new(),
        };
        let map = document("content/world/placements/index.json")?;
        for row in array_field(&map, "/palette")? {
            if row["provisional"] == false {
                supply.items.insert(text_field(row, "/key")?.to_owned());
            }
        }
        indexed_records("content/world/npc-placements/index.json", |row| {
            supply
                .npcs
                .insert(text_field(row, "/declaration/npc")?.to_owned());
            Ok(())
        })?;
        indexed_records("content/world/spawns/index.json", |row| {
            key_references(
                &row["declaration"],
                "oteryn:creature.",
                &mut supply.creatures,
            );
            Ok(())
        })?;
        let event = document("content/encounters/world-changes/credited-kills.json")?;
        for field in ["spawn_rules", "spawn_sources", "native_authoring"] {
            key_references(&event[field], "oteryn:creature.", &mut supply.creatures);
        }
        let event = document("content/encounters/mini-world-changes/index.json")?;
        key_references(
            &event["bank_robbery"]["cities"],
            "oteryn:creature.",
            &mut supply.creatures,
        );
        let raids = document("content/encounters/raids/catalogue.json")?;
        for raid in array_field(&raids, "/records")? {
            if raid["active"] == true {
                for variant in array_field(raid, "/variants")? {
                    key_references(&variant["waves"], "oteryn:creature.", &mut supply.creatures);
                }
            }
        }
        let bosses = document("content/encounters/bosses/crystal-lever-candidates.json")?;
        for row in array_field(&bosses, "/records")? {
            if row["native_profile_sha256"].is_string()
                && row["blockers"].as_array().is_some_and(Vec::is_empty)
            {
                key_references(
                    &row["creature_key"],
                    "oteryn:creature.",
                    &mut supply.creatures,
                );
            }
        }
        let world = crate::quest::world_callbacks::resolved_callbacks(catalogue)?;
        for callback in world {
            if let Some(encounter) = &callback.effects.encounter {
                supply.creatures.extend(
                    encounter
                        .monsters
                        .iter()
                        .map(|monster| monster.creature.clone()),
                );
            }
        }
        indexed_records("content/loot/index.json", |row| {
            for entry in array_field(row, "/definition/entries")? {
                if entry["probability_ppm"]
                    .as_u64()
                    .is_some_and(|chance| chance > 0)
                    && entry["max_count"].as_u64().is_some_and(|count| count > 0)
                {
                    key_references(&entry["item"], "oteryn:item.", &mut supply.items);
                }
            }
            Ok(())
        })?;
        indexed_records("content/services/trade/index.json", |row| {
            for offer in row["declaration"]["offers"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if offer["direction"] == "SellToPlayer" {
                    key_references(&offer["item"], "oteryn:item.", &mut supply.items);
                }
            }
            Ok(())
        })?;
        indexed_records("content/interactions/reward_claims/index.json", |row| {
            for field in ["placements", "native_contents"] {
                key_references(&row["definition"][field], "oteryn:item.", &mut supply.items);
            }
            Ok(())
        })?;
        for row in array_field(
            &document("content/quests/authored-death-loot.json")?,
            "/rules",
        )? {
            if let Some(source) = row["item_source_id"].as_u64() {
                supply.items.insert(format!("oteryn:item.tibia.i{source}"));
            }
        }
        let recipes = document("content/quests/carried-recipes.json")?;
        let recipes = recipes
            .as_array()
            .ok_or("carried-recipes.json is not an array")?;
        // The runtime opens a reward bag from the generated catalogue (items
        // crate `reward_bag::reward_bags`); its rewards are sourced once the bag is.
        // Mirror `reward_bag_conversion`: the first playable row of a key opens it,
        // a weighted bag draws only `0..roll_max` so later rows are never minted,
        // and each prize is minted as `created_reward_item_id` converts it.
        let mut bag_pools: Vec<(String, BTreeSet<String>)> = Vec::new();
        for bag in array_field(
            &document("tools/content-schema/native-gameplay/reward-bag-catalogue.json")?,
            "/bags",
        )? {
            let key = text_field(bag, "/bag")?;
            if bag["playable"] != true || bag_pools.iter().any(|(seen, _)| seen == key) {
                continue;
            }
            let weighted = bag["selection"]
                .as_str()
                .is_none_or(|kind| kind == "weighted");
            let upper = bag["roll_max"].as_u64().filter(|_| weighted);
            let mut start = 0_u64;
            let mut rewards = BTreeSet::new();
            for reward in array_field(bag, "/rewards")? {
                let weight = reward["weight"].as_u64().unwrap_or(0);
                if !weighted || (weight > 0 && upper.is_none_or(|upper| start < upper)) {
                    rewards.insert(minted_item_key(text_field(reward, "/item")?));
                }
                start = start.saturating_add(weight);
            }
            bag_pools.push((key.to_owned(), rewards));
        }
        // A closed loop of hand-ins cannot bootstrap its own inputs. Discover
        // mint outputs only after the carried operands have a source.
        loop {
            let before = supply.items.len();
            for (bag, rewards) in &bag_pools {
                if supply.items.contains(bag) {
                    supply.items.extend(rewards.iter().cloned());
                }
            }
            for callback in callbacks {
                if reward_inputs(callback).all(|key| supply.items.contains(key)) {
                    supply.items.extend(
                        callback
                            .give
                            .iter()
                            .chain(callback.weighted_rewards.iter().map(|entry| &entry.reward))
                            .flat_map(reward_outputs)
                            .map(str::to_owned),
                    );
                }
            }
            for recipe in recipes {
                // Credit only rows the carried runtime path accepts: the carried
                // resolver (items `item_craft::quest_recipes`) leaves world_station
                // rows to the station route; the craft admission trigger (migration
                // 4102) admits a retained source only for the icicle-chisel ice
                // flowers, so the juice squeezer craft rolls back; the rottin-wood
                // lucky charm needs an active hunt track (durability `item_craft`).
                let key = text_field(recipe, "/key")?;
                if recipe["world_station"] == true
                    || (recipe["reusable_source"] == true
                        && key != "oteryn:quest-craft/within-the-tides/beautiful-ice-flowers")
                    || key == "oteryn:quest-craft/rottin-wood/lucky-charm"
                {
                    continue;
                }
                let item = |id: &Value| id.as_u64().map(|id| format!("oteryn:item.tibia.i{id}"));
                let ingredients = array_field(recipe, "/ingredients")?;
                if ingredients
                    .iter()
                    .all(|id| item(id).is_some_and(|key| supply.items.contains(&key)))
                {
                    for output in array_field(recipe, "/outputs")? {
                        supply.items.extend(item(&output[0]));
                    }
                }
            }
            for callback in world {
                if world_inputs(callback).all(|key| supply.items.contains(key))
                    && unsourced_target_tool(callback, &supply.items).is_none()
                {
                    supply.items.extend(
                        callback
                            .item_reward
                            .iter()
                            .chain(callback.effects.item_reward.iter())
                            .flat_map(reward_outputs)
                            .map(str::to_owned),
                    );
                    supply.items.extend(
                        callback
                            .item_on_target
                            .iter()
                            .filter_map(|exchange| exchange.replacement.clone()),
                    );
                    // A lever that creates loose items on the floor is their source.
                    supply.items.extend(
                        callback
                            .effects
                            .ground_outputs
                            .iter()
                            .map(|output| output.item.clone()),
                    );
                }
            }
            if supply.items.len() == before {
                break;
            }
        }
        Ok(supply)
    }

    pub(super) fn check(&self, quest: &BoundQuest, findings: &mut Vec<Finding>) {
        for stage in &quest.stages {
            let mut require = |kind, key: &str, providers: &BTreeSet<String>| {
                if !providers.contains(key) {
                    findings.push(finding(kind, format!("{}/{key}", stage.key)));
                }
            };
            match &stage.trigger {
                Trigger::NpcDialogue {
                    callback,
                    alternatives,
                } => {
                    for callback in std::iter::once(callback.as_ref()).chain(alternatives) {
                        require("npc-without-placement", &callback.npc, &self.npcs);
                        for item in reward_inputs(callback) {
                            require("item-without-source", item, &self.items);
                        }
                    }
                }
                Trigger::CarriedUse { callback } => {
                    for item in reward_inputs(callback) {
                        require("item-without-source", item, &self.items);
                    }
                    if let Some(creature) = &callback.creature_target {
                        require("creature-without-source", creature, &self.creatures);
                    }
                }
                Trigger::Collect { collection } => {
                    for item in &collection.items {
                        require("item-without-source", &item.item, &self.items);
                    }
                }
                Trigger::Kill { counter } => {
                    require(
                        "creature-without-source",
                        &counter.creature,
                        &self.creatures,
                    );
                }
                Trigger::Hit { objective } => {
                    if let HitSource::Weapon { item } | HitSource::Rune { item, .. } =
                        &objective.source
                    {
                        require("item-without-source", item, &self.items);
                    }
                    require(
                        "creature-without-source",
                        &objective.creature,
                        &self.creatures,
                    );
                }
                Trigger::MapUse { callback } | Trigger::StepIn { callback } => {
                    for item in world_inputs(callback) {
                        require("item-without-source", item, &self.items);
                    }
                    if let Some(item) = unsourced_target_tool(callback, &self.items) {
                        require("item-without-source", item, &self.items);
                    }
                }
                Trigger::TerrainUse { .. }
                | Trigger::TaskBoardUse { .. }
                | Trigger::DoorUse { .. } => {}
            }
        }
    }
}

fn document(path: &str) -> TestResult<Value> {
    Ok(serde_json::from_slice(&std::fs::read(
        repository().join(path),
    )?)?)
}

/// Mirror of items `reward_bag::event_containers::created_reward_item_id` (this crate
/// cannot depend on items): Crystal Item::CreateItem grants base soft boots 6529
/// for the music-box prize 3549, so only 6529 is ever minted.
fn minted_item_key(key: &str) -> String {
    match key {
        "oteryn:item.tibia.i3549" => "oteryn:item.tibia.i6529".to_owned(),
        _ => key.to_owned(),
    }
}

fn key_references(value: &Value, prefix: &str, keys: &mut BTreeSet<String>) {
    match value {
        Value::String(key) if key.starts_with(prefix) => {
            keys.insert(key.clone());
        }
        Value::Array(children) => {
            for child in children {
                key_references(child, prefix, keys);
            }
        }
        Value::Object(fields) => {
            for child in fields.values() {
                key_references(child, prefix, keys);
            }
        }
        _ => {}
    }
}

fn reward_inputs(callback: &RewardCallback) -> impl Iterator<Item = &str> {
    callback
        .take
        .iter()
        .chain(&callback.present)
        .map(|item| item.item.as_str())
        .chain(callback.carried_item.as_deref())
        .chain(callback.carried_target.as_deref())
        .chain(
            callback
                .requirements
                .iter()
                .flat_map(|entry| &entry.owned_items)
                .map(|item| item.item.as_str()),
        )
}

fn world_inputs(callback: &crate::quest::world_callbacks::Callback) -> impl Iterator<Item = &str> {
    callback
        .offerings
        .iter()
        .map(|item| item.item.as_str())
        .chain(callback.present.iter().map(|item| item.item.as_str()))
}

/// The carried tool of a world use: runtime admits the declared item or any
/// of its exact alternatives, so one sourced definition satisfies it.
fn unsourced_target_tool<'a>(
    callback: &'a crate::quest::world_callbacks::Callback,
    items: &BTreeSet<String>,
) -> Option<&'a str> {
    callback
        .item_on_target
        .as_ref()
        .filter(|tool| {
            !std::iter::once(&tool.item)
                .chain(&tool.alternatives)
                .any(|item| items.contains(item))
        })
        .map(|tool| tool.item.as_str())
}

fn reward_outputs(reward: &ItemReward) -> impl Iterator<Item = &str> {
    std::iter::once(reward.item.as_str()).chain(
        reward
            .contents
            .iter()
            .chain(&reward.additional)
            .chain(&reward.backpack_outputs)
            .map(|item| item.item.as_str()),
    )
}
