//! The achievement filters and the badge switches of the character window over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        batch33_window::{button_in, texts_in},
    },
};
use oteryn_client_runtime::{
    account_achievements::{AccountAchievementRow, AccountAchievementsResult},
    cyclopedia_character::{
        Badge,
        achievements::{AchievementPage, Completion, FilteredRequest},
        badge_visibility::{Reply, Request},
    },
};

const WINDOW: &str = "cyclopedia.window";
const PAGE: &str = "cyclopedia.page";
const CHARACTER: &str = "01890a5d-ac96-774b-bcce-b302099a8058";
/// The filter's capability and command.
const FILTER: (u32, u32) = (738, 6478);
/// The character window's capability and the badge command.
const BADGES: (u32, u32) = (199, 387);

/// `cyclopedia_character_wire` of the progression dispatch: a page of this filter's own list.
fn achievements(character: [u8; 16], payload: &[u8]) -> Option<Vec<u8>> {
    let request = FilteredRequest::decode(payload).ok()?;
    let (name, earned_at) = match request.completion {
        Completion::All => ("Any", 1),
        Completion::Completed => ("Done", 1),
        // Refused, as for a character the server no longer shows.
        Completion::Incomplete => return None,
    };
    let page = u32::from(request.page);
    AchievementPage {
        character,
        name: "Knight".into(),
        page: AccountAchievementsResult {
            total_points: 192,
            fact_count: 192,
            page,
            has_more: page < 2,
            rows: (0..64)
                .map(|row| AccountAchievementRow {
                    key: format!("oteryn:achievement/award_{page}_{row}"),
                    name: format!("{name} {}", page * 64 + row),
                    description: "Found in play".into(),
                    // One achievement of the last page stands above the others.
                    grade: if (page, row) == (2, 5) { 3 } else { 1 },
                    points: 1,
                    earned_at,
                    secret: false,
                })
                .collect(),
        },
    }
    .encode()
    .ok()
}

#[test]
fn a_filter_chosen_on_the_third_page_starts_at_the_first() -> TestResult {
    scenario(|| {
        let character = oteryn_platform_client::native_login::parse_uuid_v7(CHARACTER)
            .ok_or("the character's UUID")?;
        for size in SIZES {
            let (capability, kind) = FILTER;
            let mut live = Live::as_character(size, CHARACTER, &[6, BADGES.0, capability], &[])?
                .answered(move |sent, payload| {
                    (sent == kind)
                        .then(|| achievements(character, payload))
                        .flatten()
                });
            live.client.press_chord("Ctrl+U")?;
            // The filter (0 completed, 1 not completed, 2 all), the page, and the line shown.
            let steps: [(&str, [u8; 2], &str); 6] = [
                ("Achievements", [0, 0], "Done 0"),
                ("All", [2, 0], "Any 0"),
                ("Next", [2, 1], "Any 64"),
                ("Next", [2, 2], "Any 128"),
                ("Completed", [0, 0], "Done 0"),
                (
                    "Not Completed",
                    [1, 0],
                    "You cannot view this character's achievements.",
                ),
            ];
            let mut expected = Vec::new();
            for (button, request, line) in steps {
                live.client
                    .option_press(button, |app| button_in(app, WINDOW, button))?;
                live.until(line, |app| texts_in(app, PAGE).contains(line))?;
                expected.push(request.to_vec());
                assert_eq!(live.sent(kind), expected, "{button}");
            }
            // The refused filter leaves the shown list as it is.
            assert!(texts_in(&mut live.client.app, PAGE).contains("Done 63"));
        }
        Ok(())
    })
}

#[test]
fn an_order_by_grade_goes_over_every_page() -> TestResult {
    scenario(|| {
        let character = oteryn_platform_client::native_login::parse_uuid_v7(CHARACTER)
            .ok_or("the character's UUID")?;
        for size in SIZES {
            let (capability, kind) = FILTER;
            let mut live = Live::as_character(size, CHARACTER, &[6, BADGES.0, capability], &[])?
                .answered(move |sent, payload| {
                    (sent == kind)
                        .then(|| achievements(character, payload))
                        .flatten()
                });
            live.client.press_chord("Ctrl+U")?;
            for (button, line) in [
                ("Achievements", "Done 0"),
                ("All", "Any 0"),
                // It stands on the last page of the server's own order.
                ("By Grade", "Any 133"),
            ] {
                live.client
                    .option_press(button, |app| button_in(app, WINDOW, button))?;
                live.until(line, |app| texts_in(app, PAGE).contains(line))?;
            }
            let shown = texts_in(&mut live.client.app, PAGE);
            for line in [
                "Page 1 / 3",
                "Grade 1: 191 | Grade 2: 0 | Grade 3: 1 | Grade 4: 0",
                "Regular: 192 / 192 | Secret: 0 / 0",
            ] {
                assert!(shown.contains(line), "{line}: {shown}");
            }
            // The pages of this order are here already.
            let asked = live.sent(kind);
            assert_eq!(asked, [[0, 0], [2, 0], [2, 1], [2, 2]].map(Vec::from));
            live.client
                .option_press("Next", |app| button_in(app, WINDOW, "Next"))?;
            live.until("the second page", |app| {
                let shown = texts_in(app, PAGE);
                shown.contains("Page 2 / 3") && !shown.contains("Any 133")
            })?;
            assert_eq!(live.sent(kind), asked);
        }
        Ok(())
    })
}

/// The first three hero badges are earned; the first change to a badge that is hidden is refused.
struct Badges {
    hidden: Vec<Badge>,
    refused: bool,
}

const EARNED: [Badge; 3] = [Badge::FledgelingHero, Badge::VeteranHero, Badge::SeniorHero];

impl Badges {
    /// `cyclopedia_character_wire` of the progression dispatch: all own badges after each change.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        if kind != BADGES.1 {
            return Ok(Answer::reject(Vec::new()));
        }
        if let Request::Set { badge, public } = Request::decode(payload).map_err(fault)? {
            if public && !std::mem::replace(&mut self.refused, true) {
                return Ok(Answer::reject(Vec::new()));
            }
            self.hidden.retain(|hidden| *hidden != badge);
            if !public {
                self.hidden.push(badge);
            }
        }
        Reply {
            earned: EARNED.into(),
            hidden: self.hidden.clone(),
        }
        .encode()
        .map(Answer::accept)
        .map_err(fault)
    }
}

/// Waits until the page lists the earned badges with this visibility.
fn listed(played: &mut Played, second: &str) -> TestResult {
    let lines = [
        "Fledgeling Hero — Earned; public".to_owned(),
        format!("Veteran Hero — Earned; {second}"),
        "Senior Hero — Earned; public".to_owned(),
        "Ancient Hero — Locked".to_owned(),
    ];
    played.texts(second, |texts| {
        lines.iter().all(|line| texts.contains(line))
    })
}

#[test]
fn the_switch_of_the_second_badge_changes_that_badge_only() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut badges = Badges {
                hidden: Vec::new(),
                refused: false,
            };
            let mut played = Played::new(size, &[6, BADGES.0], &[], move |kind, payload| {
                badges.answer(kind, payload)
            })?;
            played.client.press_chord("Ctrl+U")?;
            played.press("Badges")?;
            assert_eq!(played.sent(BADGES.1)?, Request::Query(None).encode());
            listed(&mut played, "public")?;
            for badge in Badge::ALL {
                let switch = format!("Hide {} publicly", badge.name());
                let found = button_in(&mut played.client.app, WINDOW, &switch).is_some();
                assert_eq!(found, EARNED.contains(&badge), "{switch}");
            }
            // The switch, whether it makes the badge public, and the visibility it leaves.
            for (switch, public, shown) in [
                ("Hide Veteran Hero publicly", false, "hidden publicly"),
                ("Show Veteran Hero publicly", true, "hidden publicly"),
                ("Show Veteran Hero publicly", true, "public"),
            ] {
                played.press(switch)?;
                let expected = Request::Set {
                    badge: Badge::VeteranHero,
                    public,
                };
                assert_eq!(played.sent(BADGES.1)?, expected.encode());
                if public && shown != "public" {
                    played.reads("The server refused the character query")?;
                }
                listed(&mut played, shown)?;
            }
            assert!(played.unread(BADGES.1).is_empty());
        }
        Ok(())
    })
}
