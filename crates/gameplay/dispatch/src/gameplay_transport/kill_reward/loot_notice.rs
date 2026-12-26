//! Ordinary corpse loot reports use the existing server status-text surface.
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ProjectV2AuthoringProfileData, ReferenceItemField};
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

/// The further rolls of the base loot that a corpse holds, fixed when the creature dies.
#[derive(Debug, Default, Clone, Copy)]
pub(in crate::gameplay_transport) struct LootReasons {
    /// The creature is the boosted one of the day (`ondroploot_boosted.lua:25-29`).
    pub(in crate::gameplay_transport) boosted: bool,
    /// The hazard level of the loot owner gave one roll (`ondroploot_hazard.lua:33-37`).
    pub(in crate::gameplay_transport) hazard: bool,
    /// The loot bonus of a prey slot gave a roll (`ondroploot_prey.lua:44-50`).
    pub(in crate::gameplay_transport) prey: bool,
}

impl LootReasons {
    /// The words of the donor in the order of its callbacks. A player too tired for loot gets no
    /// further roll and no words (`Player:canReceiveLoot`). The donor's words for the Gut Charm
    /// never show: `generateLootRoll` compares the chance with itself (monstertype.lua:120).
    fn words(self, receives_loot: bool, wealth_duplex: bool) -> String {
        if !receives_loot {
            return String::new();
        }
        [
            (self.boosted, "boosted loot"),
            (self.hazard, "hazard system"),
            (self.prey, "active prey bonus"),
            (wealth_duplex, "active wealth duplex"),
        ]
        .into_iter()
        .filter_map(|(given, words)| given.then_some(words))
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// The reasons of one death and, from the first settle on, their words.
#[derive(Debug, Default)]
pub(in crate::gameplay_transport) struct LootWords {
    reasons: LootReasons,
    words: OnceLock<String>,
}

impl LootWords {
    pub(in crate::gameplay_transport) fn new(reasons: LootReasons) -> Self {
        Self {
            reasons,
            words: OnceLock::new(),
        }
    }

    /// The words of a death whose prey slot gave its roll before the first settle.
    pub(in crate::gameplay_transport) fn with_prey(&self) -> Self {
        Self::new(LootReasons {
            prey: true,
            ..self.reasons
        })
    }

    /// A repeated settle keeps the loot of the first one, and so its words.
    pub(in crate::gameplay_transport) fn settle(&self, receives_loot: bool, wealth_duplex: bool) {
        self.words
            .get_or_init(|| self.reasons.words(receives_loot, wealth_duplex));
    }

    pub(in crate::gameplay_transport) fn text(&self) -> &str {
        self.words.get().map_or("", String::as_str)
    }
}

/// The end of a report: " (boosted loot)." or "." (creature.cpp:727-732).
pub(in crate::gameplay_transport) fn closing(words: &str) -> String {
    if words.is_empty() {
        ".".to_owned()
    } else {
        format!(" ({words}).")
    }
}

/// The creature's inspection name ("a demon"), as the loot report names it.
pub(in crate::gameplay_transport) fn creature_name<'a>(
    native: &'a NativeGameplayState,
    key: &str,
) -> Option<&'a str> {
    let row = native
        .creature_profiles()
        .records
        .iter()
        .find(|row| row.profile.target.key == key)?;
    let ProjectV2AuthoringProfileData::Creature(profile) = &row.profile.data else {
        return None;
    };
    let details = profile.details.as_deref()?;
    Some(if details.inspection.is_empty() {
        &details.display_name
    } else {
        details
            .inspection
            .strip_prefix("You see ")
            .unwrap_or(&details.inspection)
    })
}

struct ItemName {
    name: &'static str,
    article: &'static str,
    plural: &'static str,
}

// Infobox Object facts keyed by the Global numeric Item ID, not by a display
// alias. Unavailable forms are left empty in the Fandom archive extract.
static ITEM_NAMES: LazyLock<HashMap<u32, ItemName>> = LazyLock::new(|| {
    include_str!("loot_item_names.tsv")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let id = fields.next()?.parse().ok()?;
            Some((
                id,
                ItemName {
                    name: fields.next()?,
                    article: sourced_form(fields.next()?),
                    plural: sourced_form(fields.next()?),
                },
            ))
        })
        .collect()
});

fn sourced_form(form: &str) -> &str {
    if form == "-" { "" } else { form }
}

/// One item of the report: "a gold coin", "11 gold coins" or the admitted name.
pub(in crate::gameplay_transport) fn item_description(
    native: Option<&NativeGameplayState>,
    item: &crate::combat::LootDefinitionRef,
    count: u32,
) -> String {
    let sourced = item
        .production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|key| key.parse().ok())
        .and_then(|id| ITEM_NAMES.get(&id));
    if let Some(sourced) = sourced {
        return describe_item(sourced.name, sourced.article, sourced.plural, count);
    }
    let policy =
        native.and_then(|native| native.item_policy(&item.production_key, &item.revision_ref));
    if let Some(policy) = policy
        && let ReferenceItemField::Known(presentation) = &policy.record().semantics.presentation
        && let ReferenceItemField::Known(name) = &presentation.name
    {
        return describe_item(name, "", "", count);
    }
    describe_item(&item.production_key, "", "", count)
}

fn describe_item(name: &str, article: &str, plural: &str, count: u32) -> String {
    if count > 1 {
        format!("{count} {}", if plural.is_empty() { name } else { plural })
    } else if article.is_empty() {
        name.to_owned()
    } else {
        format!("{article} {name}")
    }
}

/// The complete report, split into status-text frames at item boundaries.
pub(in crate::gameplay_transport) fn format_report(
    creature: &str,
    descriptions: impl IntoIterator<Item = String>,
    words: &str,
) -> Vec<String> {
    let closing = closing(words);
    let mut line = format!("Loot of {creature}: ");
    let mut lines = Vec::new();
    let mut items = descriptions.into_iter().peekable();
    if items.peek().is_none() {
        line.push_str("nothing");
        line.push_str(&closing);
    }
    while let Some(item) = items.next() {
        let suffix = if items.peek().is_some() {
            ","
        } else {
            closing.as_str()
        };
        if line.len() + item.len() + suffix.len() > MAX_SERVER_MOTD_BYTES {
            lines.push(std::mem::take(&mut line).trim_end().to_owned());
        }
        line.push_str(&item);
        line.push_str(suffix);
        if items.peek().is_some() {
            line.push(' ');
        }
    }
    lines.push(line);
    // Bounds on the known item names keep each entry within the existing
    // status-text limit. Split a longer admitted fallback at UTF-8 boundaries.
    lines.into_iter().flat_map(split_status_text).collect()
}

fn split_status_text(mut line: String) -> Vec<String> {
    let mut lines = Vec::new();
    while line.len() > MAX_SERVER_MOTD_BYTES {
        let end = line.floor_char_boundary(MAX_SERVER_MOTD_BYTES);
        let tail = line.split_off(end);
        lines.push(std::mem::replace(&mut line, tail));
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_report_uses_global_articles_counts_and_nothing() {
        let coins = &ITEM_NAMES[&3031];
        let rapier = &ITEM_NAMES[&3284];
        assert_eq!(
            format_report(
                "a demon",
                [
                    describe_item(coins.name, coins.article, coins.plural, 11),
                    describe_item(rapier.name, rapier.article, rapier.plural, 1),
                ],
                "",
            ),
            ["Loot of a demon: 11 gold coins, an ice rapier."]
        );
        assert_eq!(
            format_report("an angry demon", [], ""),
            ["Loot of an angry demon: nothing."]
        );
    }

    #[test]
    fn the_report_names_the_reasons_of_further_rolls() {
        let all = LootReasons {
            boosted: true,
            hazard: true,
            prey: true,
        };
        let words = LootWords::new(all);
        assert_eq!(words.text(), "");
        words.settle(true, true);
        words.settle(false, false);
        assert_eq!(
            format_report("a demon", ["a gold coin".to_owned()], words.text()),
            [
                "Loot of a demon: a gold coin (boosted loot, hazard system, active prey bonus, \
                 active wealth duplex)."
            ]
        );
        let prey = LootReasons {
            prey: true,
            ..Default::default()
        };
        assert_eq!(
            format_report("a demon", [], &prey.words(true, false)),
            ["Loot of a demon: nothing (active prey bonus)."]
        );
        assert_eq!(all.words(false, false), "");
        assert_eq!(LootReasons::default().words(true, false), "");
    }

    #[test]
    fn long_loot_report_fits_existing_utf8_status_frames() {
        let descriptions = vec!["é".repeat(90); 6];
        let expected = format!("Loot of a demon: {}.", descriptions.join(", "));
        let lines = format_report("a demon", descriptions, "");
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.len() <= MAX_SERVER_MOTD_BYTES));
        assert_eq!(lines.join(" "), expected);
    }
}
