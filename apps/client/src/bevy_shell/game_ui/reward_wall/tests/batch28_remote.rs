//! The daily reward collected away from the shrine by the player's mouse over a real session:
//! the token price stands on the button, and the local claim is never sent.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_protocol_oteryn::server_save_countdown::{
    CAPABILITY_SERVER_SAVE_COUNTDOWN_V1, DELTA_TYPE_SERVER_SAVE_COUNTDOWN_V1,
    SERVER_SAVE_COUNTDOWN_SNAPSHOT, STATE_DOMAIN_SERVER_SAVE_COUNTDOWN, ServerSaveCountdown,
    encode_server_save_countdown,
};
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    daily_reward::{
        CAPABILITY_DAILY_REWARD_ACCESS_V1, CAPABILITY_DAILY_REWARD_V2,
        COMMAND_TYPE_DAILY_REWARD_CLAIM, COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
        COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, DailyRewardResult, DailyRewardWall,
        details::{COMMAND_TYPE_WITH_RESET, Details},
        returner,
    },
    world_object::COMMAND_TYPE_USE_INTENT,
};

const EPOCH: u64 = 42;
const REMOTE: &str = "Collect remotely (1 token)";
const QUESTION: &str = "Claiming this reward will use 1 Instant Reward Access. Continue?";

/// `daily_command` in the progression dispatch's gameplay_transport/daily_reward.rs for a player
/// with two tokens and no shrine near. The first claim is refused, the next one takes a token.
fn reward_server(
    kind: u32,
    wall: &mut DailyRewardWall,
    tokens: &mut u32,
    refused: &mut bool,
) -> Result<Answer, String> {
    let payload = match kind {
        returner::QUERY => returner::Reply { state: 0, id: None }.encode()?,
        // No shrine is within reach.
        COMMAND_TYPE_USE_INTENT => vec![8, 5],
        COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY => {
            wall.encode_remote(!wall.claimed, *tokens).map_err(fault)?
        }
        COMMAND_TYPE_WITH_RESET => {
            let mut details = Details::empty(EPOCH);
            details.next_reset_at = Some(1_800_000_000_000);
            details.encode()?
        }
        COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM => {
            if !std::mem::replace(refused, true) {
                let refusal = DailyRewardResult {
                    disposition: 4,
                    transaction_id: None,
                };
                return Ok(Answer::reject(refusal.encode().map_err(fault)?));
            }
            wall.claimed = true;
            *tokens -= 1;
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
        _ => return Err("no command of the remote reward wall".into()),
    };
    Ok(Answer::accept(payload))
}

/// The next remote query is answered, and the reward table read after it has arrived too.
fn refreshed(played: &mut Played) -> TestResult {
    let query = played.sent(COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY)?;
    assert!(query.is_empty());
    played.sent(COMMAND_TYPE_WITH_RESET)?;
    played.client.wait("the reward wall read", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.daily_reward_panel();
            panel.access.is_some() && !panel.pending && !panel.details_pending
        })
    })
}

#[test]
fn a_token_collects_the_reward_once_away_from_the_shrine() -> TestResult {
    scenario(|| {
        for size in SIZES {
            // The ninth day of the lane is the second day of the week shown.
            let mut wall = DailyRewardWall {
                lane_day: 9,
                streak: 9,
                jokers: 2,
                claimed: false,
                claim_enabled: false,
            };
            let (mut tokens, mut refused) = (2, false);
            let countdown = [DomainSnapshot {
                domain_id: STATE_DOMAIN_SERVER_SAVE_COUNTDOWN,
                revision: 0,
                snapshot_type: 1,
                payload: SERVER_SAVE_COUNTDOWN_SNAPSHOT,
            }];
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_SERVER_SAVE_COUNTDOWN_V1,
                    CAPABILITY_DAILY_REWARD_V2,
                    CAPABILITY_DAILY_REWARD_ACCESS_V1,
                ],
                &countdown,
                move |kind, _| reward_server(kind, &mut wall, &mut tokens, &mut refused),
            )?;
            played.open("rewards")?;
            refreshed(&mut played)?;
            played.reads("Day 2 - today")?;
            played.reads("Instant Reward Access tokens: 2")?;
            // The server save that ends this day is three minutes away.
            let notice = encode_server_save_countdown(ServerSaveCountdown {
                ending_epoch: EPOCH,
                minutes_remaining: 3,
            })
            .map_err(fault)?;
            played.push(
                STATE_DOMAIN_SERVER_SAVE_COUNTDOWN,
                0,
                DELTA_TYPE_SERVER_SAVE_COUNTDOWN_V1,
                notice,
            )?;
            played.reads("Reward resets in about 3 min")?;
            played.press("Access")?;
            played.reads("You can spend one Instant Reward Access token to collect from here.")?;
            played.press("Rewards")?;

            // The button of the shrine takes no click here.
            played.press_at("Collect")?;
            // The tile of today asks before it spends a token, and so does the button.
            played.press_named("reward_wall.reward.2")?;
            played.reads(QUESTION)?;
            played.press("Cancel")?;
            played.press(REMOTE)?;
            played.reads(QUESTION)?;
            assert!(
                played
                    .unread(COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM)
                    .is_empty()
            );
            played.press("OK")?;
            assert!(
                played
                    .sent(COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM)?
                    .is_empty()
            );
            played.reads("The daily reward cannot be claimed now")?;
            played.reads("Day 2 - today")?;

            played.press("Refresh")?;
            refreshed(&mut played)?;
            played.press(REMOTE)?;
            // A day behind the question cannot be chosen, so OK still collects today's reward.
            played.press_named("reward_wall.reward.3")?;
            played.press("OK")?;
            assert!(
                played
                    .sent(COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM)?
                    .is_empty()
            );
            played.reads("Daily reward claimed")?;
            played.reads("Day 2 - claimed")?;
            played.reads("Instant Reward Access token balance pending. Refresh to check.")?;

            // The spent click asks for nothing more; the refresh is the next command.
            played.press_at(REMOTE)?;
            played.press("Refresh")?;
            refreshed(&mut played)?;
            played.reads("Instant Reward Access tokens: 1")?;
            for claim in [
                COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM,
                COMMAND_TYPE_DAILY_REWARD_CLAIM,
            ] {
                assert!(played.unread(claim).is_empty());
            }
        }
        Ok(())
    })
}
