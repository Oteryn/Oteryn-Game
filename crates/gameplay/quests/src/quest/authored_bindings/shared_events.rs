//! One ownership check over the composed World and reward rows of every Quest document.
//!
//! An entry file is checked against the base rows, and a binding file against itself. Only the
//! composed registry shows a binding row beside a row of another source.
use super::{AUTHORED_BINDING_DOCUMENTS, Bindings};
use crate::quest::reward_callbacks::{self, RewardCallback};
use crate::quest::world_callbacks::{self, Callback, Storage};
use crate::r4_entries::{
    R4_NATIVE_COUNTERPARTS, R4_NATIVE_REWARD_CALLBACKS, R4_NPC_CALLBACKS, R4_WORLD_CALLBACKS,
};
#[path = "shared_events/dialogue.rs"]
mod dialogue;
use serde_json::Value;
use std::collections::BTreeSet;

/// The reviewed pairs of the shipped documents, written by the capture in the tests. A Quest
/// never adds a line; its collision is fixed in its content.
pub(in crate::quest) const ACCEPTED_PAIRS: &str = include_str!("shared_event_pairs.txt");

/// The directory of a document set and its `(name, text)` files.
pub(in crate::quest) type Documents<'a> = (&'a str, &'a [(&'a str, &'a str)]);

pub(in crate::quest) fn shipped_documents() -> [Documents<'static>; 5] {
    [
        // These names already carry their directory.
        ("", AUTHORED_BINDING_DOCUMENTS),
        ("npc-callbacks/", R4_NPC_CALLBACKS),
        ("native-reward-callbacks/", R4_NATIVE_REWARD_CALLBACKS),
        ("world-callbacks/", R4_WORLD_CALLBACKS),
        ("native-counterparts/", R4_NATIVE_COUNTERPARTS),
    ]
}

/// Refuse a binding row that answers the event of another row, unless `accepted` lists the pair.
///
/// `accepted` has one `world|reward <key> <key>` line per pair, the lower key first. Rows of one
/// binding record may share an event while one track can never admit both. A mount or outfit of
/// two World rows, and a tool that two rows use on one target definition, are never accepted.
///
/// This is an ownership check for authors. It does not promise which row the runtime selects:
/// the known precedence stays in `dispatch`. It does not cover:
/// - rows that `dispatch` matches in its own way (`matches_reward_keyword`): some or all rows of
///   Skjaar, Jorge, Gnomilly, Gnombold, Gnomargery, Cael, Gnommander, Chavis, Curos, Zalamon and
///   the Gnome Trooper, and the key rows `shirith-key-3033`, `l6-mad-mage-prisoner-apples` and
///   `l6-mad-mage-prisoner-key`;
/// - a word that `dispatch` takes at another topic, as `mission` for Rottin and Storkus;
/// - a mount or outfit of reward rows: several rows grant one outfit on purpose, as the Shaman
///   and Warmaster outfits;
/// - a placement with a unique and an action id, which can match two unrelated selectors;
/// - NPC rule programmes, and `terrain_use`, `door_use`, `collect`, `task_board_use`, `hit` and
///   `kill` stages, which have their own matchers.
pub(in crate::quest) fn refuse_shared_events(
    source: &Bindings,
    world: &[Callback],
    rewards: &[RewardCallback],
    accepted: &str,
    documents: &[Documents<'_>],
) -> Result<(), String> {
    let refused = |claim: &str, left: &str, right: &str| {
        Err(format!(
            "{claim}: {left} ({}) conflicts with {right} ({})",
            files_of(left, documents),
            files_of(right, documents)
        ))
    };
    if let Some((left, right)) = world_callbacks::shared_definition_target(world) {
        return refused("definition-target callback tool", left, right);
    }
    let mut owned_twice = None;
    each_bound_pair(source, world, |left, right, _| {
        if owned_twice.is_none() && world_callbacks::shares_ownership(left, right) {
            owned_twice = Some((left.key.as_str(), right.key.as_str()));
        }
    });
    if let Some((left, right)) = owned_twice {
        return refused("callback key, mount or outfit", left, right);
    }
    let accepted: BTreeSet<&str> = accepted.lines().collect();
    for (registry, left, right) in shared_event_pairs(source, world, rewards) {
        if !accepted.contains(format!("{registry} {left} {right}").as_str()) {
            return refused(&format!("{registry} event"), left, right);
        }
    }
    Ok(())
}

/// The accepted list of exactly these rows.
#[cfg(test)]
pub(in crate::quest) fn shared_event_lines(
    source: &Bindings,
    world: &[Callback],
    rewards: &[RewardCallback],
) -> String {
    shared_event_pairs(source, world, rewards)
        .into_iter()
        .map(|(registry, left, right)| format!("{registry} {left} {right}\n"))
        .collect()
}

/// `(registry, lower key, higher key)` of every pair that needs an accepted line.
fn shared_event_pairs<'a>(
    source: &Bindings,
    world: &'a [Callback],
    rewards: &'a [RewardCallback],
) -> BTreeSet<(&'static str, &'a str, &'a str)> {
    let mut pairs = BTreeSet::new();
    insert_shared(source, world, &mut pairs);
    insert_shared(source, rewards, &mut pairs);
    pairs
}

fn insert_shared<'a, R: Row>(
    source: &Bindings,
    rows: &'a [R],
    pairs: &mut BTreeSet<(&'static str, &'a str, &'a str)>,
) {
    each_bound_pair(source, rows, |left, right, one_record| {
        if left.shares_event(right) && !(one_record && left.disjoint_gates(right)) {
            let (left, right) = (left.key(), right.key());
            pairs.insert((R::REGISTRY, left.min(right), left.max(right)));
        }
    });
}

/// Visit every pair of rows with a binding row once, and say whether one record has both.
fn each_bound_pair<'a, R: Row>(
    source: &Bindings,
    rows: &'a [R],
    mut visit: impl FnMut(&'a R, &'a R, bool),
) {
    let keys = R::bound_keys(source);
    let (bound, others): (Vec<&R>, Vec<&R>) = rows.iter().partition(|row| keys.contains(row.key()));
    for (index, &left) in bound.iter().enumerate() {
        for &right in &bound[index + 1..] {
            // A binding row always names the Quest of its record.
            visit(left, right, left.quest() == right.quest());
        }
        for &right in &others {
            visit(left, right, false);
        }
    }
}

/// One track, read once for both rows, admits at most one of them.
fn disjoint(left: &[Storage], right: &[Storage]) -> bool {
    left.iter().any(|left| {
        right.iter().any(|right| {
            left.track == right.track
                && (left.maximum < right.minimum || right.maximum < left.minimum)
        })
    })
}

/// Every file that supplies or changes the row.
fn files_of(key: &str, documents: &[Documents<'_>]) -> String {
    let files: Vec<_> = documents
        .iter()
        .flat_map(|(directory, files)| files.iter().map(move |file| (directory, file)))
        .filter(|(_, (_, text))| supplies(text, key))
        .map(|(directory, (name, _))| format!("{directory}{name}"))
        .collect();
    if files.is_empty() {
        "shared documents".into()
    } else {
        files.join(", ")
    }
}

fn supplies(text: &str, key: &str) -> bool {
    let lists = |document: &Value, rows: &str, field: &str| {
        document[rows]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row[field].as_str() == Some(key)))
    };
    serde_json::from_str::<Value>(text).is_ok_and(|document| {
        lists(&document, "callbacks", "key") || lists(&document, "counterparts", "callback")
    }) || Bindings::parse(text.as_bytes()).is_ok_and(|bindings| {
        Callback::bound_keys(&bindings).contains(key)
            || RewardCallback::bound_keys(&bindings).contains(key)
    })
}

trait Row {
    const REGISTRY: &'static str;
    fn bound_keys(source: &Bindings) -> BTreeSet<&str>;
    fn key(&self) -> &str;
    fn quest(&self) -> &str;
    fn storage(&self) -> &[Storage];
    fn shares_event(&self, other: &Self) -> bool;
    fn disjoint_gates(&self, other: &Self) -> bool {
        disjoint(self.storage(), other.storage())
    }
}

impl Row for Callback {
    const REGISTRY: &'static str = "world";
    fn bound_keys(source: &Bindings) -> BTreeSet<&str> {
        source
            .world_callbacks()
            .map(|row| row.key.as_str())
            .collect()
    }
    fn key(&self) -> &str {
        &self.key
    }
    fn quest(&self) -> &str {
        &self.quest
    }
    fn storage(&self) -> &[Storage] {
        &self.storage
    }
    fn shares_event(&self, other: &Self) -> bool {
        world_callbacks::shares_event(self, other)
            && !(self.quest == other.quest && world_callbacks::separate_bands(self, other))
    }
}

#[path = "disjoint_rewards.rs"]
mod disjoint_rewards;

impl Row for RewardCallback {
    fn disjoint_gates(&self, other: &Self) -> bool {
        disjoint(&self.storage, &other.storage) || disjoint_rewards::counts(self, other)
    }

    const REGISTRY: &'static str = "reward";
    fn bound_keys(source: &Bindings) -> BTreeSet<&str> {
        source
            .reward_callbacks()
            .map(|row| row.key.as_str())
            .collect()
    }
    fn key(&self) -> &str {
        &self.key
    }
    fn quest(&self) -> &str {
        &self.quest
    }
    fn storage(&self) -> &[Storage] {
        &self.storage
    }
    fn shares_event(&self, other: &Self) -> bool {
        reward_callbacks::same_callback_event(self, other)
            && !dialogue::mutually_exclusive(self, other)
    }
}

#[cfg(test)]
#[path = "shared_events_tests.rs"]
mod tests;
