//! The Premium overview of the game: the days it shows are those of the last answer, and a
//! failed refresh leaves nothing that reads as current.
use super::{fits, press, reads, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
    owner::HostOwner,
};
use oteryn_protocol_oteryn::premium_overview::{Feature, OPERATION, Overview, State};
use std::sync::{Arc, Mutex, PoisonError};

/// Character info; its operation 5 is the Premium overview.
const CAPABILITY: u32 = 97;
const COMMAND: u32 = 113;
const HOUR: i64 = 3_600_000_000;
const NOW: i64 = 1_800_000_000_000_000;

/// What the server answers now; none is a refusal.
type Current = Arc<Mutex<Option<Overview>>>;

fn set(current: &Current, overview: Option<Overview>) {
    *current.lock().unwrap_or_else(PoisonError::into_inner) = overview;
}

/// `character_info.rs` (`dispatch`): an account with Premium for so many hours and a half.
fn active(authority_revision: u64, hours: i64) -> Overview {
    Overview {
        state: State::Active,
        authority_revision,
        observed_at_us: NOW,
        expires_at_us: Some(NOW + hours * HOUR + HOUR / 2),
        valid_for_us: 60_000_000,
        features: vec![Feature {
            title: "Premium channels".into(),
            description: "Other channel rules still apply.".into(),
            enabled: true,
        }],
    }
}

/// The answer of a server that cannot read the entitlement now.
fn unavailable() -> Overview {
    Overview {
        state: State::Unavailable,
        authority_revision: 0,
        observed_at_us: NOW,
        expires_at_us: None,
        valid_for_us: 0,
        features: Vec::new(),
    }
}

/// Waits for the request of the overview.
fn asked(played: &mut Played) -> TestResult {
    while played.sent(COMMAND)? != [OPERATION] {}
    Ok(())
}

#[test]
fn the_premium_overview_shows_the_days_of_the_last_answer_and_no_failed_one_as_current()
-> TestResult {
    const REFRESH: &str = "Refresh Premium status";
    const STALE: &str = "Current access is not confirmed; refresh for a new observation.";
    scenario(|| {
        for size in SIZES {
            let current = Current::default();
            set(&current, Some(active(7, 12 * 24 + 3)));
            let answers = Arc::clone(&current);
            let script = move |kind: u32, payload: &[u8]| {
                let now = answers.lock().map_err(fault)?.clone();
                match now {
                    Some(overview) if kind == COMMAND && payload == [OPERATION] => overview
                        .encode()
                        .map(Answer::accept)
                        .ok_or_else(|| "no overview".into()),
                    _ => Ok(Answer::reject(Vec::new())),
                }
            };
            let mut played = Played::new(size, &[CAPABILITY], &[], script)?;
            let mut owner = played.client.app.world_mut().non_send_mut::<HostOwner>();
            owner.settings.preferences.toolbar_order = Some(vec!["premium".into()]);
            played.open("premium")?;
            asked(&mut played)?;
            reads(&mut played.client, "Remaining: 12 days, 3 hours")?;
            shows(&mut played.client, &["Premium channels | Available"])?;

            reads(&mut played.client, "Other channel rules still apply.")?;
            fits(&mut played.client, 420.)?;

            set(&current, Some(active(8, 42 * 24 + 5)));
            press(&mut played.client, REFRESH)?;
            asked(&mut played)?;
            reads(&mut played.client, "Remaining: 42 days, 5 hours")?;
            shows(&mut played.client, &["Premium channels | Available"])?;

            // Neither failure lets the old answer stand as the present one.
            for (answer, notice) in [
                (
                    Some(unavailable()),
                    "Current Premium authority is unavailable. Last known data is unconfirmed.",
                ),
                (None, "Premium overview is unavailable in this session."),
            ] {
                set(&current, answer);
                press(&mut played.client, REFRESH)?;
                asked(&mut played)?;
                reads(&mut played.client, notice)?;
                reads(&mut played.client, STALE)?;
                shows(&mut played.client, &["Premium channels | Not confirmed"])?;
            }

            set(&current, Some(active(9, 24)));
            press(&mut played.client, REFRESH)?;
            reads(&mut played.client, "Remaining: 1 day, 0 hours")?;
            shows(&mut played.client, &["Premium channels | Available"])?;

            // The last half an hour is not told as nothing.
            set(&current, Some(active(10, 0)));
            press(&mut played.client, REFRESH)?;
            reads(&mut played.client, "Remaining: 0 hours, 29 min")?;
        }
        Ok(())
    })
}
