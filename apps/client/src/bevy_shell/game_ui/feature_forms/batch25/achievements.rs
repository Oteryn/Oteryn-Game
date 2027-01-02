//! The Account achievements window: its key, its pages, the whole list and the completion filter.
use super::{fits, pick, press, reads, shows, turns, window};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        feature_forms::shown_lines,
        live_client_tests::{
            batch17_script::{Answer, Played, fault},
            texts,
        },
    },
};
use oteryn_protocol_oteryn::account_achievements::{
    ACCOUNT_ACHIEVEMENTS_PAGE_ROWS, AccountAchievementRow, AccountAchievementsResult,
    AchievementCompletion, CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1,
    COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER, COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY,
    decode_account_achievements_filter, decode_account_achievements_query,
    encode_account_achievements_result,
};

/// Two full pages and one row.
const EARNED: u32 = 129;
const REFUSAL: &str = "The server refused the achievements query";

/// `composed_admission/achievements.rs` of `dispatch-core`: a page of the list with the totals of
/// the earned achievements.
fn page(name: &str, page: u32) -> Result<Answer, String> {
    let rows = (0..EARNED)
        .skip(page as usize * ACCOUNT_ACHIEVEMENTS_PAGE_ROWS)
        .take(ACCOUNT_ACHIEVEMENTS_PAGE_ROWS)
        .map(|index| AccountAchievementRow {
            key: format!("oteryn:achievement/award_{index}"),
            name: format!("{name} {index:03}"),
            description: "Found in play".into(),
            grade: 1,
            points: 2,
            earned_at: 1_700_000_000_000,
            secret: false,
        })
        .collect();
    encode_account_achievements_result(&AccountAchievementsResult {
        total_points: 2 * EARNED,
        fact_count: EARNED,
        page,
        has_more: page < 2,
        rows,
    })
    .map(Answer::accept)
    .map_err(fault)
}

/// The rows the window lists, by name.
fn listed(played: &mut Played) -> Vec<String> {
    shown_lines(played.client.app.world())
        .iter()
        .filter_map(|line| line.split_once(" | "))
        .map(|(name, _)| name.to_owned())
        .collect()
}

fn named(name: &str, rows: std::ops::Range<u32>) -> Vec<String> {
    rows.map(|index| format!("{name} {index:03}")).collect()
}

#[test]
fn the_pages_come_one_by_one_and_the_whole_list_holds_no_row_twice() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(size, &[6], &[], move |kind, payload| {
                if kind != COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY {
                    return Ok(Answer::reject(Vec::new()));
                }
                let query = decode_account_achievements_query(payload).map_err(fault)?;
                // The second page is refused once.
                if query.page == 1 && !std::mem::replace(&mut refused, true) {
                    return Ok(Answer::reject(Vec::new()));
                }
                page("Award", query.page)
            })?;
            let kind = COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_QUERY;
            played.client.press_chord("Ctrl+Shift+A")?;
            // Page numbers are proto3 field 1; the first page is the empty message.
            assert!(played.sent(kind)?.is_empty());
            reads(
                &mut played.client,
                "258 points · 129 earned · 64 shown; load all to filter · Page 1",
            )?;
            assert_eq!(listed(&mut played), named("Award", 0..64));
            fits(&mut played.client, 480.)?;
            turns(&mut played.client, "Previous", false)?;
            turns(&mut played.client, "Next", true)?;
            pick(&mut played.client, "Award 001")?;
            reads(&mut played.client, "Found in play")?;
            press(&mut played.client, "Next")?;
            assert_eq!(played.sent(kind)?, [8, 1]);
            reads(&mut played.client, REFUSAL)?;
            assert_eq!(listed(&mut played), named("Award", 0..64));
            for (button, number, shown) in [
                ("Next", 1_u8, 64..128),
                ("Next", 2, 128..129),
                ("Previous", 1, 64..128),
            ] {
                press(&mut played.client, button)?;
                assert_eq!(played.sent(kind)?, [8, number]);
                reads(&mut played.client, &format!("· Page {}", number + 1))?;
                assert_eq!(listed(&mut played), named("Award", shown));
                turns(&mut played.client, "Previous", true)?;
                turns(&mut played.client, "Next", number < 2)?;
            }
            let queries: [&[u8]; 3] = [&[], &[8, 1], &[8, 2]];
            // A second collection replaces the first one.
            for _ in 0..2 {
                press(&mut played.client, "Load all")?;
                for query in queries {
                    assert_eq!(played.sent(kind)?, query);
                }
                played.client.wait("the whole list", |app| {
                    window(app).is_some_and(|root| {
                        let text = texts(app.world(), root);
                        text.contains("129 matching · Page 1") && !text.contains("Loading")
                    })
                })?;
                assert_eq!(listed(&mut played), named("Award", 0..64));
            }
            // The whole list is here, so its pages need no server.
            turns(&mut played.client, "Previous", false)?;
            press(&mut played.client, "Next")?;
            reads(&mut played.client, "129 matching · Page 2")?;
            press(&mut played.client, "Next")?;
            reads(&mut played.client, "129 matching · Page 3")?;
            assert_eq!(listed(&mut played), named("Award", 128..129));
            turns(&mut played.client, "Next", false)?;
            turns(&mut played.client, "Previous", true)?;
            assert!(played.unread(kind).is_empty());
        }
        Ok(())
    })
}

#[test]
fn a_completion_filter_starts_at_the_first_page_of_its_own_list() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut refused = false;
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1],
                &[],
                move |kind, payload| {
                    if kind != COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    let (query, completion) =
                        decode_account_achievements_filter(payload).map_err(fault)?;
                    match completion {
                        AchievementCompletion::Completed => page("Done", query.page),
                        AchievementCompletion::Incomplete if !refused => {
                            refused = true;
                            Ok(Answer::reject(Vec::new()))
                        }
                        AchievementCompletion::Incomplete => page("Open", query.page),
                    }
                },
            )?;
            let kind = COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER;
            played.client.press_chord("Ctrl+Shift+A")?;
            // The completion (0 completed, 1 not) stands before the page.
            assert_eq!(played.sent(kind)?, [0]);
            shows(&mut played.client, &["Done 000 |  | 1 | 2"])?;
            for number in [1_u8, 2] {
                press(&mut played.client, "Next")?;
                assert_eq!(played.sent(kind)?, [0, 8, number]);
                reads(&mut played.client, &format!("· Page {}", number + 1))?;
            }
            press(&mut played.client, "Hide completed achievements")?;
            assert_eq!(played.sent(kind)?, [1]);
            reads(&mut played.client, REFUSAL)?;
            // No completed row stands under the other heading.
            assert!(listed(&mut played).is_empty());
            press(&mut played.client, "Hide completed achievements")?;
            assert_eq!(played.sent(kind)?, [1]);
            shows(&mut played.client, &["Open 000 |  | 1 | 2"])?;
            assert_eq!(listed(&mut played), named("Open", 0..64));
            press(&mut played.client, "Next")?;
            assert_eq!(played.sent(kind)?, [1, 8, 1]);
            reads(&mut played.client, "· Page 2")?;
            press(&mut played.client, "Show completed")?;
            assert_eq!(played.sent(kind)?, [0]);
            shows(&mut played.client, &["Done 000 |  | 1 | 2"])?;
            assert_eq!(listed(&mut played), named("Done", 0..64));
            assert!(played.unread(kind).is_empty());
        }
        Ok(())
    })
}
