//! Core part of `gameplay_transport::kill_reward::loot_notice`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::ProjectV2AuthoringProfileData;
use crate::content::ReferenceItemField;
use crate::content::native_gameplay::NativeGameplayState;
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::OnceLock;

/// The further rolls of the base loot that a corpse holds, fixed when the creature dies.
#[derive(Debug, Default, Clone, Copy)]
pub struct LootReasons {
    /// The creature is the boosted one of the day (`ondroploot_boosted.lua:25-29`).
    pub boosted: bool,
    /// The hazard level of the loot owner gave one roll (`ondroploot_hazard.lua:33-37`).
    pub hazard: bool,
    /// The loot bonus of a prey slot gave a roll (`ondroploot_prey.lua:44-50`).
    pub prey: bool,
}

impl LootReasons {
    /// The words of the donor in the order of its callbacks. A player too tired for loot gets no
    /// further roll and no words (`Player:canReceiveLoot`). The donor's words for the Gut Charm
    /// never show: `generateLootRoll` compares the chance with itself (monstertype.lua:120).
    pub fn words(self, receives_loot: bool, wealth_duplex: bool) -> String {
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
pub struct LootWords {
    reasons: LootReasons,
    pub words: OnceLock<String>,
}

impl LootWords {
    pub fn new(reasons: LootReasons) -> Self {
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
    pub fn settle(&self, receives_loot: bool, wealth_duplex: bool) {
        self.words
            .get_or_init(|| self.reasons.words(receives_loot, wealth_duplex));
    }

    pub fn text(&self) -> &str {
        self.words.get().map_or("", String::as_str)
    }
}

/// The end of a report: " (boosted loot)." or "." (creature.cpp:727-732).
pub fn closing(words: &str) -> String {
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

pub struct ItemName {
    pub name: &'static str,
    pub article: &'static str,
    pub plural: &'static str,
}

// Infobox Object facts keyed by the Global numeric Item ID, not by a display
// alias. Unavailable forms are left empty in the Fandom archive extract.
pub static ITEM_NAMES: LazyLock<HashMap<u32, ItemName>> = LazyLock::new(|| {
    include_str!("../../../../dispatch/src/gameplay_transport/kill_reward/loot_item_names.tsv")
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

/// A look text of a stack ("You see 3 gold coin...") with the sourced plural of its item.
/// An item without a sourced plural keeps its admitted name.
pub fn with_sourced_plural(text: String, production_key: &str, count: u32) -> String {
    let sourced = production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|key| key.parse().ok())
        .and_then(|id| ITEM_NAMES.get(&id))
        .filter(|sourced| count > 1 && !sourced.plural.is_empty());
    let Some(sourced) = sourced else {
        return text;
    };
    match text.strip_prefix(&format!("You see {count} {}", sourced.name)) {
        // Only the whole name is replaced, never the head of a longer one.
        Some(rest) if rest.starts_with(['.', ' ']) => {
            format!("You see {count} {}{rest}", sourced.plural)
        }
        _ => text,
    }
}

pub fn describe_item(name: &str, article: &str, plural: &str, count: u32) -> String {
    if count > 1 {
        format!("{count} {}", if plural.is_empty() { name } else { plural })
    } else if article.is_empty() {
        name.to_owned()
    } else {
        format!("{article} {name}")
    }
}

/// The complete report, split into status-text frames at item boundaries.
pub fn format_report(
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
mod plural_tests {
    use super::with_sourced_plural;

    #[test]
    fn a_stack_is_looked_at_by_its_sourced_plural() {
        let look = |text: &str, key, count| with_sourced_plural(text.into(), key, count);
        let coin = "oteryn:item.tibia.i3031";
        assert_eq!(
            look("You see 3 gold coin.", coin, 3),
            "You see 3 gold coins."
        );
        assert_eq!(look("You see gold coin.", coin, 1), "You see gold coin.");
        assert_eq!(
            look("You see 3 gold coinage.", coin, 3),
            "You see 3 gold coinage."
        );
        assert_eq!(
            look("You see 3 arrow.", "oteryn:item.tibia.i3447", 3),
            "You see 3 arrow."
        );
    }
}
