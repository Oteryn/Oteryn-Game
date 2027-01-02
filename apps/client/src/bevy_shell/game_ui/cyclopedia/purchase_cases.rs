//! The store summary shows what other answers of the server told about purchases.
use super::*;
use oteryn_client_runtime::{
    cyclopedia_character::StoreSummary, daily_reward::daily_reward::DailyRewardAccess,
    potion_durations::PotionDuration,
};

#[test]
fn the_store_summary_lists_the_known_boosts_and_reward_access() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    general_response(&outbox)?;
    app.update();
    let summary = TabView::StoreSummary(StoreSummary {
        purchased_furniture: None,
        blessings: Vec::new(),
        permanent_prey_slots: 1,
        prey_wildcards: 3,
        hirelings: 0,
    })
    .encode()
    .map_err(|_| "encode store summary")?;
    let store = Kind::Tab(Tab::Character(CharacterTab::StoreSummary));
    click(&mut app, store)?;
    command(&outbox, &mut commands)?;
    response(&outbox, summary.clone());
    app.update();
    let page = texts(&mut app).join("\n");
    assert!(page.contains("Prey wildcards: 3"), "{page}");
    // Nothing is claimed about purchases the server has not told yet.
    for unknown in ["XP Boost Time", "Instant Reward Access", "Charm Expansion"] {
        assert!(!page.contains(unknown), "{page}");
    }

    outbox.bevy_potion_durations(vec![PotionDuration {
        source: 3,
        item_id: 0,
        percent: 50,
        remaining_ms: 5_400_000,
    }]);
    outbox.bevy_reward_wall(oteryn_client_ui::daily_reward::DailyRewardPanel {
        access: Some(DailyRewardAccess {
            remote_eligible: true,
            instant_access_tokens: 7,
        }),
        ..Default::default()
    });
    click(&mut app, Kind::Refresh)?;
    command(&outbox, &mut commands)?;
    response(&outbox, summary);
    app.update();
    let page = texts(&mut app).join("\n");
    for line in [
        "Remaining Store XP Boost Time: 01:30",
        "Remaining Daily Reward XP Boost Time: 00:00",
        "Instant Reward Access: 7",
        // Each part has its heading.
        "XP Boosts",
        "Prey",
        "Daily Reward",
    ] {
        assert!(page.lines().any(|shown| shown == line), "{line}: {page}");
    }
    Ok(())
}
