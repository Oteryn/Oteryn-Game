//! Shared map sources whose presence follows the World's light period.
use super::{Callback, Document, Position, Trigger};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(super) const CLOCK_CALLBACKS: &str =
    include_str!("../../../../../../content/quests/world-callbacks/qready1-clocks.json");

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Sunrise,
    Day,
    Sunset,
    Night,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    callback: String,
    period: Period,
    source: String,
}

pub struct SharedItem {
    pub callback: String,
    pub position: Position,
    pub appearance: u16,
    pub period: Period,
}

fn items(document: &Document) -> Result<Vec<SharedItem>, String> {
    let invalid = || "invalid light-period item binding".to_owned();
    let mut locations = BTreeSet::new();
    document
        .light_period_items
        .iter()
        .map(|binding| {
            let callback = document
                .callbacks
                .iter()
                .find(|callback| callback.key == binding.callback)
                .ok_or_else(invalid)?;
            let selector = &callback.selector;
            let position = selector.position.ok_or_else(invalid)?;
            let appearance = selector
                .appearance
                .filter(|id| *id != 0)
                .ok_or_else(invalid)?;
            if callback.trigger != Trigger::Use
                || !callback.actor_kind.is_player()
                || !(-15..=0).contains(&position.floor)
                || selector.action.is_some()
                || selector.unique.is_some()
                || selector.native.is_some()
                || !selector.position_aliases.is_empty()
                || selector.ordinal.is_some()
                || !locations.insert((position, appearance))
                || ![
                    "crystal:201189f871d23597b82caf88fd611454a2ddefb8:",
                    "canary:47dfd51f45280a59a1d3e50ba7edd573d7234446:",
                ]
                .iter()
                .any(|prefix| binding.source.starts_with(prefix))
            {
                return Err(invalid());
            }
            Ok(SharedItem {
                callback: binding.callback.clone(),
                position,
                appearance,
                period: binding.period,
            })
        })
        .collect()
}

pub(super) fn validate(document: &Document) -> Result<(), String> {
    items(document).map(|_| ())
}

pub fn shared_items() -> Result<&'static [SharedItem], String> {
    static ITEMS: OnceLock<Result<Vec<SharedItem>, String>> = OnceLock::new();
    ITEMS
        .get_or_init(|| {
            let document =
                serde_json::from_str(CLOCK_CALLBACKS).map_err(|error| error.to_string())?;
            items(&document)
        })
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

pub fn owns(callback: &Callback) -> bool {
    shared_items().is_ok_and(|items| {
        items.iter().any(|item| {
            item.callback == callback.key
                && callback.selector.position == Some(item.position)
                && callback.selector.appearance == Some(item.appearance)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_period_items_resolve_exact_use_callbacks() -> Result<(), String> {
        let callbacks = super::super::load()?;
        let [item] = shared_items()? else {
            return Err("expected one light-period item".into());
        };
        let callback = callbacks
            .iter()
            .find(|callback| callback.key == item.callback)
            .ok_or("light-period action")?;
        assert!(owns(callback));
        assert_eq!(item.period, Period::Night);
        let mut wrong_position = callback.clone();
        wrong_position.selector.position = None;
        assert!(!owns(&wrong_position));
        Ok(())
    }
}
