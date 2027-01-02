//! Who did the damage of the Input Analyser, and with which elements.
use super::{Panel, Section, element_name, largest_first};
use crate::analyser::Tool;
use std::collections::BTreeMap;

/// One source of damage; the largest stands first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamageSource {
    /// Its kind and its creature race.
    pub key: (u8, u32),
    pub name: String,
    /// Its share of all damage taken, as `12.3%`.
    pub share: String,
    /// The damage of this source, then each element with the amount and its share of it.
    pub types: Vec<String>,
}

/// The sources over the analyser's own interval; none while the player hides them.
#[must_use]
pub fn damage_sources(panel: &Panel) -> Vec<DamageSource> {
    if !panel.display.visible(Section::InputSources) {
        return Vec::new();
    }
    let (sources, types, received) = panel.reports.get(Tool::Input.key()).map_or(
        (
            &panel.input_sources,
            &panel.input_source_types,
            panel.received,
        ),
        |report| {
            (
                &report.input_sources,
                &report.input_source_types,
                report.received,
            )
        },
    );
    largest_first(sources)
        .into_iter()
        .map(|(key, total)| {
            let of_source: BTreeMap<u32, u64> = types
                .range((*key, 0)..=(*key, u32::MAX))
                .map(|((_, element), amount)| (*element, *amount))
                .collect();
            DamageSource {
                key: *key,
                name: source_name(panel, *key),
                share: share(*total, received),
                types: std::iter::once(format!("{}: {total}", tr!("Damage")))
                    .chain(
                        largest_first(&of_source)
                            .into_iter()
                            .map(|(element, amount)| {
                                format!(
                                    "{}: {amount} ({})",
                                    element_name(*element),
                                    share(*amount, *total)
                                )
                            }),
                    )
                    .collect(),
            }
        })
        .collect()
}

fn share(value: u64, total: u64) -> String {
    let tenths = u128::from(value) * 1000 / u128::from(total.max(1));
    format!("{}.{}%", tenths / 10, tenths % 10)
}

pub(super) fn source_name(panel: &Panel, (kind, race): (u8, u32)) -> String {
    match (kind, race) {
        (1, 0) => tr!("Creature (race unavailable)").into(),
        (1, race) => race_name(panel, race),
        (2, _) => tr!("Player").into(),
        _ => tr!("Unattributed").into(),
    }
}

/// The creature's name; its number only while the name is not resolved.
pub(in crate::analyser) fn race_name(panel: &Panel, race: u32) -> String {
    panel
        .drop_race_names
        .get(&race)
        .cloned()
        .unwrap_or_else(|| lfmt!("Creature race #{race}", race = race))
}
