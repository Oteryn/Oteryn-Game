//! The Welcome-back reward: only an announced gift is claimed, by its own identity and once.
use super::{fits, id, press, reads};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use oteryn_session::test_support::wire::daily_reward::{
    CAPABILITY_DAILY_REWARD_V2, DailyRewardResult,
    returner::{CLAIM, QUERY, Reply},
};

const GIFT: [u8; 16] = id(9);

/// `daily_returner` (`dispatch-progression`, `daily_reward/returner.rs`): state 0 announces
/// nothing, 1 an open gift, 2 a taken one. `result` of `daily_reward.rs` rejects a refused claim.
fn opened(size: [u32; 2], mut state: u8) -> TestResult<Played> {
    // The first claim meets a busy store.
    let mut busy = true;
    let mut played = Played::new(
        size,
        &[CAPABILITY_DAILY_REWARD_V2],
        &[],
        move |kind, payload| match kind {
            QUERY => {
                let id = (state != 0).then_some(GIFT);
                Ok(Answer::accept(Reply { state, id }.encode()?))
            }
            CLAIM if busy => {
                busy = false;
                let refusal = DailyRewardResult {
                    disposition: 5,
                    transaction_id: None,
                };
                Ok(Answer::reject(refusal.encode().map_err(fault)?))
            }
            CLAIM if payload == GIFT && state == 1 => {
                state = 2;
                let receipt = DailyRewardResult {
                    disposition: 1,
                    transaction_id: Some(id(10)),
                };
                Ok(Answer::accept(receipt.encode().map_err(fault)?))
            }
            _ => Err("no welcome-back command".into()),
        },
    )?;
    // The session asks once by itself, and the window asks when it opens.
    answered(&mut played)?;
    played.client.link()?.open_returner_reward();
    answered(&mut played)?;
    Ok(played)
}

/// The server has had the next query, and the client has its answer.
fn answered(played: &mut Played) -> TestResult {
    assert!(played.sent(QUERY)?.is_empty());
    played.client.wait("the welcome-back state", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.daily_reward_panel();
            panel.returner_pending.is_none()
        })
    })
}

#[test]
fn an_announced_gift_is_claimed_once() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, 1)?;
            reads(
                &mut played.client,
                "Claim one health potion for your Inbox.\nReturner reward available",
            )?;
            fits(&mut played.client, 400.)?;
            press(&mut played.client, "Claim gift")?;
            assert_eq!(played.sent(CLAIM)?, GIFT);
            reads(
                &mut played.client,
                "Returner reward available\nThe returner reward is unavailable. Refresh to try again.",
            )?;

            press(&mut played.client, "Claim gift")?;
            assert_eq!(played.sent(CLAIM)?, GIFT);
            reads(
                &mut played.client,
                "Claim one health potion for your Inbox.\nClaimed",
            )?;

            press(&mut played.client, "Claim gift")?;
            reads(
                &mut played.client,
                "No unclaimed returner reward is available.",
            )?;
            // The server's own state after that is taken as well.
            press(&mut played.client, "Refresh reward")?;
            answered(&mut played)?;
            reads(
                &mut played.client,
                "Claim one health potion for your Inbox.\nClaimed",
            )?;
            press(&mut played.client, "Claim gift")?;
            reads(
                &mut played.client,
                "No unclaimed returner reward is available.",
            )?;
            assert!(played.unread(CLAIM).is_empty());
        }
        Ok(())
    })
}

#[test]
fn a_player_without_an_announced_gift_claims_nothing() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, 0)?;
            reads(&mut played.client, "No returner reward announced")?;
            press(&mut played.client, "Claim gift")?;
            reads(
                &mut played.client,
                "No returner reward announced\nNo unclaimed returner reward is available.",
            )?;
            // A refresh is answered after everything the click could have sent.
            press(&mut played.client, "Refresh reward")?;
            answered(&mut played)?;
            assert!(played.unread(CLAIM).is_empty());
        }
        Ok(())
    })
}
