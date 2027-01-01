use crate::combat_input::PlayCommand;
use crate::play::play_channel;
use oteryn_client_runtime::{
    CommandStatus,
    cyclopedia_character::{CharacterTab, KillStatus, TabView},
    raw_feature::GatedCommandResult,
};
use oteryn_client_ui::cyclopedia_character::{Intent, history_rows};
#[test]
fn character_histories_use_real_requests_results_and_local_status_filters()
-> Result<(), &'static str> {
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    for (tab, view) in [
        (
            CharacterTab::RecentDeaths,
            TabView::RecentDeaths(vec![(42, "A creature defeated this character".into())]),
        ),
        (
            CharacterTab::RecentPvpKills,
            TabView::RecentPvpKills(vec![
                (43, KillStatus::GuildWar, "Opponent A".into()),
                (44, KillStatus::Unjustified, "Opponent B".into()),
            ]),
        ),
    ] {
        link.cyclopedia_character_request(Intent::SelectTab(tab));
        let Ok(PlayCommand::Feature(command)) = commands.try_recv() else {
            return Err("history command");
        };
        assert_eq!(command.kind, 388);
        assert_eq!(command.payload, vec![tab as u8, 0, 0, 20]);
        outbox.cyclopedia_character_result(&GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: view.encode().map_err(|_| "history payload")?,
        });
        let mut panel = link.cyclopedia_character_panel();
        assert_eq!(panel.history_tab, Some(tab));
        assert!(panel.feedback.is_none());
        if tab == CharacterTab::RecentDeaths {
            let rows = history_rows(&panel);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].at, 42);
            assert!(rows[0].description.contains("creature"));
        } else {
            let snapshot = panel.history.clone();
            assert!(
                crate::play::feature_0199_cyclopedia_character::view::native::submit(
                    &mut panel,
                    116,
                    ["0", "20", ""]
                )
                .is_none()
            );
            let rows = history_rows(&panel);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].status, Some(KillStatus::GuildWar));
            assert_eq!(panel.history, snapshot);
            assert!(
                commands.try_recv().is_err(),
                "local filters must not issue game commands"
            );
        }
    }
    Ok(())
}

fn accepted(payload: Vec<u8>, sequence: u64) -> GatedCommandResult {
    GatedCommandResult {
        command_id: sequence,
        status: CommandStatus::Accepted,
        server_sequence: sequence,
        payload,
    }
}

#[test]
fn character_refusal_stays_with_originating_request_and_cannot_erase_newer_tab_data()
-> Result<(), &'static str> {
    // audit row L13-259
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::RecentDeaths));
    let _first = commands.try_recv().map_err(|_| "first request")?;
    outbox.cyclopedia_character_result(&accepted(
        TabView::RecentDeaths(vec![(7, "new data".into())])
            .encode()
            .map_err(|_| "encode")?,
        2,
    ));
    outbox.cyclopedia_character_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Rejected,
        server_sequence: 1,
        payload: vec![],
    });
    let panel = link.cyclopedia_character_panel();
    assert_eq!(
        panel.history.first().map(|row| row.description.as_str()),
        Some("new data")
    );
    Ok(())
}

#[test]
// DEFECT L13-260: expected Both pages merge by stable death ID, deduplicate overlap, and detail remains bound to the selected death; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn recent_death_pages_deduplicate_stable_records_and_detail_binds_to_selection_observed_defect_l13_260()
-> Result<(), &'static str> {
    // audit row L13-260
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::RecentDeaths));
    let _ = commands.try_recv().map_err(|_| "page request")?;
    outbox.cyclopedia_character_result(&accepted(
        TabView::RecentDeaths(vec![(9, "new".into()), (8, "shared".into())])
            .encode()
            .map_err(|_| "encode")?,
        2,
    ));
    link.cyclopedia_character_request(Intent::Next);
    let _ = commands.try_recv().map_err(|_| "next request")?;
    outbox.cyclopedia_character_result(&accepted(
        TabView::RecentDeaths(vec![(8, "shared".into()), (7, "old".into())])
            .encode()
            .map_err(|_| "encode")?,
        3,
    ));
    let rows = link.cyclopedia_character_panel().history;
    assert_eq!(rows.iter().map(|row| row.at).collect::<Vec<_>>(), [8, 7]);
    Ok(())
}

#[test]
// DEFECT L13-261: expected Both pages merge by stable kill ID, deduplicate overlap, and detail remains bound to the selected kill; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn recent_pvp_kill_pages_deduplicate_stable_records_and_detail_binds_to_selection_observed_defect_l13_261()
-> Result<(), &'static str> {
    // audit row L13-261
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::RecentPvpKills));
    let _ = commands.try_recv().map_err(|_| "page request")?;
    outbox.cyclopedia_character_result(&accepted(
        TabView::RecentPvpKills(vec![
            (9, KillStatus::GuildWar, "new".into()),
            (8, KillStatus::Unjustified, "shared".into()),
        ])
        .encode()
        .map_err(|_| "encode")?,
        2,
    ));
    link.cyclopedia_character_request(Intent::Next);
    let _ = commands.try_recv().map_err(|_| "next request")?;
    outbox.cyclopedia_character_result(&accepted(
        TabView::RecentPvpKills(vec![
            (8, KillStatus::Unjustified, "shared".into()),
            (7, KillStatus::GuildWar, "old".into()),
        ])
        .encode()
        .map_err(|_| "encode")?,
        3,
    ));
    let rows = link.cyclopedia_character_panel().history;
    assert_eq!(rows.iter().map(|row| row.at).collect::<Vec<_>>(), [8, 7]);
    Ok(())
}

#[test]
fn store_summary_uses_newest_entitlement_revision_for_navigation() -> Result<(), &'static str> {
    // audit row L13-262
    use oteryn_client_runtime::cyclopedia_character::StoreSummary;
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::StoreSummary));
    let _ = commands.try_recv().map_err(|_| "store request")?;
    let newest = StoreSummary {
        blessings: vec!["new entitlement".into()],
        permanent_prey_slots: 2,
        prey_wildcards: 3,
        hirelings: 1,
        purchased_furniture: Some(3),
    };
    outbox.cyclopedia_character_result(&accepted(
        TabView::StoreSummary(newest)
            .encode()
            .map_err(|_| "encode")?,
        5,
    ));
    let stale = StoreSummary {
        blessings: vec!["old entitlement".into()],
        permanent_prey_slots: 1,
        prey_wildcards: 0,
        hirelings: 0,
        purchased_furniture: None,
    };
    outbox.cyclopedia_character_result(&accepted(
        TabView::StoreSummary(stale)
            .encode()
            .map_err(|_| "encode")?,
        4,
    ));
    assert_eq!(
        link.cyclopedia_character_panel()
            .store
            .and_then(|summary| summary.purchased_furniture),
        Some(3)
    );
    assert_eq!(
        link.cyclopedia_character_panel()
            .store
            .and_then(|summary| summary.blessings.into_iter().next())
            .as_deref(),
        Some("new entitlement")
    );
    Ok(())
}
