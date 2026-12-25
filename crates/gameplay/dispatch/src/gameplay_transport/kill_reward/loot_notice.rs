//! Ordinary corpse loot reports use the existing server status-text surface.
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{ProjectV2AuthoringProfileData, ReferenceItemField};
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use std::collections::HashMap;
use std::sync::LazyLock;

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
) -> Vec<String> {
    let mut line = format!("Loot of {creature}: ");
    let mut lines = Vec::new();
    let mut items = descriptions.into_iter().peekable();
    if items.peek().is_none() {
        line.push_str("nothing.");
    }
    while let Some(item) = items.next() {
        let suffix = if items.peek().is_some() { "," } else { "." };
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
                ]
            ),
            ["Loot of a demon: 11 gold coins, an ice rapier."]
        );
        assert_eq!(
            format_report("an angry demon", []),
            ["Loot of an angry demon: nothing."]
        );
    }

    #[test]
    fn long_loot_report_fits_existing_utf8_status_frames() {
        let descriptions = vec!["é".repeat(90); 6];
        let expected = format!("Loot of a demon: {}.", descriptions.join(", "));
        let lines = format_report("a demon", descriptions);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|line| line.len() <= MAX_SERVER_MOTD_BYTES));
        assert_eq!(lines.join(" "), expected);
    }
}
