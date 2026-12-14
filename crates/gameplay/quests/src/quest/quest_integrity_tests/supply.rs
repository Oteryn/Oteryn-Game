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
        // A closed loop of hand-ins cannot bootstrap its own inputs. Discover
        // mint outputs only after the carried operands have a source.
        loop {
            let before = supply.items.len();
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
            for callback in world {
                if world_inputs(callback).all(|key| supply.items.contains(key)) {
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
        .chain(
            callback
                .item_on_target
                .iter()
                .map(|item| item.item.as_str()),
        )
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
        // A closed loop of hand-ins cannot bootstrap its own inputs. Discover
        // mint outputs only after the carried operands have a source.
        loop {
            let before = supply.items.len();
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
            for callback in world {
                if world_inputs(callback).all(|key| supply.items.contains(key)) {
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
                    let (HitSource::Weapon { item } | HitSource::Rune { item, .. }) =
                        &objective.source;
                    require("item-without-source", item, &self.items);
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
        .chain(
            callback
                .item_on_target
                .iter()
                .map(|item| item.item.as_str()),
        )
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
