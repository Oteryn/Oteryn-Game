use super::*;
use crate::account_achievements::{AchievementFilter, AchievementSort, catalog_rows};
use oteryn_client_runtime::account_achievements::{
    AccountAchievementRow, AccountAchievementsResult,
};
use oteryn_client_runtime::cyclopedia_character::achievements::{AchievementPage, Completion};
fn reply(
    character: [u8; 16],
    page: u32,
    rows: Vec<AccountAchievementRow>,
    more: bool,
) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: AchievementPage {
            character,
            name: "Test Hero".into(),
            page: AccountAchievementsResult {
                total_points: 65,
                fact_count: 65,
                page,
                rows,
                has_more: more,
            },
        }
        .encode()
        .unwrap_or_else(|_| unreachable!()),
    }
}
fn row(i: usize) -> AccountAchievementRow {
    AccountAchievementRow {
        key: format!("oteryn:achievement/entry_{i}"),
        name: format!("Entry {i}"),
        description: "A confirmed feat".into(),
        grade: 1,
        points: 1,
        earned_at: i as i64 + 1,
        secret: i.is_multiple_of(2),
    }
}
#[test]
fn character_catalog_loads_all_pages_before_global_filtering_and_preserves_identity()
-> Result<(), &'static str> {
    let mut p = CyclopediaCharacterPanel {
        selected: true,
        target: Some([2; 16]),
        ..Default::default()
    };
    assert!(request(&mut p, Intent::Achievements).is_some());
    assert!(
        request(&mut p, Intent::Tab).is_none(),
        "same Character command lane is serialized"
    );
    assert!(apply_result(
        &mut p,
        &reply([2; 16], 0, (0..64).map(row).collect(), true)
    ));
    assert!(!p.achievements.catalog.ready);
    p.tab = CharacterTab::Defence;
    assert!(super::super::achievement_next_request(&mut p).is_some());
    assert!(apply_result(
        &mut p,
        &reply([2; 16], 1, vec![row(64)], false)
    ));
    assert!(p.achievements.catalog.ready);
    assert_eq!(
        p.tab,
        CharacterTab::Defence,
        "background catalogue pages must not change main navigation"
    );
    assert_eq!(p.achievements.catalog.rows.len(), 65);
    p.achievements.catalog.filter = AchievementFilter::Secret;
    p.achievements.catalog.sort = AchievementSort::Earned;
    let rows = catalog_rows(&p.achievements.catalog);
    assert_eq!(rows.len(), 33);
    assert!(rows.iter().all(|r| r.secret));
    p.achievements.catalog.search = "Entry 64".into();
    assert_eq!(
        catalog_rows(&p.achievements.catalog).len(),
        1,
        "search includes rows beyond the first server page"
    );
    let generation = p.profile_generation;
    p.change_target(Some([3; 16]));
    assert!(p.profile_generation > generation);
    assert!(p.achievement_profile.is_none());
    assert!(p.achievements.catalog.rows.is_empty());
    Ok(())
}
#[test]
fn foreign_or_mixed_profile_pages_fail_closed_without_publishing_partial_rows()
-> Result<(), &'static str> {
    for initial_target in [None, Some([2; 16])] {
        let mut p = CyclopediaCharacterPanel {
            selected: true,
            target: initial_target,
            ..Default::default()
        };
        assert!(request(&mut p, Intent::Achievements).is_some());
        assert!(apply_result(
            &mut p,
            &reply([2; 16], 0, (0..64).map(row).collect(), true)
        ));
        assert!(super::super::achievement_next_request(&mut p).is_some());
        assert!(!apply_result(
            &mut p,
            &reply([3; 16], 1, vec![row(64)], false)
        ));
        assert!(!p.pending);
        assert!(!p.achievements.catalog.ready);
        assert!(p.achievements.catalog.rows.is_empty());
        assert!(super::super::achievement_next_request(&mut p).is_none());
    }
    Ok(())
}

fn filter_panel() -> CyclopediaCharacterPanel {
    CyclopediaCharacterPanel {
        selected: true,
        tab: CharacterTab::Achievements,
        achievement_character: Some([2; 16]),
        achievement_completion: Some(Completion::Completed),
        ..Default::default()
    }
}

#[test]
fn achievement_filter_encodes_wire_mapping_with_and_without_target() -> Result<(), &'static str> {
    for (mode, byte) in [
        (Completion::Completed, 0),
        (Completion::Incomplete, 1),
        (Completion::All, 2),
    ] {
        for target in [None, Some([2; 16]), Some([3; 16])] {
            let panel = CyclopediaCharacterPanel {
                target,
                achievement_completion: Some(mode),
                ..filter_panel()
            };
            let request = PreparedRequest::character(&panel, Intent::Achievements)
                .ok_or("achievement request")?;
            let mut expected = vec![byte, 0];
            if let Some(target) = target.filter(|target| *target != [2; 16]) {
                expected.extend(target);
            }
            assert_eq!(request.command().payload, expected);
            assert_eq!(
                (request.command().capability, request.command().kind),
                (738, 6478)
            );
        }
    }
    Ok(())
}

#[test]
fn achievement_peer_without_filter_uses_legacy_request() -> Result<(), &'static str> {
    let panel = CyclopediaCharacterPanel {
        achievement_completion: None,
        target: Some([3; 16]),
        ..filter_panel()
    };
    let request = PreparedRequest::character(&panel, Intent::Achievements)
        .ok_or("legacy achievement request")?;
    let mut expected = vec![128, 0];
    expected.extend([3; 16]);
    assert_eq!(request.command().payload, expected);
    assert_eq!(
        (request.command().capability, request.command().kind),
        (199, 388)
    );
    Ok(())
}

#[test]
fn achievement_filter_ignores_another_character_and_wrong_page() -> Result<(), &'static str> {
    for (character, page) in [([3; 16], 0), ([2; 16], 1)] {
        let mut panel = filter_panel();
        let request = PreparedRequest::character(&panel, Intent::Achievements)
            .ok_or("achievement request")?;
        request.mark_pending(&mut panel);
        request.apply_reply(
            &mut panel,
            None,
            &reply(character, page, vec![row(0)], false),
            false,
        );
        assert!(panel.achievement_profile.is_none());
        assert!(panel.achievements.page.is_none());
        assert!(panel.feedback.is_none());
    }
    Ok(())
}

#[test]
fn achievement_filter_ignores_stale_completion() -> Result<(), &'static str> {
    let mut panel = filter_panel();
    let old = PreparedRequest::character(&panel, Intent::Achievements)
        .ok_or("old achievement request")?;
    old.mark_pending(&mut panel);
    panel.achievement_requested_completion = Some(Completion::All);
    old.apply_reply(
        &mut panel,
        None,
        &reply([2; 16], 0, vec![row(0)], false),
        false,
    );
    assert!(panel.achievements.page.is_none());
    assert_eq!(panel.achievement_completion, Some(Completion::Completed));
    Ok(())
}

#[test]
fn achievement_filter_refusal_preserves_rows_filter_and_page() -> Result<(), &'static str> {
    let mut panel = filter_panel();
    let request = PreparedRequest::character(&panel, Intent::Achievements)
        .ok_or("initial achievement request")?;
    request.mark_pending(&mut panel);
    request.apply_reply(
        &mut panel,
        None,
        &reply([2; 16], 0, (0..64).map(row).collect(), true),
        false,
    );
    assert_eq!(
        panel.achievement_profile,
        Some(([2; 16], "Test Hero".into()))
    );
    let shown = panel.achievements.page.clone().ok_or("shown page")?;
    let request =
        PreparedRequest::character(&panel, Intent::Achievements).ok_or("achievement refresh")?;
    request.mark_pending(&mut panel);
    request.apply_reply(
        &mut panel,
        None,
        &GatedCommandResult {
            status: CommandStatus::Rejected,
            payload: Vec::new(),
            command_id: 2,
            server_sequence: 2,
        },
        false,
    );
    assert_eq!(panel.achievements.page, Some(shown));
    assert_eq!(
        panel.achievement_profile,
        Some(([2; 16], "Test Hero".into()))
    );
    assert_eq!(panel.achievement_completion, Some(Completion::Completed));
    assert_eq!(
        panel.feedback,
        Some("You cannot view this character's achievements.")
    );
    Ok(())
}

#[test]
fn achievement_failed_filter_change_keeps_confirmed_indicator_and_next_page()
-> Result<(), &'static str> {
    let intent = |completion, page| Intent::AchievementPage { completion, page };
    for failure in [
        GatedCommandResult {
            status: CommandStatus::Rejected,
            payload: Vec::new(),
            command_id: 2,
            server_sequence: 2,
        },
        reply([3; 16], 0, vec![row(99)], false),
    ] {
        let mut panel = filter_panel();
        let request = PreparedRequest::character(&panel, intent(Completion::Completed, 1))
            .ok_or("Completed page 2")?;
        request.mark_pending(&mut panel);
        request.apply_reply(
            &mut panel,
            None,
            &reply([2; 16], 1, (0..64).map(row).collect(), true),
            false,
        );
        let shown = panel.achievements.page.clone().ok_or("confirmed page")?;
        let request = PreparedRequest::character(&panel, intent(Completion::All, 0))
            .ok_or("All filter request")?;
        assert_eq!(request.command().payload, [2, 0]);
        request.mark_pending(&mut panel);
        request.apply_reply(&mut panel, None, &failure, false);
        assert_eq!(panel.achievement_completion, Some(Completion::Completed));
        assert_eq!(panel.achievements.page.as_ref(), Some(&shown));
        let next = PreparedRequest::character(&panel, Intent::Next).ok_or("Completed page 3")?;
        assert_eq!(next.command().payload, [0, 2]);
    }
    Ok(())
}
