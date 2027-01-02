use super::{
    input::submit_intent,
    protocol::{AccountRead, submit},
};
use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_runtime::account_achievements::{
    ACCOUNT_ACHIEVEMENTS_PAGE_ROWS, AccountAchievementRow, AchievementCompletion,
};
use oteryn_client_ui::account_achievements::AchievementsPanel;
impl PlayLink {
    #[must_use]
    pub fn achievements_panel(&self) -> AchievementsPanel {
        lock(&self.mailbox).achievements.clone()
    }
    /// The completion list the server was asked for, and the rows of the shown page.
    #[cfg(bevy_shell)]
    pub fn achievement_rows(
        &self,
    ) -> (Option<AchievementCompletion>, Vec<AccountAchievementRow>) {
        let panel = &lock(&self.mailbox).achievements;
        let rows = page_rows(panel).into_iter().cloned().collect();
        (panel.completion, rows)
    }
}

fn shown_rows(
    panel: &AchievementsPanel,
) -> Vec<&AccountAchievementRow> {
    if panel.catalog.ready {
        oteryn_client_ui::account_achievements::catalog_rows(&panel.catalog)
    } else {
        panel
            .page
            .as_ref()
            .map_or_else(Vec::new, |page| page.rows.iter().collect())
    }
}

/// The rows of the shown page.
fn page_rows(panel: &AchievementsPanel) -> Vec<&AccountAchievementRow> {
    let skip = if panel.catalog.ready {
        panel
            .catalog
            .page
            .saturating_mul(ACCOUNT_ACHIEVEMENTS_PAGE_ROWS)
    } else {
        0
    };
    shown_rows(panel)
        .into_iter()
        .skip(skip)
        .take(ACCOUNT_ACHIEVEMENTS_PAGE_ROWS)
        .collect()
}

fn achievements_text(panel: &AchievementsPanel) -> String {
    let matching = shown_rows(panel).len();
    let ready = panel.catalog.ready;
    let status = if !panel.selected {
        tr!("Feature unavailable in this session")
    } else if panel.catalog.collecting {
        tr!("Loading the complete account list")
    } else if panel.pending.is_some() {
        tr!("Loading…")
    } else {
        panel.error.unwrap_or("")
    };
    let (points, earned, page) = if ready {
        (
            panel.catalog.points,
            panel.catalog.earned_count,
            (panel.catalog.page as u64).saturating_add(1),
        )
    } else {
        panel.page.as_ref().map_or((0, 0, 1), |page| {
            (page.total_points, page.fact_count, u64::from(page.page) + 1)
        })
    };
    let scope = if ready {
        tr!("matching")
    } else {
        tr!("shown; load all to filter")
    };
    let mut text = lfmt!(
        "{points} points · {earned} earned · {matching} {scope} · Page {page}\n{status}\n",
        points = points,
        earned = earned,
        matching = matching,
        scope = scope,
        page = page,
        status = status,
    );
    if let Some(mode) = panel.completion {
        let label = match mode {
            AchievementCompletion::Completed => tr!("Show completed"),
            AchievementCompletion::Incomplete => tr!("Hide completed achievements"),
        };
        text.push_str(label);
        text.push('\n');
    }
    for row in page_rows(panel) {
        let secret = if row.secret {
            tr!(" — Secret achievement")
        } else {
            ""
        };
        text.push_str(&lfmt!(
            "{} — Grade {} — {} points{}\n  {}\n",
            row.name,
            row.grade,
            row.points,
            secret,
            row.description
        ));
    }
    text
}

/// Account achievements for the shared frontend; search, filter and sort apply once loaded.
pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use oteryn_client_ui::account_achievements::{AchievementFilter, AchievementSort, Intent};
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Account achievements — Ctrl+Shift+A"),
        labels: &[
            "Search",
            "Filter: 0 all, 1 regular, 2 secret",
            "Sort: 0 name, 1 points, 2 grade, 3 earned",
        ],
        buttons: if lock(&link.mailbox).achievements.completion.is_some() {
            &[
                "Load all",
                "Previous",
                "Next",
                "Apply achievement filters",
                "Show completed",
                "Hide completed achievements",
            ]
        } else {
            &["Load all", "Previous", "Next", "Apply achievement filters"]
        },
        snapshot: |mailbox| {
            let panel = &mailbox.achievements;
            let filter = match panel.catalog.filter {
                AchievementFilter::All => "0",
                AchievementFilter::Regular => "1",
                AchievementFilter::Secret => "2",
            };
            let sort = match panel.catalog.sort {
                AchievementSort::Name => "0",
                AchievementSort::Points => "1",
                AchievementSort::Grade => "2",
                AchievementSort::Earned => "3",
            };
            (
                panel.open,
                panel.pending.is_some(),
                vec![
                    panel.catalog.search.clone(),
                    filter.to_owned(),
                    sort.to_owned(),
                ],
                achievements_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.achievements.open = value,
        submit: |mailbox, commands, action, values| {
            use crate::play::feature_0115_mail::view::form::field;
            let panel = &mut mailbox.achievements;
            if panel.catalog.ready {
                let filter = match field(&values, 1) {
                    "1" => AchievementFilter::Regular,
                    "2" => AchievementFilter::Secret,
                    _ => AchievementFilter::All,
                };
                let sort = match field(&values, 2) {
                    "1" => AchievementSort::Points,
                    "2" => AchievementSort::Grade,
                    "3" => AchievementSort::Earned,
                    _ => AchievementSort::Name,
                };
                panel.catalog.set_options(field(&values, 0), filter, sort);
            }
            let matching = shown_rows(panel).len();
            let intent = match action {
                0 => {
                    panel.catalog.enabled = true;
                    Some(Intent::Refresh)
                }
                4 => Some(Intent::Completion(AchievementCompletion::Completed)),
                5 => Some(Intent::Completion(AchievementCompletion::Incomplete)),
                // The buttons turn the pages of the list on the screen: the full one, or the one
                // page of the server while there is none.
                1 if !panel.catalog.ready && !panel.catalog.enabled => Some(Intent::Previous),
                2 if !panel.catalog.ready && !panel.catalog.enabled => Some(Intent::Next),
                1 => {
                    panel.catalog.page = panel.catalog.page.saturating_sub(1);
                    None
                }
                2 if panel.catalog.ready && panel
                    .catalog
                    .page
                    .saturating_add(1)
                    .saturating_mul(ACCOUNT_ACHIEVEMENTS_PAGE_ROWS)
                    < matching =>
                {
                    panel.catalog.page += 1;
                    None
                }
                _ => None,
            };
            if let Some(intent) = intent {
                submit_intent(mailbox, commands, intent);
            }
        },
    }
}

/// The page buttons without a page behind them, once a page tells where the list ends.
pub(in crate::play) fn idle(mailbox: &crate::play::mailbox::Mailbox) -> Vec<usize> {
    let panel = &mailbox.achievements;
    let (previous, next) = if panel.catalog.ready {
        let shown = panel
            .catalog
            .page
            .saturating_add(1)
            .saturating_mul(ACCOUNT_ACHIEVEMENTS_PAGE_ROWS);
        (panel.catalog.page > 0, shown < shown_rows(panel).len())
    } else if panel.page.is_none() {
        return Vec::new();
    } else {
        // The buttons ask for nothing while the whole list is collected.
        let single = !panel.catalog.enabled;
        (single && panel.has_previous(), single && panel.has_next())
    };
    crate::play::feature_0115_mail::view::form::idle_pages(previous, next)
}

/// Resume collecting when the window opens with a partial list.
pub(in crate::play) fn tick(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
) {
    submit(mailbox, commands, AccountRead::Collect);
}
