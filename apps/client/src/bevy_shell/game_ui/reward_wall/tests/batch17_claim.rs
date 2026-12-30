//! The daily reward previewed and claimed once by the player's mouse over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        batch17_script::{Answer, Played, fault},
        batch36_layout::SCREENS,
    },
};
use oteryn_session::test_support::wire::{
    daily_reward::{
        COMMAND_TYPE_DAILY_REWARD_CLAIM, COMMAND_TYPE_DAILY_REWARD_QUERY, DailyRewardResult,
        DailyRewardWall,
        details::{COMMAND_TYPE, Details},
        returner,
    },
    world_object::{COMMAND_TYPE_USE_INTENT, WorldObjectTarget, encode_use_intent},
};

/// `daily_command` in the progression dispatch's gameplay_transport/daily_reward.rs. The first
/// claim is refused because the shrine is out of reach, the next one is committed.
fn reward_server(
    kind: u32,
    wall: &mut DailyRewardWall,
    refused: &mut bool,
) -> Result<Answer, String> {
    let payload = match kind {
        returner::QUERY => returner::Reply { state: 0, id: None }.encode()?,
        // The shrine opened.
        COMMAND_TYPE_USE_INTENT => vec![8, 1],
        COMMAND_TYPE_DAILY_REWARD_QUERY => wall.encode().map_err(fault)?,
        COMMAND_TYPE => {
            let mut details = Details::empty(42);
            for (number, day) in (1..=7).zip(&mut details.days) {
                day.free.cosmetic_tokens = number;
                day.premium.cosmetic_tokens = number + 10;
            }
            details.encode()?
        }
        COMMAND_TYPE_DAILY_REWARD_CLAIM => {
            if !std::mem::replace(refused, true) {
                let refusal = DailyRewardResult {
                    disposition: 4,
                    transaction_id: None,
                };
                return Ok(Answer::reject(refusal.encode().map_err(fault)?));
            }
            wall.claimed = true;
            wall.claim_enabled = false;
            let mut transaction = [5; 16];
            transaction[6] = 0x70;
            transaction[8] = 0x80;
            DailyRewardResult {
                disposition: 1,
                transaction_id: Some(transaction),
            }
            .encode()
            .map_err(fault)?
        }
        _ => return Ok(Answer::reject(Vec::new())),
    };
    Ok(Answer::accept(payload))
}

#[test]
fn a_day_is_previewed_and_the_reward_is_claimed_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // The ninth day of the lane is the second day of the week shown.
            let mut wall = DailyRewardWall {
                lane_day: 9,
                streak: 9,
                jokers: 2,
                claimed: false,
                claim_enabled: true,
            };
            let mut refused = false;
            let mut played = Played::new(size, &[6, 182], &[], move |kind, _| {
                reward_server(kind, &mut wall, &mut refused)
            })?;
            played.open("rewards")?;
            let shrine = encode_use_intent(&WorldObjectTarget {
                placement: b"oteryn:placement/daily-reward-shrine".to_vec(),
                expected_revision: 0,
            })
            .map_err(fault)?;
            assert_eq!(played.sent(COMMAND_TYPE_USE_INTENT)?, shrine);
            assert!(played.sent(COMMAND_TYPE_DAILY_REWARD_QUERY)?.is_empty());
            played.reads("Day 2 - today")?;
            played.reads("Free: 2 Cosmetic Tokens")?;

            // Another day only shows its reward; Collect does not take it.
            played.press_named("reward_wall.free.4")?;
            played.reads("Day 4 - preview")?;
            played.reads("Free: 4 Cosmetic Tokens")?;
            played.reads("Premium: 14 Cosmetic Tokens")?;
            played.press_at("Collect")?;
            played.press("Rewards")?;
            played.reads("Day 2 - today")?;
            assert!(played.unread(COMMAND_TYPE_DAILY_REWARD_CLAIM).is_empty());

            // The tile of today collects.
            played.press_named("reward_wall.free.2")?;
            assert!(played.sent(COMMAND_TYPE_DAILY_REWARD_CLAIM)?.is_empty());
            played.reads("Open the daily reward shrine within reach, then refresh")?;
            played.reads("Day 2 - today")?;

            played.press("Collect")?;
            assert!(played.sent(COMMAND_TYPE_DAILY_REWARD_CLAIM)?.is_empty());
            played.reads("Daily reward claimed")?;
            played.reads("Day 2 - claimed")?;

            // A click on Collect after that asks for nothing; the refresh is the next command.
            played.press_at("Collect")?;
            played.press("Refresh")?;
            assert!(played.sent(COMMAND_TYPE_DAILY_REWARD_QUERY)?.is_empty());
            assert!(played.unread(COMMAND_TYPE_DAILY_REWARD_CLAIM).is_empty());
        }
        Ok(())
    })
}

#[test]
fn the_reward_wall_has_the_sizes_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut wall = DailyRewardWall {
                lane_day: 9,
                streak: 9,
                jokers: 2,
                claimed: false,
                claim_enabled: true,
            };
            let mut refused = false;
            let mut played = Played::new(size, &[6, 182], &[], move |kind, _| {
                reward_server(kind, &mut wall, &mut refused)
            })?;
            played.open("rewards")?;
            played.reads("Day 2 - today")?;
            let client = &mut played.client;
            let window = client.measures("reward_wall.window", 832., 331.)?;
            let days = client.measures("reward_wall.days", 518., 249.)?;
            assert!((days.min.x - window.min.x - 16.).abs() <= 1., "{size:?}");
            assert!((days.min.y - window.min.y - 29.).abs() <= 1., "{size:?}");
            let streak = client.measures("reward_wall.streak", 248., 249.)?;
            assert!((streak.min.x - days.max.x - 34.).abs() <= 1., "{size:?}");
            assert!((streak.min.y - days.min.y).abs() <= 1., "{size:?}");
            // Seven cells of 66 pixels on a pitch of 71 stand in the middle of their panel.
            let mut edge = days.min.x + 13.;
            for day in 1..=7 {
                let cell = client.measures(&format!("reward_wall.free.{day}"), 66., 33.)?;
                assert!((cell.min.x - edge).abs() <= 1., "{size:?} {day}: {cell:?}");
                edge += 71.;
                let below = client.measures(&format!("reward_wall.premium.{day}"), 66., 33.)?;
                assert!((below.min.y - cell.max.y).abs() <= 1., "{size:?} {day}");
            }
            let claim = client.measures("reward_wall.claim", 66., 20.)?;
            let today = client.part("reward_wall.premium.2")?;
            assert!((claim.min.y - today.max.y - 5.).abs() <= 1., "{size:?}");
            client.measures("reward_wall.premium_offers", 128., 37.)?;
            let footer = client.measures("reward_wall.footer", 800., 27.)?;
            assert!((window.max.y - footer.max.y - 16.).abs() <= 1., "{size:?}");
            client.texts_fit("reward_wall.window")?;
        }
        Ok(())
    })
}
