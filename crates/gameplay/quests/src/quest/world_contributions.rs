//! Exact inputs for contribution callbacks published by the quest content owner. Which callback
//! credits which World counter is a row of `content/quests/world-contributions/r4_<name>.json`.
use super::{
    QuestStateCatalogue, QuestTransition, reward_callbacks::RewardCallback, world_callbacks,
};
use crate::r4_entries::{R4_WORLD_CONTRIBUTIONS, parse_rows};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::OnceLock};

/// One callback that takes one Item and credits one unit to a World counter.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contribution {
    quest: String,
    callback: String,
    item: String,
    counter: Counter,
}

/// The World counters that the durable owner knows, each with its one kind of cause.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Counter {
    AwashCoal(Placement),
    SteamshipCoal(Delivery),
}

/// The exact map object that the Item is used on.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    position: world_callbacks::Position,
    appearance: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    npc: String,
}

/// Rows with the name of their file.
type Rows<'a> = Vec<(&'a str, Contribution)>;

fn parse<'a>(documents: &[(&'a str, &str)]) -> Result<Rows<'a>, String> {
    let rows = parse_rows::<Contribution>(documents)?;
    let mut callbacks = BTreeSet::new();
    let mut positions = BTreeSet::new();
    for (name, row) in &rows {
        let valid = match &row.counter {
            Counter::AwashCoal(target) => {
                target.appearance != 0 && positions.insert(target.position)
            }
            Counter::SteamshipCoal(delivery) => {
                delivery.npc.starts_with("oteryn:npc.") && super::valid_quest_key(&delivery.npc)
            }
        };
        if !valid
            || !row.item.starts_with("oteryn:item.")
            || ![&row.quest, &row.callback, &row.item]
                .into_iter()
                .all(|key| super::valid_quest_key(key))
            || !callbacks.insert(&row.callback)
        {
            return Err(format!(
                "{name}: invalid or duplicate World contribution {}",
                row.callback
            ));
        }
    }
    Ok(rows)
}

fn rows() -> Result<&'static Rows<'static>, String> {
    #[cfg(test)]
    if let Some(error) = tests::refusal() {
        return Err(error);
    }
    static ROWS: OnceLock<Result<Rows<'static>, String>> = OnceLock::new();
    ROWS.get_or_init(|| parse(R4_WORLD_CONTRIBUTIONS))
        .as_ref()
        .map_err(Clone::clone)
}

/// The row of one callback of its Quest. Without a valid document nothing contributes.
fn row(quest: &str, callback: &str) -> Option<&'static Contribution> {
    rows()
        .ok()?
        .iter()
        .map(|(_, row)| row)
        .find(|row| row.quest == quest && row.callback == callback)
}

/// Refuse the boot when an entry document is invalid; the readers below cannot report it.
pub(super) fn check() -> Result<(), String> {
    rows().map(|_| ())
}

/// Every row is the exact contribution of a bound callback, so an unknown name is refused.
pub(super) fn verify(catalogue: &QuestStateCatalogue) -> Result<(), String> {
    verify_rows(rows()?, catalogue)
}

fn verify_rows(rows: &Rows<'_>, catalogue: &QuestStateCatalogue) -> Result<(), String> {
    let bindings = catalogue
        .authored_bindings
        .as_ref()
        .ok_or("World contributions without authored bindings")?;
    for (name, row) in rows {
        if !bindings.world.iter().any(|callback| pumps(row, callback))
            && !bindings.rewards.iter().any(|callback| ships(row, callback))
        {
            return Err(format!(
                "{name}: no bound callback contributes as {}",
                row.callback
            ));
        }
    }
    Ok(())
}

pub fn ship_coal(callback: &RewardCallback) -> Option<u32> {
    row(&callback.quest, &callback.key)
        .is_some_and(|row| ships(row, callback))
        .then_some(1)
}

fn ships(row: &Contribution, callback: &RewardCallback) -> bool {
    let (Counter::SteamshipCoal(delivery), [coal]) = (&row.counter, callback.take.as_slice())
    else {
        return false;
    };
    callback.quest == row.quest
        && callback.key == row.callback
        && callback.repeatable
        && callback.npc == delivery.npc
        && callback.carried_item.is_none()
        && callback.world_claim.is_none()
        && callback.give.is_none()
        && callback.fee.is_none()
        && callback.experience.is_none()
        && callback.storage.is_empty()
        && callback.state_ops.is_empty()
        && !callback.completes
        && coal.item == row.item
        && coal.fluid_subtype.is_none()
        && coal.count == 1
}

pub fn pump_coal(callback: &world_callbacks::Callback) -> Option<u32> {
    callback.item_on_target.as_ref()?;
    row(&callback.quest, &callback.key)
        .is_some_and(|row| pumps(row, callback))
        .then_some(1)
}

fn pumps(row: &Contribution, callback: &world_callbacks::Callback) -> bool {
    let (Counter::AwashCoal(target), Some(input), Some(selector)) = (
        &row.counter,
        &callback.item_on_target,
        &callback.selector.native,
    ) else {
        return false;
    };
    callback.quest == row.quest
        && callback.key == row.callback
        && callback.requires_world_admission
        && callback.trigger == world_callbacks::Trigger::Use
        && callback.actor_kind == world_callbacks::ActorKind::Player
        && selector.position == target.position
        && selector.appearance == target.appearance
        && selector.ordinal == 1
        && callback.selector.position.is_none()
        && callback.selector.unique.is_none()
        && callback.selector.action.is_none()
        && callback.passages.is_empty()
        && input.item == row.item
        && input.selected_instance
        && !input.on_step
        && !input.reusable
        && !input.target_remove
        && input.target_replacement.is_none()
        && input.ingredients.is_empty()
        && input.replacement.is_none()
        && input.alternatives.is_empty()
        && input.count == 1
}

pub(super) fn awash_transition(transition: &QuestTransition) -> bool {
    transition.experience.is_none()
        && row(&transition.quest, &transition.key)
            .is_some_and(|row| matches!(row.counter, Counter::AwashCoal(_)))
}

pub(super) fn is_stateless_contribution(stage: &super::authored_bindings::Stage) -> bool {
    use super::authored_bindings::Trigger;
    !stage.completes
        && match &stage.trigger {
            Trigger::NpcDialogue {
                callback,
                alternatives,
            } => alternatives.is_empty() && ship_coal(callback).is_some(),
            Trigger::MapUse { callback } => pump_coal(callback).is_some(),
            _ => false,
        }
}

#[cfg(test)]
#[path = "world_contributions_tests.rs"]
mod tests;
