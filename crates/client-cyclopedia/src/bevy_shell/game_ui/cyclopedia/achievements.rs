//! The achievements of the character page and their order: OTClient's `achievementSort`.
use super::{
    AchievementSort, Control, CyclopediaCharacterPanel, Kind,
    widgets::{localized, sized_button},
};
use crate::bevy_shell::ui::Skins;
use crate::bevy_shell::ui::sheet;
use bevy::{prelude::*, ui::Checked};

/// The three orders of the reference; the server sends the rows ordered by their keys.
pub(super) fn sort_controls(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    control: Control,
    chosen: AchievementSort,
) {
    let row = commands
        .spawn((
            ChildOf(parent),
            sheet::styled(
                "cyclopedia.achievements.sort",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    for (sort, label) in [
        (
            AchievementSort::Name,
            localized("Alphabetically", "Alfabetycznie"),
        ),
        (AchievementSort::Grade, localized("By Grade", "Wg stopnia")),
        (
            AchievementSort::Earned,
            localized("By Unlock Date", "Wg daty zdobycia"),
        ),
    ] {
        let control = Control {
            kind: Kind::AchievementSort(sort),
            ..control
        };
        let button = sized_button(commands, skin, row, control, label, false, 140.);
        if sort == chosen {
            commands.entity(button).try_insert(Checked);
        }
    }
}

/// The totals and one text per achievement. With a completion filter only the shown page is here,
/// so the order holds within that page.
pub(super) fn lines(panel: &CyclopediaCharacterPanel, sort: AchievementSort) -> Vec<String> {
    let Some(page) = &panel.achievements.page else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if panel.achievement_completion.is_some()
        && let Some((_, name)) = &panel.achievement_profile
    {
        lines.push(name.clone());
    }
    lines.push(oteryn_client_ui::lfmt!(
        "{} points | {} earned",
        page.total_points,
        page.fact_count
    ));
    let confirmed = if panel.achievement_completion.is_none() && panel.achievements.catalog.ready {
        &panel.achievements.catalog.rows
    } else {
        &page.rows
    };
    let mut rows: Vec<_> = confirmed.iter().collect();
    rows.sort_by(|a, b| {
        match sort {
            AchievementSort::Name => std::cmp::Ordering::Equal,
            AchievementSort::Points => b.points.cmp(&a.points),
            AchievementSort::Grade => b.grade.cmp(&a.grade),
            AchievementSort::Earned => b.earned_at.cmp(&a.earned_at),
        }
        .then_with(|| a.name.cmp(&b.name))
    });
    lines.extend(rows.into_iter().map(|r| {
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
    lines
}
