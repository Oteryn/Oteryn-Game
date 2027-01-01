use super::{CharacterTab, CyclopediaCharacterPanel, Tab};
use oteryn_client_ui::cyclopedia_character as model;

fn overview_line((name, value): (&'static str, String)) -> String {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() != Language::Pl {
        return format!("{name}: {value}");
    }
    // The model supplies translated card labels, except for the raw vocation title.
    if name == "Vocation" {
        let title = match value.as_str() {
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
        };
        return format!("Profesja: {title}");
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
    format!("{label}: {value}")
}

fn combat_line(row: model::CombatRow) -> String {
    use oteryn_client_runtime::cyclopedia_character::combat::CombatStat::*;
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return format!("{}: {} ({})", row.label, row.value, row.source);
    }
    // Use the protocol key, never the translated display text, to distinguish contributions.
    let (label, source) = match row.key {
        CriticalChance => ("Szansa na trafienie krytyczne", "łącznie"),
        CriticalChanceBase => ("Szansa na trafienie krytyczne", "podstawa"),
        CriticalChanceEquipment => ("Szansa na trafienie krytyczne", "ekwipunek"),
        CriticalChanceImbuement => ("Szansa na trafienie krytyczne", "nasycenie"),
        CriticalChanceWheel => ("Szansa na trafienie krytyczne", "Koło Przeznaczenia"),
        CriticalChanceConcoction => ("Szansa na trafienie krytyczne", "mikstura"),
        CriticalDamage => ("Obrażenia krytyczne", "łącznie"),
        CriticalDamageBase => ("Obrażenia krytyczne", "podstawa"),
        CriticalDamageEquipment => ("Obrażenia krytyczne", "ekwipunek"),
        CriticalDamageImbuement => ("Obrażenia krytyczne", "nasycenie"),
        CriticalDamageWheel => ("Obrażenia krytyczne", "Koło Przeznaczenia"),
        LifeLeech => ("Kradzież życia", "łącznie"),
        LifeLeechEquipment => ("Kradzież życia", "ekwipunek"),
        LifeLeechImbuement => ("Kradzież życia", "nasycenie"),
        LifeLeechWheel => ("Kradzież życia", "Koło Przeznaczenia"),
        ManaLeech => ("Kradzież many", "łącznie"),
        ManaLeechEquipment => ("Kradzież many", "ekwipunek"),
        ManaLeechImbuement => ("Kradzież many", "nasycenie"),
        ManaLeechWheel => ("Kradzież many", "Koło Przeznaczenia"),
        Onslaught => ("Natarcie", "łącznie"),
        OnslaughtEquipment => ("Natarcie", "ekwipunek"),
        OnslaughtAmplification => ("Natarcie", "wzmocnienie"),
        Cleave => ("Rozcięcie", "ekwipunek"),
        PerfectShot1 => ("Perfekcyjny strzał z 1 pola", "ekwipunek"),
        PerfectShot2 => ("Perfekcyjny strzał z 2 pól", "ekwipunek"),
        PerfectShot3 => ("Perfekcyjny strzał z 3 pól", "ekwipunek"),
        PerfectShot4 => ("Perfekcyjny strzał z 4 pól", "ekwipunek"),
        PerfectShot5 => ("Perfekcyjny strzał z 5 pól", "ekwipunek"),
        PerfectShot6 => ("Perfekcyjny strzał z 6 pól", "ekwipunek"),
        PerfectShot7 => ("Perfekcyjny strzał z 7 pól", "ekwipunek"),
        FlatDamageHealing => ("Premia do obrażeń i leczenia", "poziom"),
        AttackTotal => ("Atak", "łącznie"),
        AttackEquipment => ("Atak", "ekwipunek"),
        AttackSkillId => ("Atak", "identyfikator umiejętności"),
        AttackSkill => ("Atak", "umiejętność"),
        AttackFightMode => ("Atak", "tryb walki"),
        AttackElement => ("Żywioł ataku", "ekwipunek"),
        ConvertedDamage => ("Obrażenia", "konwersja"),
        ConvertedElement => ("Żywioł", "konwersja"),
        Accuracy1 => ("Celność z 1 pola", "łącznie"),
        Accuracy2 => ("Celność z 2 pól", "łącznie"),
        Accuracy3 => ("Celność z 3 pól", "łącznie"),
        Accuracy4 => ("Celność z 4 pól", "łącznie"),
        Accuracy5 => ("Celność z 5 pól", "łącznie"),
        Accuracy6 => ("Celność z 6 pól", "łącznie"),
        Accuracy7 => ("Celność z 7 pól", "łącznie"),
        Dodge => ("Unik", "łącznie"),
        DodgeEquipment => ("Unik", "ekwipunek"),
        DodgeAmplification => ("Unik", "wzmocnienie"),
        DodgeWheel => ("Unik", "Koło Przeznaczenia"),
        MagicShieldCapacity => ("Pojemność magicznej tarczy", "łącznie"),
        MagicShieldCapacityFlat => ("Pojemność magicznej tarczy", "wartość stała"),
        MagicShieldCapacityBonus => ("Pojemność magicznej tarczy", "premia"),
        PhysicalReflection => ("Odbicie obrażeń fizycznych", "łącznie"),
        Armor => ("Pancerz", "łącznie"),
        Mantra => ("Mantra", "łącznie"),
        DefenceTotal => ("Obrona", "łącznie"),
        DefenceEquipment => ("Obrona", "ekwipunek"),
        DefenceSkillId => ("Obrona", "identyfikator umiejętności"),
        ShieldingSkill => ("Obrona tarczą", "umiejętność"),
        DefenceWheel => ("Obrona", "Koło Przeznaczenia"),
        Mitigation => ("Redukcja obrażeń", "łącznie"),
        MitigationEquipment => ("Redukcja obrażeń", "ekwipunek"),
        MitigationSkill => ("Redukcja obrażeń", "umiejętność"),
        MitigationWheel => ("Redukcja obrażeń", "Koło Przeznaczenia"),
        AbsorbPhysical => ("Odporność na obrażenia fizyczne", "łącznie"),
        AbsorbFire => ("Odporność na ogień", "łącznie"),
        AbsorbEarth => ("Odporność na ziemię", "łącznie"),
        AbsorbEnergy => ("Odporność na energię", "łącznie"),
        AbsorbIce => ("Odporność na lód", "łącznie"),
        AbsorbHoly => ("Odporność na świętość", "łącznie"),
        AbsorbDeath => ("Odporność na śmierć", "łącznie"),
        AbsorbDrown => ("Odporność na utonięcie", "łącznie"),
        AbsorbLifeDrain => ("Odporność na wysysanie życia", "łącznie"),
        AbsorbManaDrain => ("Odporność na wysysanie many", "łącznie"),
        AbsorbHealing => ("Odporność na leczenie", "łącznie"),
        Momentum => ("Impet", "łącznie"),
        MomentumEquipment => ("Impet", "ekwipunek"),
        MomentumAmplification => ("Impet", "wzmocnienie"),
        MomentumWheel => ("Impet", "Koło Przeznaczenia"),
        Transcendence => ("Transcendencja", "łącznie"),
        TranscendenceEquipment => ("Transcendencja", "ekwipunek"),
        TranscendenceAmplification => ("Transcendencja", "wzmocnienie"),
        Amplification => ("Wzmocnienie", "łącznie"),
        Blessings => ("Błogosławieństwa", "łącznie"),
        MaximumBlessings => ("Błogosławieństwa", "maksimum"),
        WealthDuplexSeconds => ("Podwójne bogactwo", "pozostały czas"),
        OtherConcoctions => ("Pozostałe mikstury", "łącznie"),
    };
    if let Some(seconds) = row.value.strip_suffix(" seconds") {
        return format!("{label}: {seconds} s ({source})");
    }
    format!("{label}: {} ({source})", row.value)
}

pub(super) fn project(tab: Tab, panel: &CyclopediaCharacterPanel) -> Vec<String> {
    match tab {
        // The shared character titles form projects its own rows.
        Tab::Titles => Vec::new(),
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => model::overview_cards(panel)
            .into_iter()
            .map(overview_line)
            .collect(),
        Tab::Character(CharacterTab::Offence | CharacterTab::Defence | CharacterTab::Misc) => {
            let mut rows: Vec<_> = model::combat_rows(panel)
                .into_iter()
                .map(combat_line)
                .collect();
            rows.extend(model::misc_cards(panel).into_iter().map(overview_line));
            if tab == Tab::Character(CharacterTab::Offence) && panel.augments.open {
                rows.push(model::augment_heading(panel));
                rows.extend(model::augment_rows(panel).into_iter().map(|row| row.detail));
            }
            rows
        }
        Tab::Character(CharacterTab::RecentDeaths | CharacterTab::RecentPvpKills) => {
            model::history_rows(panel)
                .into_iter()
                .map(|row| {
                    oteryn_client_ui::cyclopedia_death_details::history_label(row)
                        .replace('\t', " | ")
                })
                .collect()
        }
        Tab::KillCredits => panel
            .kill_credits
            .rows()
            .into_iter()
            .flatten()
            .map(oteryn_client_ui::cyclopedia_death_details::kill_credit_label)
            .collect(),
        Tab::Character(CharacterTab::Achievements) => {
            let Some(page) = &panel.achievements.page else {
                return Vec::new();
            };
            let mut rows = Vec::new();
            if panel.achievement_completion.is_some()
                && let Some((_, name)) = &panel.achievement_profile
            {
                rows.push(name.clone());
            }
            rows.push(oteryn_client_ui::lfmt!(
                "{} points | {} earned",
                page.total_points,
                page.fact_count
            ));
            let confirmed = if panel.achievement_completion.is_none()
                && panel.achievements.catalog.enabled
                && panel.achievements.catalog.ready
            {
                &panel.achievements.catalog.rows
            } else {
                &page.rows
            };
            rows.extend(confirmed.iter().map(|r| {
                if panel.achievement_completion.is_some() && r.earned_at == 0 {
                    return oteryn_client_ui::lfmt!(
                        "{} | Grade {} | {} points | Not completed\n{}",
                        r.name,
                        r.grade,
                        r.points,
                        r.description
                    );
                }
                oteryn_client_ui::lfmt!(
                    "{} | Grade {} | {} points | Earned: {}\n{}",
                    r.name,
                    r.grade,
                    r.points,
                    oteryn_client_ui::house::format_ownership_date(r.earned_at),
                    r.description
                )
            }));
            rows
        }
        Tab::Items => panel
            .items
            .rows()
            .into_iter()
            .map(|r| {
                format!(
                    "{} | Inventory: {} | Depot: {} | Stash: {} | Inbox: {}",
                    oteryn_client_ui::holdings_search::display_name(&panel.items, r),
                    r.quantities[0],
                    r.quantities[1],
                    r.quantities[2],
                    r.quantities[3]
                )
            })
            .collect(),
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
        Tab::Character(CharacterTab::Inspection) => {
            let mut rows = vec![model::profile_heading(panel)];
            rows.extend(
                model::profile_rows(panel)
                    .into_iter()
                    .map(|r| format!("{}\n{}", r.label, r.detail)),
            );
            if let Some(profile) = &panel.profile {
                if profile.equipment.is_empty() {
                    rows.push("No equipment shared in this profile".into());
                }
                let mut visible = profile
                    .badges
                    .iter()
                    .filter(|badge| !panel.hidden_badges.contains(&badge.id()))
                    .peekable();
                if visible.peek().is_none() {
                    rows.push("No visible earned badges in this profile".into());
                }
                for badge in visible {
                    rows.push(format!("Earned badge: {}", badge.name()));
                }
            }
            rows
        }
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

#[test]
fn combat_stats_translate_all_sources_and_preserve_units() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_runtime::cyclopedia_character::combat::{CombatStat, CombatStats};
    use oteryn_client_ui::localization::{Language, with_language};
    for (tab, key, value, expected) in [
        (
            CharacterTab::Offence,
            CombatStat::AttackFightMode,
            -3,
            "Atak: -3 (tryb walki)",
        ),
        (
            CharacterTab::Defence,
            CombatStat::MitigationWheel,
            2500,
            "Redukcja obrażeń: 0.2500% (Koło Przeznaczenia)",
        ),
        (
            CharacterTab::Misc,
            CombatStat::WealthDuplexSeconds,
            70,
            "Podwójne bogactwo: 70 s (pozostały czas)",
        ),
    ] {
        let mut combat = CombatStats::new(tab, 1, 1, 1).map_err(|_| "combat tab")?;
        combat.set(key, value).map_err(|_| "valid observation")?;
        let panel = CyclopediaCharacterPanel {
            tab,
            combat: Some(combat),
            ..Default::default()
        };
        let pl = with_language(Language::Pl, || project(Tab::Character(tab), &panel));
        assert!(pl.iter().any(|line| line == expected), "{pl:?}");
        assert_eq!(
            pl.iter().collect::<std::collections::BTreeSet<_>>().len(),
            CombatStat::for_tab(tab).len()
        );
        with_language(Language::En, || {
            let en = project(Tab::Character(tab), &panel);
            for (line, row) in en.iter().zip(model::combat_rows(&panel)) {
                assert_eq!(
                    line,
                    &format!("{}: {} ({})", row.label, row.value, row.source)
                );
            }
        });
    }
    Ok(())
}
