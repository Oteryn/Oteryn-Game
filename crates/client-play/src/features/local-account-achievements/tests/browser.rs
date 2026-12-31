use super::*;
use oteryn_client_ui::account_achievements::{AchievementFilter, AchievementSort, catalog_rows};

#[test]
fn achievement_browser_filters_regular_secret_and_sorts_server_rows() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.achievements_initialize();
    crate::play::mailbox::lock(&link.mailbox)
        .achievements
        .catalog
        .enabled = true;
    link.achievements_request(Intent::Refresh);
    let attempt = outbox.take_test_account_read(&mut commands, 0)?;
    let row = |key: &str, points, secret| AccountAchievementRow {
        key: format!(
            "oteryn:achievement/{}",
            key.to_lowercase().replace(' ', "_")
        ),
        name: key.into(),
        description: "From server".into(),
        grade: 1,
        points,
        earned_at: i64::from(points),
        secret,
    };
    outbox.finish_test_account_read(
        attempt,
        &Response::Page(AccountAchievementsResult {
            page: 0,
            fact_count: 3,
            total_points: 16,
            has_more: false,
            rows: vec![
                row("Scout", 1, false),
                row("Explorer", 5, false),
                row("Hidden path", 10, true),
            ],
        }),
    )?;
    link.achievements_browse("", AchievementFilter::Regular, AchievementSort::Points);
    let p = link.achievements_panel();
    assert_eq!(
        catalog_rows(&p.catalog)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Explorer", "Scout"]
    );
    link.achievements_browse(" PATH ", AchievementFilter::Secret, AchievementSort::Earned);
    let p = link.achievements_panel();
    assert_eq!(
        catalog_rows(&p.catalog)
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Hidden path"]
    );
    assert_eq!(p.catalog.points, 16);
    assert_eq!(p.catalog.rows.len(), 3);
    assert!(
        commands.try_recv().is_err() && !outbox.test_account_read_pending(),
        "local options do not synthesize account progress"
    );
    Ok(())
}

fn paged(page: u32, count: u32) -> Response {
    let first = page * 64;
    Response::Page(AccountAchievementsResult {
        page,
        fact_count: count,
        total_points: count,
        has_more: first + 64 < count,
        rows: (first..count.min(first + 64))
            .map(|i| AccountAchievementRow {
                key: format!("oteryn:achievement/a{i:03}"),
                name: format!("Award {i:03}"),
                description: "From server".into(),
                grade: 1,
                points: 1,
                earned_at: 1,
                secret: false,
            })
            .collect(),
    })
}

fn collect(link: &PlayLink) {
    crate::play::feature_local_account_achievements::view::tick(
        &mut crate::play::mailbox::lock(&link.mailbox),
        &link.commands,
    );
}

/// A refresh that fails keeps the full list on the screen, and the buttons still turn its pages.
#[test]
fn the_pages_of_a_full_list_turn_after_a_failed_refresh() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.achievements_initialize();
    let form = crate::play::feature_local_account_achievements::view::form(&link);
    let press = |button: usize| {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.achievements.open = true;
        (form.submit)(&mut mailbox, &link.commands, button, vec![String::new(); 3]);
    };
    let text = || (form.snapshot)(&crate::play::mailbox::lock(&link.mailbox)).3;
    press(0);
    let first = outbox.take_test_account_read(&mut commands, 0)?;
    outbox.finish_test_account_read(first, &paged(0, 65))?;
    collect(&link);
    let second = outbox.take_test_account_read(&mut commands, 1)?;
    outbox.finish_test_account_read(second, &paged(1, 65))?;
    assert!(link.achievements_panel().catalog.ready);
    press(0);
    let refresh = outbox.take_test_account_read(&mut commands, 0)?;
    outbox.finish_test_account_read(refresh, &Response::Refused)?;
    assert!(text().contains("Page 1"));
    press(2);
    assert!(text().contains("Page 2"), "{}", text());
    assert!(text().contains("Award 064"));
    press(1);
    assert!(text().contains("Page 1"));
    assert!(!outbox.test_account_read_pending());
    Ok(())
}

/// A list that changed while it was read shows one page of the server, and Next asks for more.
#[test]
fn a_list_that_changed_while_it_was_read_is_paged_by_the_server() -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.achievements_initialize();
    let form = crate::play::feature_local_account_achievements::view::form(&link);
    let press = |button: usize| {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.achievements.open = true;
        (form.submit)(&mut mailbox, &link.commands, button, vec![String::new(); 3]);
    };
    press(0);
    let first = outbox.take_test_account_read(&mut commands, 0)?;
    outbox.finish_test_account_read(first, &paged(0, 130))?;
    collect(&link);
    let second = outbox.take_test_account_read(&mut commands, 1)?;
    outbox.finish_test_account_read(second, &paged(1, 131))?;
    assert!(!link.achievements_panel().catalog.ready);
    press(2);
    let third = outbox.take_test_account_read(&mut commands, 2)?;
    outbox.finish_test_account_read(third, &paged(2, 131))?;
    assert_eq!(
        link.achievements_panel().page.map(|page| page.page),
        Some(2)
    );
    Ok(())
}
