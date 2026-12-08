use super::{BossCategory, BossEncounterPanel};
use oteryn_client_runtime::boss_encounter::catalogue::Entry;
/// Canonical names, real classes and confirmed Character progress; no numeric boss input.
pub fn catalogue_cards(panel: &BossEncounterPanel) -> Vec<&Entry> {
    let search = panel.browser_search.trim().to_lowercase();
    panel
        .catalogue
        .iter()
        .flat_map(|p| &p.entries)
        .filter(|e| {
            let stage = if e.kills == 0 { 0 } else { 1 + e.stage() };
            panel.hidden_stages & (1 << stage) == 0
                && panel.hidden_rarities & (1 << e.category) == 0
                && (panel.browser_category.server_filter() == 0
                    || panel.browser_category.server_filter() == e.category)
                && e.name.to_lowercase().contains(&search)
                && match panel.browser_category {
                    BossCategory::Progress => e.kills > 0,
                    BossCategory::Cooldown => cooldown_key(panel, &e.key).is_some(),
                    _ => true,
                }
        })
        .collect()
}

pub(super) fn cooldown_key<'a>(panel: &'a BossEncounterPanel, creature: &str) -> Option<&'a str> {
    panel
        .snapshot
        .as_ref()?
        .cooldowns
        .iter()
        .find_map(|(key, _)| matches_boss_key(creature, key).then_some(key.as_str()))
}

pub(super) fn matches_boss_key(creature: &str, key: &str) -> bool {
    let room = oteryn_client_runtime::boss_encounter::soul_war_room_key(creature);
    let suffix = creature.strip_prefix("oteryn:creature.");
    key == creature
        || room == Some(key)
        || room.is_none() && suffix.is_some() && suffix == key.strip_prefix("oteryn:boss.")
}

pub(super) fn records(panel: &BossEncounterPanel) -> Vec<&str> {
    catalogue_cards(panel)
        .into_iter()
        .map(|e| e.key.as_str())
        .collect()
}
pub(super) fn text(panel: &BossEncounterPanel) -> String {
    use std::fmt::Write;
    let Some(page) = &panel.catalogue else {
        return "Browse to load the boss gallery".into();
    };
    let mut text = format!(
        "\nBosstiary gallery — {:?}\nTotal boss points: {}\n",
        panel.browser_category, page.points
    );
    for entry in catalogue_cards(panel) {
        let _ = writeln!(
            text,
            "{} {} — {} | {} kills | Stage {}/3 | {} earned points",
            if panel.fields[0] == entry.key {
                ">"
            } else {
                " "
            },
            entry.name,
            entry.category_name(),
            entry.kills,
            entry.stage(),
            entry.earned_points()
        );
        if panel.fields[0] == entry.key {
            for (i, name) in ["Prowess", "Expertise", "Mastery"].into_iter().enumerate() {
                let goal = entry.thresholds[i];
                let _ = writeln!(
                    text,
                    "  {name}: {}/{} | {} total points | {}",
                    entry.kills.min(goal),
                    goal,
                    entry.points[i],
                    if entry.kills >= goal {
                        "complete"
                    } else {
                        "in progress"
                    }
                );
            }
        }
    }
    if catalogue_cards(panel).is_empty() {
        text.push_str("No matching bosses on this page\n");
    }
    text.push_str(if page.next.is_some() {
        "More canonical bosses: Next gallery page\n"
    } else {
        "End of boss catalogue\n"
    });
    text
}
