use super::CyclopediaCharacterPanel;
#[must_use]
pub fn panel_text(p: &CyclopediaCharacterPanel) -> String {
    let state = p
        .result
        .as_deref()
        .unwrap_or(tr!("No server character view yet"));
    let heading = lfmt!(
        "Cyclopedia character — {:?}, offset {}, limit {}",
        p.tab,
        p.offset,
        p.limit
    );
    match p.feedback {
        Some(f) => format!("{heading}\r\n{state}\r\n{f}"),
        None => format!("{heading}\r\n{state}"),
    }
}

/// Filter only the confirmed history page; the wire pagination remains unchanged.
pub fn history_rows(p: &CyclopediaCharacterPanel) -> Vec<&super::HistoryRow> {
    if p.history_tab != Some(p.tab) {
        return Vec::new();
    }
    p.history
        .iter()
        .filter(|row| {
            row.status.is_none() || p.kill_filter.is_none() || row.status == p.kill_filter
        })
        .collect()
}

pub fn overview_cards(p: &CyclopediaCharacterPanel) -> Vec<(&'static str, String)> {
    let Some(stats) = p.general.filter(|_| {
        p.tab == oteryn_client_runtime::cyclopedia_character::CharacterTab::GeneralStats
    }) else {
        return Vec::new();
    };
    let mut cards = general_cards(stats);
    if let Some(title) = p
        .vocation_id
        .and_then(crate::cyclopedia_character_vocation::vocation_title)
    {
        cards.push(("Vocation", title.into()));
    }
    if let Some(speed) = p.movement_speed {
        cards.push((tr!("Speed"), speed.current.to_string()));
        cards.push((tr!("Base speed"), speed.base.to_string()));
    }
    cards
}
fn general_cards(
    stats: oteryn_client_runtime::cyclopedia_character::GeneralStats,
) -> Vec<(&'static str, String)> {
    let mut cards = vec![
        (tr!("Level"), stats.level.to_string()),
        (tr!("Experience"), stats.experience.to_string()),
        (tr!("Magic level"), stats.magic_level.to_string()),
        (
            tr!("Health (last saved)"),
            stats
                .last_vitals
                .map_or_else(|| tr!("Unavailable").into(), |(v, _)| v.to_string()),
        ),
        (
            tr!("Mana (last saved)"),
            stats
                .last_vitals
                .map_or_else(|| tr!("Unavailable").into(), |(_, v)| v.to_string()),
        ),
    ];
    for (label, level) in [
        tr!("Fist"),
        tr!("Club"),
        tr!("Sword"),
        tr!("Axe"),
        tr!("Distance"),
        tr!("Shielding"),
        tr!("Fishing"),
    ]
    .into_iter()
    .zip(stats.skills)
    {
        cards.push((label, level.to_string()));
    }
    cards.push((
        tr!("Stamina"),
        format!(
            "{}:{:02}",
            stats.stamina_minutes / 60,
            stats.stamina_minutes % 60
        ),
    ));
    cards.push((
        tr!("Offline training"),
        format!(
            "{}:{:02}",
            stats.offline_training_minutes / 60,
            stats.offline_training_minutes % 60
        ),
    ));
    cards
}
/// Native owners cap stamina at 2520 minutes and the offline training pool at 43200 seconds.
pub fn overview_bars(p: &CyclopediaCharacterPanel) -> Option<[(u16, u16); 2]> {
    let stats = p.general?;
    Some([
        (stats.stamina_minutes.min(2520), 2520),
        (stats.offline_training_minutes.min(720), 720),
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CombatRow {
    pub key: oteryn_client_runtime::cyclopedia_character::combat::CombatStat,
    pub label: String,
    pub value: String,
    pub source: &'static str,
}
fn stat_label(name: &str) -> String {
    let mut label = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            label.push(' ');
        }
        label.push(c);
    }
    label
}
fn stat_value(
    key: oteryn_client_runtime::cyclopedia_character::combat::CombatStat,
    value: Option<i64>,
) -> String {
    use oteryn_client_runtime::cyclopedia_character::combat::CombatStatUnit;
    let Some(v) = value else {
        return tr!("Unavailable").into();
    };
    match key.unit() {
        CombatStatUnit::PartsPerMillion => format!(
            "{}{}.{:04}%",
            if v < 0 { "-" } else { "" },
            v.unsigned_abs() / 10_000,
            v.unsigned_abs() % 10_000
        ),
        CombatStatUnit::Seconds => format!("{v} seconds"),
        _ => v.to_string(),
    }
}
pub fn combat_rows(p: &CyclopediaCharacterPanel) -> Vec<CombatRow> {
    use oteryn_client_runtime::cyclopedia_character::combat::CombatStat;
    let Some(stats) = p.combat.as_ref().filter(|s| s.tab() == p.tab) else {
        return Vec::new();
    };
    CombatStat::for_tab(p.tab)
        .iter()
        .map(|&key| {
            let name = format!("{key:?}");
            let source = if name.contains("Equipment") {
                tr!("Equipment")
            } else if name.contains("Imbuement") {
                tr!("Imbuement")
            } else if name.contains("Wheel") {
                tr!("Wheel")
            } else if name.contains("Concoction") {
                tr!("Consumable")
            } else if name.contains("FightMode") {
                "Combat stance"
            } else if name == "FlatDamageHealing" {
                tr!("Level")
            } else if name.starts_with("PerfectShot") || name == "Cleave" || name == "AttackElement"
            {
                tr!("Equipment")
            } else if name.starts_with("Converted") {
                "Conversion"
            } else if name.contains("Skill") {
                tr!("Skill")
            } else if name.contains("Base") {
                tr!("Base")
            } else {
                tr!("Combined")
            };
            CombatRow {
                key,
                label: stat_label(&name),
                value: stat_value(key, stats.get(key)),
                source,
            }
        })
        .collect()
}
pub fn combat_detail(
    p: &CyclopediaCharacterPanel,
    key: oteryn_client_runtime::cyclopedia_character::combat::CombatStat,
) -> String {
    let Some(stats) = p.combat.as_ref().filter(|s| s.tab() == p.tab) else {
        return tr!("No confirmed statistics").into();
    };
    let name = format!("{key:?}");
    let contribution_family = [
        tr!("Equipment"),
        tr!("Imbuement"),
        tr!("Wheel"),
        tr!("Concoction"),
        tr!("Base"),
        tr!("Amplification"),
        tr!("Skill"),
    ]
    .iter()
    .find_map(|suffix| name.strip_suffix(suffix))
    .unwrap_or(&name);
    let family = if name.starts_with("Attack") {
        "Attack"
    } else if name.starts_with("PerfectShot") {
        "PerfectShot"
    } else if name.starts_with("Accuracy") {
        "Accuracy"
    } else if name.starts_with("Converted") {
        "Converted"
    } else {
        contribution_family
    };
    let mut out = format!(
        "Observed at: {} (server Unix ms)\r\nCharacter revision: {} | Equipment revision: {}\r\n",
        stats.observed_at_unix_ms, stats.character_revision, stats.equipment_revision
    );
    if name.starts_with("Absorb") {
        out.push_str(tr!(
            "Positive resistance reduces incoming damage; negative resistance increases it.\r\n"
        ));
    }
    for row in combat_rows(p)
        .into_iter()
        .filter(|r| format!("{:?}", r.key).starts_with(family) || (family=="Attack" && r.key==oteryn_client_runtime::cyclopedia_character::combat::CombatStat::FlatDamageHealing))
    {
        out.push_str(&format!(
            "{}: {} — {}\r\n",
            row.label, row.value, row.source
        ));
    }
    out
}

pub fn store_cards(p: &CyclopediaCharacterPanel) -> Vec<(&'static str, String)> {
    let Some(store) = p.store.as_ref().filter(|_| {
        p.tab == oteryn_client_runtime::cyclopedia_character::CharacterTab::StoreSummary
    }) else {
        return Vec::new();
    };
    let mut cards = vec![
        (
            tr!("Permanent prey slots"),
            store.permanent_prey_slots.to_string(),
        ),
        (tr!("Prey wildcards"), store.prey_wildcards.to_string()),
        (tr!("Hirelings"), store.hirelings.to_string()),
        (tr!("Blessings"), store.blessings.len().to_string()),
    ];
    if let Some(count) = store.purchased_furniture {
        cards.push((tr!("Purchased house items"), count.to_string()));
    }
    cards
}
pub fn store_blessings(p: &CyclopediaCharacterPanel) -> String {
    p.store
        .as_ref()
        .map_or_else(String::new, |s| s.blessings.join("\r\n"))
}

pub fn misc_cards(p: &CyclopediaCharacterPanel) -> Vec<(&'static str, String)> {
    let Some(stats) = p
        .misc_general
        .filter(|_| p.tab == oteryn_client_runtime::cyclopedia_character::CharacterTab::Misc)
    else {
        return Vec::new();
    };
    general_cards(stats)
        .into_iter()
        .enumerate()
        .filter_map(|(i, card)| (i == 2 || i >= 5).then_some(card))
        .collect()
}
pub fn misc_bars(p: &CyclopediaCharacterPanel) -> Option<[(u16, u16); 2]> {
    let stats = p
        .misc_general
        .filter(|_| p.tab == oteryn_client_runtime::cyclopedia_character::CharacterTab::Misc)?;
    Some([
        (stats.stamina_minutes.min(2520), 2520),
        (stats.offline_training_minutes.min(720), 720),
    ])
}

/// Full catalogue only after the server has confirmed the account's earned badges.
pub fn badge_rows(p: &CyclopediaCharacterPanel) -> Vec<super::BadgeRow> {
    let Some(earned) = &p.badges else {
        return Vec::new();
    };
    use super::BadgeFilter;
    oteryn_client_runtime::cyclopedia_character::Badge::ALL
        .into_iter()
        .map(|badge| super::BadgeRow {
            id: badge.id(),
            name: badge.name(),
            earned: earned.contains(&badge.id()),
            hidden: p.hidden_badges.contains(&badge.id()),
        })
        .filter(|row| match p.badge_filter {
            BadgeFilter::All => true,
            BadgeFilter::Earned => row.earned,
            BadgeFilter::Locked => !row.earned,
            BadgeFilter::Hidden => row.hidden,
            BadgeFilter::Public => {
                p.badge_visibility_known && row.earned && !p.server_hidden_badges.contains(&row.id)
            }
            BadgeFilter::HiddenPublic => {
                p.badge_visibility_known && p.server_hidden_badges.contains(&row.id)
            }
        })
        .collect()
}
pub fn badge_text(p: &CyclopediaCharacterPanel) -> String {
    let mut text = String::from(tr!("Badges — local display preferences\r\n"));
    if p.badge_visibility_known {
        text.push_str("Server-confirmed public visibility\r\n");
    } else {
        text.push_str("Public visibility unavailable\r\n");
    }
    for row in badge_rows(p) {
        text.push_str(&format!(
            "#{} {} — {}{}{}\r\n",
            row.id,
            row.name,
            if row.earned { "earned" } else { "locked" },
            if row.hidden {
                tr!("; hidden locally")
            } else {
                ""
            },
            if p.badge_visibility_known && p.server_hidden_badges.contains(&row.id) {
                "; hidden publicly"
            } else {
                ""
            }
        ));
    }
    text
}

/// Dedicated blessings window body, independent of the selected Cyclopedia target.
pub fn blessings_text(p: &CyclopediaCharacterPanel) -> String {
    p.blessings.text()
}
