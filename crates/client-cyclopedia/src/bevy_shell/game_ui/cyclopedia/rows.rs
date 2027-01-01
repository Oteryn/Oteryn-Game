use super::{AchievementSort, CharacterTab, CyclopediaCharacterPanel, Tab};
use oteryn_client_ui::cyclopedia_character as model;

/// The title of a vocation in the language of the client.
pub(super) fn vocation(title: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return title;
    }
    match title {
        "None" => "Brak",
        "Druid" => "Druid",
        "Elder Druid" => "Starszy druid",
        "Sorcerer" => "Czarodziej",
        "Master Sorcerer" => "Mistrz magii",
        "Knight" => "Rycerz",
        "Elite Knight" => "Elitarny rycerz",
        "Paladin" => "Paladyn",
        "Royal Paladin" => "Królewski paladyn",
        "Monk" => "Mnich",
        "Exalted Monk" => "Wzniosły mnich",
        other => other,
    }
}

/// The label and the value of a card in the language of the client.
pub(super) fn card((name, value): (&'static str, String)) -> (String, String) {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() != Language::Pl {
        return (name.into(), value);
    }
    // The model supplies translated card labels, except for the raw vocation title.
    if name == "Vocation" {
        return ("Profesja".into(), vocation(&value).into());
    }
    let label = match name {
        key if key == tr("Health (last saved)") => "Zdrowie (ostatni zapis)",
        key if key == tr("Mana (last saved)") => "Mana (ostatni zapis)",
        key if key == tr("Magic level") => "Poziom magii",
        key if key == tr("Club") => "Broń obuchowa",
        key if key == tr("Distance") => "Walka dystansowa",
        key if key == tr("Fist") => "Walka wręcz",
        key if key == tr("Shielding") => "Obrona tarczą",
        key if key == tr("Fishing") => "Wędkarstwo",
        key if key == tr("Offline training") => "Trening offline",
        other => other,
    };
    (label.into(), value)
}

fn overview_line(row: (&'static str, String)) -> String {
    let (label, value) = card(row);
    format!("{label}: {value}")
}

/// The rows of a statistics page as label and value.
pub(super) fn pairs(tab: Tab, panel: &CyclopediaCharacterPanel) -> Vec<(String, String)> {
    project(tab, panel)
        .into_iter()
        .map(|row| match row.split_once(": ") {
            Some((label, value)) => (label.to_owned(), value.to_owned()),
            None => (row, String::new()),
        })
        .collect()
}

/// The modifiers of the character's spells, when the player opened them.
pub(super) fn augments(panel: &CyclopediaCharacterPanel) -> Vec<String> {
    if !panel.augments.open {
        return Vec::new();
    }
    std::iter::once(model::augment_heading(panel))
        .chain(model::augment_rows(panel).into_iter().map(|row| row.detail))
        .collect()
}

pub(super) fn project(tab: Tab, panel: &CyclopediaCharacterPanel) -> Vec<String> {
    match tab {
        // These pages draw their own rows.
        Tab::Titles
        | Tab::Items
        | Tab::KillCredits
        | Tab::Character(
            CharacterTab::Offence
            | CharacterTab::Defence
            | CharacterTab::Misc
            | CharacterTab::Inspection
            | CharacterTab::RecentDeaths
            | CharacterTab::RecentPvpKills,
        ) => Vec::new(),
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => model::overview_cards(panel)
            .into_iter()
            .map(overview_line)
            .collect(),
        Tab::Character(CharacterTab::Achievements) => {
            super::achievements::lines(panel, AchievementSort::default())
        }
        Tab::Character(CharacterTab::Appearances) | Tab::Familiars => gallery_entries(tab, panel)
            .into_iter()
            .map(|entry| {
                use oteryn_client_runtime::cyclopedia_character::gallery::Kind;
                let kind = match entry.kind {
                    Kind::Outfit => "Outfit",
                    Kind::Mount => "Mount",
                    Kind::Familiar => "Familiar",
                };
                let name = model::Gallery::display_name(entry);
                match panel.gallery.ownership_label(entry) {
                    Some(ownership) => format!("{kind}: {name} ({ownership})"),
                    None => format!("{kind}: {name}"),
                }
            })
            .collect(),
        Tab::Character(CharacterTab::StoreSummary) => {
            let mut rows: Vec<_> = model::store_cards(panel)
                .into_iter()
                .map(|(name, value)| format!("{name}: {value}"))
                .collect();
            if panel.store.is_some() {
                rows.push(model::store_blessings(panel));
            }
            rows
        }
        Tab::Badges => model::badge_rows(panel)
            .into_iter()
            .map(|row| {
                format!(
                    "{} — {}{}",
                    row.name,
                    if row.earned { "Earned" } else { "Locked" },
                    if !row.earned || !panel.badge_visibility_known {
                        ""
                    } else if panel.server_hidden_badges.contains(&row.id) {
                        "; hidden publicly"
                    } else {
                        "; public"
                    }
                )
            })
            .collect(),
    }
}
pub(super) fn gallery_entries(
    tab: Tab,
    panel: &CyclopediaCharacterPanel,
) -> Vec<&oteryn_client_runtime::cyclopedia_character::gallery::Entry> {
    if !matches!(
        tab,
        Tab::Familiars | Tab::Character(CharacterTab::Appearances)
    ) {
        return Vec::new();
    }
    panel
        .gallery
        .rows()
        .into_iter()
        .filter(|entry| {
            tab != Tab::Familiars
                || entry.kind
                    == oteryn_client_runtime::cyclopedia_character::gallery::Kind::Familiar
        })
        .collect()
}

#[test]
fn overview_localizes_saved_vitals_and_profession_without_changing_server_data() {
    use oteryn_client_runtime::cyclopedia_character::GeneralStats;
    use oteryn_client_ui::localization::{Language, with_language};
    let panel = CyclopediaCharacterPanel {
        tab: CharacterTab::GeneralStats,
        vocation_id: Some(6),
        general: Some(GeneralStats {
            level: 5,
            experience: 1126,
            magic_level: 0,
            skills: [10; 7],
            stamina_minutes: 120,
            offline_training_minutes: 720,
            last_vitals: Some((120, 75)),
        }),
        ..Default::default()
    };
    let pl = with_language(Language::Pl, || project(Tab::General, &panel));
    for label in [
        "Profesja: Rycerz",
        "Zdrowie (ostatni zapis): 120",
        "Mana (ostatni zapis): 75",
    ] {
        assert!(pl.iter().any(|row| row == label), "{pl:?}");
    }
    let en = with_language(Language::En, || project(Tab::General, &panel));
    assert!(en.iter().any(|row| row == "Vocation: Knight"));
    assert!(en.iter().any(|row| row == "Mana (last saved): 75"));
}
