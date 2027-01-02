//! Bestiary stages, capture baselines and reconnects.
use super::*;

#[test]
fn untracked_bestiary_stage_is_captured_after_credited_kill() -> Result {
    use crate::play::{SettingsState, screenshot::CaptureAction};
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_bestiary_initialize();
    let mut settings = SettingsState::new(None);
    settings.preferences.screenshots.on_bestiary_unlock = true;
    let start = std::time::Instant::now();
    for (index, kills) in [(0, 9), (1, 10), (2, 20)] {
        let now = start + std::time::Duration::from_secs(index * 3);
        if index == 2 {
            settings.cancel_screenshot();
            settings.preferences.screenshots.automatic_disabled = true;
            settings.prepare_screenshots(now, Some(&link));
            settings.preferences.screenshots.automatic_disabled = false;
        }
        if index > 0 {
            outbox.push(vec![oteryn_session::SessionEvent::AnalyserFacts(
                oteryn_session::AppliedDelta {
                    server_sequence: 2,
                    base_revision: 1,
                    new_revision: 2,
                    value: vec![oteryn_session::analyser_transport::AnalyserFact::Kill {
                        race: std::num::NonZeroU32::new(9),
                    }],
                },
            )]);
        }
        assert!(matches!(
            settings.prepare_screenshots(now, Some(&link)),
            CaptureAction::Idle
        ));
        let query = command(&mut commands)?;
        let result = progression::CharmProgressionReply {
            totals: None,
            outcome: progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            bestiary: vec![progression::bestiary::BestiaryRaceProgress {
                race: std::num::NonZeroU32::new(9).ok_or("race")?,
                kill_count: kills,
                kill_thresholds: [10, 20, 30],
            }],
            charms: default(),
        };
        outbox.bevy_bestiary_result(
            &query,
            &GatedCommandResult {
                command_id: index + 1,
                server_sequence: index + 3,
                status: oteryn_session::CommandStatus::Accepted,
                payload: progression::encode_charm_progression_reply(&result)
                    .map_err(|e| format!("{e:?}"))?,
            },
        );
        assert_eq!(
            matches!(
                settings.prepare_screenshots(now, Some(&link)),
                CaptureAction::Save
            ),
            index == 1
        );
    }
    // This session admitted bestiary queries independently of the analyser feed.
    settings.cancel_screenshot();
    settings.prepare_screenshots(start + std::time::Duration::from_secs(12), Some(&link));
    assert!(
        commands.try_recv().is_ok(),
        "refresh bestiary progress without a kill feed"
    );
    Ok(())
}

#[test]
fn refused_capture_query_after_a_credited_kill_retries_without_losing_the_baseline() -> Result {
    use crate::play::{SettingsState, screenshot::CaptureAction};
    let now = std::time::Instant::now();
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_bestiary_initialize();
    outbox.bevy_analyser_initialize();
    let mut settings = SettingsState::new(None);
    settings.preferences.screenshots.on_bestiary_unlock = true;
    for (step, count) in [(0, 9), (3, 10), (6, 10)] {
        let time = now + std::time::Duration::from_secs(step);
        if step == 3 {
            outbox.push(vec![oteryn_session::SessionEvent::AnalyserFacts(
                oteryn_session::AppliedDelta {
                    server_sequence: 2,
                    base_revision: 1,
                    new_revision: 2,
                    value: vec![oteryn_session::analyser_transport::AnalyserFact::Kill {
                        race: std::num::NonZeroU32::new(9),
                    }],
                },
            )]);
        }
        settings.prepare_screenshots(time, Some(&link));
        let query = command(&mut commands)?;
        let result = progression::CharmProgressionReply {
            totals: None,
            outcome: progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            bestiary: vec![progression::bestiary::BestiaryRaceProgress {
                race: std::num::NonZeroU32::new(9).ok_or("race")?,
                kill_count: count,
                kill_thresholds: [10, 20, 30],
            }],
            charms: default(),
        };
        outbox.bevy_bestiary_result(
            &query,
            &GatedCommandResult {
                command_id: step + 1,
                server_sequence: step + 2,
                status: if step == 3 {
                    oteryn_session::CommandStatus::Rejected
                } else {
                    oteryn_session::CommandStatus::Accepted
                },
                payload: progression::encode_charm_progression_reply(&result)
                    .map_err(|err| format!("{err:?}"))?,
            },
        );
        assert_eq!(
            matches!(
                settings.prepare_screenshots(time, Some(&link)),
                CaptureAction::Save
            ),
            step == 6
        );
    }
    Ok(())
}

#[test]
fn bestiary_reconnect_recovers_each_reveal_threshold_without_another_kill() -> Result {
    // audit row L12-219
    use crate::play::{SettingsState, screenshot::CaptureAction};
    let now = std::time::Instant::now();
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_bestiary_initialize();
    outbox.bevy_analyser_initialize();
    let mut settings = SettingsState::new(None);
    settings.preferences.screenshots.on_bestiary_unlock = true;
    for (step, count) in [(0, 9), (3, 10), (6, 10)] {
        let time = now + std::time::Duration::from_secs(step);
        if step == 3 {
            outbox.push(vec![oteryn_session::SessionEvent::AnalyserFacts(
                oteryn_session::AppliedDelta {
                    server_sequence: 2,
                    base_revision: 1,
                    new_revision: 2,
                    value: vec![oteryn_session::analyser_transport::AnalyserFact::Kill {
                        race: std::num::NonZeroU32::new(9),
                    }],
                },
            )]);
        }
        settings.prepare_screenshots(time, Some(&link));
        let query = command(&mut commands)?;
        let result = progression::CharmProgressionReply {
            totals: None,
            outcome: progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            bestiary: vec![progression::bestiary::BestiaryRaceProgress {
                race: std::num::NonZeroU32::new(9).ok_or("race")?,
                kill_count: count,
                kill_thresholds: [10, 20, 30],
            }],
            charms: default(),
        };
        outbox.bevy_bestiary_result(
            &query,
            &GatedCommandResult {
                command_id: step + 1,
                server_sequence: step + 2,
                status: if step == 3 {
                    oteryn_session::CommandStatus::Rejected
                } else {
                    oteryn_session::CommandStatus::Accepted
                },
                payload: progression::encode_charm_progression_reply(&result)
                    .map_err(|err| format!("{err:?}"))?,
            },
        );
        assert_eq!(
            matches!(
                settings.prepare_screenshots(time, Some(&link)),
                CaptureAction::Save
            ),
            step == 6
        );
    }
    Ok(())
}
