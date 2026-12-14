use super::{CharacterTab, CyclopediaCharacterPanel, Tab};
use oteryn_client_ui::cyclopedia_character as model;
pub(super) fn project(tab: Tab, panel: &CyclopediaCharacterPanel) -> Vec<String> {
    match tab {
        // The shared character titles form projects its own rows.
        Tab::Titles => Vec::new(),
        Tab::General | Tab::Character(CharacterTab::GeneralStats) => model::overview_cards(panel)
            .into_iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect(),
        Tab::Character(CharacterTab::Offence | CharacterTab::Defence | CharacterTab::Misc) => {
            let mut rows: Vec<_> = model::combat_rows(panel)
                .into_iter()
                .map(|r| format!("{}: {} ({})", r.label, r.value, r.source))
                .collect();
            rows.extend(
                model::misc_cards(panel)
                    .into_iter()
                    .map(|(name, value)| format!("{name}: {value}")),
            );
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
