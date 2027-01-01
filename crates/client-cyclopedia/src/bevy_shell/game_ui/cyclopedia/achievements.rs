//! The achievements of the character page and their order: OTClient's `achievementSort`.
use super::{
    AchievementSort, Control, CyclopediaCharacterPanel, Intent, Kind,
    draw::{Draw, grey, label_ink, value_ink},
    widgets::{localized, sized_button},
};
use crate::{
    bevy_shell::{
        game_ui::parts::{LocalPicture, exact},
        ui::{Skins, sheet},
    },
    play::PlayLink,
};
use bevy::{prelude::*, ui::Checked};
use oteryn_client_runtime::{
    account_achievements::AccountAchievementRow, cyclopedia_character::achievements::Completion,
};
use std::collections::BTreeMap;

const STAR: LocalPicture = LocalPicture::whole("images/icon-star-active.png", 9, 10);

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
            sheet::named("cyclopedia.achievements.sort"),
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

/// The rows of one page of the list, as the server sends them.
const PAGE: usize = 64;

/// Every achievement of the chosen filter, read page by page for an order that the server does
/// not know.
pub(super) struct Collected {
    completion: Completion,
    target: Option<[u8; 16]>,
    /// The points and the number of earned achievements; other ones mean another list.
    totals: (u32, u32),
    pages: BTreeMap<u32, Vec<AccountAchievementRow>>,
    last: Option<u32>,
    asked: Option<u32>,
    /// The page of the ordered list that is open.
    pub open: usize,
}
impl Collected {
    fn of(panel: &CyclopediaCharacterPanel) -> Option<Self> {
        let page = panel.achievements.page.as_ref()?;
        Some(Self {
            completion: panel.achievement_completion?,
            target: panel.target,
            totals: (page.total_points, page.fact_count),
            pages: BTreeMap::new(),
            last: None,
            asked: None,
            open: 0,
        })
    }
    fn complete(&self) -> bool {
        self.last.is_some_and(|last| self.missing() > last)
    }
    fn missing(&self) -> u32 {
        (0..)
            .find(|page| !self.pages.contains_key(page))
            .unwrap_or(0)
    }
}

/// Keeps the shown page and asks for the next one until the whole list is here. Returns whether
/// there is more to show.
pub(super) fn collect(
    collected: &mut Option<Collected>,
    link: &PlayLink,
    panel: &CyclopediaCharacterPanel,
) -> bool {
    let Some(fresh) = Collected::of(panel) else {
        return false;
    };
    // The player's own question goes first.
    if link.cyclopedia_request_waiting()
        || panel.feedback.is_some()
        || panel.achievements.error.is_some()
    {
        return false;
    }
    let same = |old: &Collected| {
        (old.completion, old.target, old.totals) == (fresh.completion, fresh.target, fresh.totals)
    };
    if !collected.as_ref().is_some_and(same) {
        *collected = Some(fresh);
    }
    let (Some(list), Some(page)) = (collected, &panel.achievements.page) else {
        return false;
    };
    let new = list.pages.get(&page.page) != Some(&page.rows);
    if new {
        list.pages.insert(page.page, page.rows.clone());
        if !page.has_more {
            list.last = Some(page.page);
        }
    }
    let missing = list.missing();
    if !list.complete()
        && list.asked != Some(missing)
        && let Ok(wanted) = u8::try_from(missing)
    {
        list.asked = Some(missing);
        let intent = Intent::AchievementPage {
            completion: list.completion,
            page: wanted,
        };
        link.cyclopedia_page_request(intent, panel);
    }
    new
}

/// What the page lists: the rows in the chosen order, and whether they are the whole list.
pub(super) struct Listed<'a> {
    rows: Vec<&'a AccountAchievementRow>,
    whole: bool,
    /// The open page of a list that the client orders, and the number of its pages.
    pub pages: Option<(usize, usize)>,
}

pub(super) fn listed<'a>(
    panel: &'a CyclopediaCharacterPanel,
    sort: AchievementSort,
    collected: Option<&'a Collected>,
) -> Option<Listed<'a>> {
    let page = panel.achievements.page.as_ref()?;
    let catalog = &panel.achievements.catalog;
    let collected = collected.filter(|list| {
        sort != AchievementSort::Name && panel.achievement_completion == Some(list.completion)
    });
    let (mut rows, whole): (Vec<_>, bool) = if let Some(list) = collected {
        (list.pages.values().flatten().collect(), list.complete())
    } else if panel.achievement_completion.is_none() && catalog.ready {
        (catalog.rows.iter().collect(), true)
    } else {
        (page.rows.iter().collect(), page.page == 0 && !page.has_more)
    };
    rows.sort_by(|a, b| {
        match sort {
            AchievementSort::Name => std::cmp::Ordering::Equal,
            AchievementSort::Points => b.points.cmp(&a.points),
            AchievementSort::Grade => b.grade.cmp(&a.grade),
            AchievementSort::Earned => b.earned_at.cmp(&a.earned_at),
        }
        .then_with(|| a.name.cmp(&b.name))
    });
    let pages = collected.map(|list| {
        let pages = rows.len().div_ceil(PAGE).max(1);
        (list.open.min(pages - 1), pages)
    });
    Some(Listed { rows, whole, pages })
}

/// The points, and for a whole list the earned achievements by grade and by secrecy.
fn totals(panel: &CyclopediaCharacterPanel, listed: &Listed) -> Vec<String> {
    let mut lines = Vec::new();
    if panel.achievement_completion.is_some()
        && let Some((_, name)) = &panel.achievement_profile
    {
        lines.push(name.clone());
    }
    if let Some(page) = &panel.achievements.page {
        lines.push(oteryn_client_ui::lfmt!(
            "{} points | {} earned",
            page.total_points,
            page.fact_count
        ));
    }
    if !listed.whole || panel.achievement_completion == Some(Completion::Incomplete) {
        return lines;
    }
    let earned = |row: &&&AccountAchievementRow| row.earned_at != 0;
    let grade = localized("Grade", "Stopień");
    let grades: Vec<_> = (1..=4)
        .map(|wanted| {
            let rows = listed.rows.iter().filter(|row| row.grade == wanted);
            format!("{grade} {wanted}: {}", rows.filter(earned).count())
        })
        .collect();
    lines.push(grades.join(" | "));
    let kinds = [
        (localized("Regular", "Zwykłe"), false),
        (localized("Secret", "Sekretne"), true),
    ]
    .map(|(label, secret)| {
        let all = || listed.rows.iter().filter(|row| row.secret == secret);
        let got = all().filter(earned).count();
        if panel.achievement_completion == Some(Completion::All) {
            format!("{label}: {got} / {}", all().count())
        } else {
            format!("{label}: {got}")
        }
    });
    lines.push(kinds.join(" | "));
    lines
}

/// The totals, and a box for each achievement with its grade as stars.
pub(super) fn boxes(
    draw: &mut Draw,
    parent: Entity,
    panel: &CyclopediaCharacterPanel,
    listed: Listed,
) {
    for line in totals(panel, &listed) {
        draw.cell(parent, line, percent(100.), value_ink());
    }
    let from = listed.pages.map_or(0, |(open, _)| open * PAGE);
    let shown = listed.pages.map_or(usize::MAX, |_| PAGE);
    for row in listed.rows.into_iter().skip(from).take(shown) {
        let frame = draw.node(parent, sheet::named("cyclopedia.achievement"));
        draw.commands
            .entity(frame)
            .try_insert(oteryn_client_ui_bevy::frame(
                draw.skins.inset.clone(),
                [1.; 4],
            ));
        let head = draw.node(frame, sheet::named("cyclopedia.achievement.head"));
        let title = draw.text(head, row.name.as_str(), grey(247));
        draw.commands
            .entity(title)
            .try_insert(Name::new("cyclopedia.achievement.name"));
        let stars = draw.node(head, sheet::named("cyclopedia.achievement.stars"));
        for _ in 0..row.grade.min(4) {
            exact(draw.commands, draw.skins, stars, STAR);
        }
        draw.cell(frame, row.description.as_str(), percent(100.), value_ink());
        let facts = if panel.achievement_completion.is_some() && row.earned_at == 0 {
            oteryn_client_ui::lfmt!(
                "Grade {} | {} points | Not completed",
                row.grade,
                row.points
            )
        } else {
            oteryn_client_ui::lfmt!(
                "Grade {} | {} points | Earned: {}",
                row.grade,
                row.points,
                oteryn_client_ui::house::format_ownership_date(row.earned_at)
            )
        };
        draw.cell(frame, facts, percent(100.), label_ink());
    }
}
