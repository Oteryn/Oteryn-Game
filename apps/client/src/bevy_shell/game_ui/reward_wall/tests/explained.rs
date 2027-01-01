//! What the reward wall explains under the pointer, and the time and account it shows.
use super::*;
use crate::bevy_shell::{
    game_ui::parts::{
        self,
        probe::{cells, install as install_art},
    },
    local_art::{Art, tests::write},
};
use bevy::ui::InteractionDisabled;

fn hovers(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&parts::HoverText>()
        .iter(app.world())
        .map(|hover| hover.0.clone())
        .collect()
}

#[test]
fn the_pointer_explains_rewards_days_streak_and_jokers() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    let mut shown = panel();
    if let Some(wall) = &mut shown.wall {
        wall.lane_day = 3;
        wall.claim_enabled = false;
    }
    outbox.bevy_reward_wall(shown);
    app.update();
    let told = hovers(&mut app);
    let count = |part: &str| told.iter().filter(|text| text.contains(part)).count();
    assert_eq!(count("This is your reward streak."), 1);
    assert_eq!(count("Daily Reward Jokers help you"), 1);
    assert_eq!(count("You have already collected this daily reward."), 2);
    assert_eq!(count("The daily reward can be claimed now."), 1);
    assert_eq!(count("by visiting a reward shrine"), 1);
    assert_eq!(count("This daily reward is still locked."), 4);
    assert_eq!(count("Reward for Free Accounts:\n3 Cosmetic Tokens"), 1);
    assert_eq!(count("at least 7."), 1);
    assert!(texts(&mut app).contains("Use a reward shrine to collect your daily reward"));
    Ok(())
}

#[test]
fn a_collected_reward_shows_the_time_to_the_next_one() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    let bars = |app: &mut App| -> Vec<(String, u64, bool)> {
        app.world_mut()
            .query_filtered::<(&parts::Progress, &Node), With<ResetBar>>()
            .iter(app.world())
            .map(|(bar, node)| (bar.text.clone(), bar.value, node.display == Display::Flex))
            .collect()
    };
    let mut shown = panel();
    if let Some(wall) = &mut shown.wall {
        wall.claimed = true;
    }
    outbox.bevy_reward_wall(shown);
    app.update();
    app.update();
    // The streak and the collected day have a bar, which waits for the server's notice.
    assert_eq!(bars(&mut app), vec![(String::new(), 0, false); 2]);
    outbox.push(vec![oteryn_session::SessionEvent::ServerSaveCountdown(
        oteryn_session::AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::ServerSaveCountdown {
                ending_epoch: 42,
                minutes_remaining: 3,
            },
        },
    )]);
    app.update();
    assert_eq!(bars(&mut app), vec![(String::from("00:03"), 3, true); 2]);
    Ok(())
}

#[test]
fn jokers_and_tokens_stand_beside_their_pictures() -> TestResult {
    const JOKER: Art = Art::new("images/icon-daily-reward-joker.png", 11, 11);
    const TOKEN: Art = Art::new("images/instant-reward-access-icon.png", 11, 11);
    let folder = tempfile::tempdir()?;
    write(folder.path(), JOKER)?;
    write(folder.path(), TOKEN)?;
    let (mut app, _commands, outbox) = fixture()?;
    install_art(&mut app, folder.path());
    let mut shown = panel();
    shown.access_selected = true;
    shown.access = Some(daily_reward::DailyRewardAccess {
        remote_eligible: true,
        instant_access_tokens: 4,
    });
    outbox.bevy_reward_wall(shown);
    app.update();
    assert_eq!([JOKER, TOKEN].map(|art| cells(&mut app, art).len()), [1, 1]);
    let text = texts(&mut app);
    assert!(text.contains("Jokers: 2"), "{text}");
    assert!(text.contains("Instant Reward Access tokens: 4"), "{text}");
    Ok(())
}

#[test]
fn a_premium_player_is_told_so_and_cannot_press_the_offer() -> TestResult {
    use oteryn_client_runtime::premium_overview::{Overview, State};
    for active in [false, true] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.premium_game_initialize(true);
        outbox.bevy_reward_wall(panel());
        app.update();
        // The wall asks by itself when it opens.
        let PlayCommand::Feature(query) = commands.try_recv()? else {
            return Err("premium query missing".into());
        };
        assert!(texts(&mut app).contains("With a Premium account"));
        outbox.premium_game_result(
            &query,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: Overview {
                    state: if active { State::Active } else { State::None },
                    authority_revision: 1,
                    observed_at_us: 0,
                    expires_at_us: active.then_some(600_000_000),
                    valid_for_us: if active { 60_000_000 } else { 0 },
                    features: vec![],
                }
                .encode()
                .ok_or("premium observation")?,
            },
        );
        app.update();
        let text = texts(&mut app);
        assert_eq!(text.contains("due to your premium status"), active);
        assert_eq!(text.contains("With a Premium account"), !active);
        let off = app
            .world_mut()
            .query::<(&Control, Has<InteractionDisabled>)>()
            .iter(app.world())
            .find_map(|(control, off)| (control.kind == Kind::Offers("Premium")).then_some(off));
        assert_eq!(off, Some(active));
    }
    Ok(())
}
