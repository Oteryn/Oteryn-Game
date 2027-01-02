//! Carried tools for whatever a map object shows at the moment: the `live_target` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables::{self, Key, leaked};
use super::world_callbacks::{ActorKind, Callback, Trigger};
use serde::Deserialize;

const MAX_SHOWN: usize = 64;

/// The callback row `callback` names a selected tool and no object of its own. It answers on
/// every map object that shows one of `shows`, however the object came to show it. Without
/// `shows` it answers where no other row takes the tool, as a punishment for a wrong target does.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveTarget {
    #[serde(deserialize_with = "leaked")]
    pub callback: Key,
    #[serde(default)]
    pub shows: Vec<u16>,
    pub sources: Vec<String>,
}

impl LiveTarget {
    pub(super) fn check(&self) -> Result<(), String> {
        let valid = self.shows.len() <= MAX_SHOWN
            && !self.shows.contains(&0)
            && self
                .shows
                .iter()
                .enumerate()
                .all(|(index, shown)| !self.shows[..index].contains(shown))
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid live target {}", self.callback))
    }

    #[must_use]
    pub fn takes(&self, shown: u16) -> bool {
        self.shows.contains(&shown)
    }

    /// Whether the row waits for a tool that no other row takes.
    #[must_use]
    pub fn takes_the_rest(&self) -> bool {
        self.shows.is_empty()
    }

    fn overlaps(&self, other: &Self) -> bool {
        (self.takes_the_rest() && other.takes_the_rest())
            || self.shows.iter().any(|shown| other.takes(*shown))
    }
}

#[must_use]
pub fn rows() -> &'static [LiveTarget] {
    &mechanic_tables::get().live_targets
}

#[must_use]
pub fn of(callback: &str) -> Option<&'static LiveTarget> {
    rows().iter().find(|row| row.callback == callback)
}

/// The object comes from the `live_target` row alone, and the tool is the one that the player
/// chose.
pub(super) fn valid(callback: &Callback) -> bool {
    let selector = &callback.selector;
    callback.trigger == Trigger::Use
        && callback.actor_kind == ActorKind::Player
        && callback.requires_world_admission
        && !callback.reversible
        && !callback.opening_only
        && callback.lever.is_none()
        && callback.passages.is_empty()
        && callback.teleport.is_none()
        && callback.offerings.is_empty()
        && callback
            .item_on_target
            .as_ref()
            .is_some_and(|tool| tool.selected_instance && !tool.target_remove)
        && selector.target_definition.is_none()
        && selector.native.is_none()
        && selector.position.is_none()
        && selector.position_aliases.is_empty()
        && selector.unique.is_none()
        && selector.action.is_none()
        && selector.ordinal.is_none()
        && selector.appearance.is_none()
}

/// Two rows for one tool on one object would leave the answer open.
pub(super) fn check_registry(callbacks: &[Callback]) -> Result<(), String> {
    check_pairs(rows(), callbacks)
}

fn check_pairs(rows: &[LiveTarget], callbacks: &[Callback]) -> Result<(), String> {
    let named = rows
        .iter()
        .filter_map(|row| {
            let callback = callbacks.iter().find(|known| known.key == row.callback)?;
            Some((row, callback))
        })
        .collect::<Vec<_>>();
    for (index, (row, callback)) in named.iter().enumerate() {
        if !valid(callback) {
            return Err(format!("callback {}: invalid live target", callback.key));
        }
        let rival = named[..index]
            .iter()
            .find(|(other, peer)| row.overlaps(other) && share_a_tool(callback, peer));
        if let Some((_, peer)) = rival {
            return Err(format!(
                "callback {} and {}: one tool for one live target",
                peer.key, callback.key
            ));
        }
    }
    Ok(())
}

fn share_a_tool(left: &Callback, right: &Callback) -> bool {
    let tools = |callback: &Callback| {
        callback
            .item_on_target
            .iter()
            .flat_map(|tool| std::iter::once(&tool.item).chain(&tool.alternatives))
            .cloned()
            .collect::<Vec<_>>()
    };
    let right = tools(right);
    tools(left).iter().any(|tool| right.contains(tool))
}

#[cfg(test)]
#[path = "live_targets_tests.rs"]
mod tests;
