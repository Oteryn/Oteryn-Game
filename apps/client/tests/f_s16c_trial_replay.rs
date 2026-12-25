//! Replay Dawnport STEP, world position, ActorVitals and General Stats payloads.
use oteryn_client::play::{PlayView, play_channel};
use oteryn_client_runtime::{cyclopedia_character::CharacterTab, raw_feature::GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::{
    CyclopediaCharacterPanel, Intent, TabExtensions, apply_result, panel_text, request,
};
use oteryn_protocol_oteryn::{
    actor_spell::decode_actor_vitals,
    world_spatial::{decode_step_result_receipt, decode_world_spatial},
};
use oteryn_renderer::TileCoord;
use oteryn_session::{AppliedDelta, CommandStatus, SessionEvent, StepDisposition, StepOutcome};

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct TrialStep {
    step: &'static [u8],
    spatial: &'static [u8],
    vitals: &'static [u8],
    stats: &'static [u8],
}

// Payloads captured on the PostgreSQL trial boundary case.
// Each record keeps the STEP reply, world position, ActorVitals and General Stats payload.
const LEVEL_NINE: &[TrialStep] = &[
    TrialStep {
        step: &[8, 1],
        spatial: &[
            10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
            239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 4, 8, 4,
            24, 14,
        ],
        vitals: &[8, 200, 1, 16, 200, 1, 24, 95, 32, 95, 40, 100],
        stats: &[
            1, 0, 25, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0,
            10, 0, 216, 9, 208, 2, 1, 200, 0, 0, 0, 95, 0, 0, 0, 6,
        ],
    },
    TrialStep {
        step: &[8, 1],
        spatial: &[
            10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
            239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 4, 8, 6,
            24, 14,
        ],
        vitals: &[8, 190, 1, 16, 190, 1, 24, 120, 32, 120, 40, 100],
        stats: &[
            1, 0, 25, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0,
            10, 0, 216, 9, 208, 2, 1, 190, 0, 0, 0, 120, 0, 0, 0, 4,
        ],
    },
];
const LEVEL_TWENTY: &[TrialStep] = &[
    TrialStep {
        step: &[8, 1],
        spatial: &[
            10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
            239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 4, 8, 4,
            24, 14,
        ],
        vitals: &[8, 19, 16, 245, 1, 24, 7, 32, 194, 3, 40, 100],
        stats: &[
            1, 240, 129, 1, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0,
            10, 0, 10, 0, 216, 9, 208, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2,
        ],
    },
    TrialStep {
        step: &[8, 1],
        spatial: &[
            10, 32, 81, 34, 235, 183, 159, 116, 69, 205, 252, 240, 171, 195, 212, 58, 162, 155,
            239, 8, 251, 192, 11, 69, 70, 145, 107, 211, 163, 147, 141, 207, 50, 191, 18, 4, 8, 6,
            24, 14,
        ],
        vitals: &[8, 19, 16, 245, 1, 24, 7, 32, 194, 3, 40, 100],
        stats: &[
            1, 240, 129, 1, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0, 0, 10, 0, 10, 0, 10, 0, 10, 0, 10, 0,
            10, 0, 10, 0, 216, 9, 208, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2,
        ],
    },
];

#[test]
fn trial_step_moves_the_actor_and_displays_new_vocation_but_level_twenty_keeps_it() -> TestResult {
    for (trace, expected_level, vocations, pools) in [
        (
            LEVEL_NINE,
            9,
            ["Knight", "Sorcerer"],
            [(200, 95, 200, 95), (190, 120, 190, 120)],
        ),
        (
            LEVEL_TWENTY,
            20,
            ["Druid", "Druid"],
            [(19, 7, 245, 450), (19, 7, 245, 450)],
        ),
    ] {
        let (link, _commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 0), 7, &[])?;
        let mut panel = CyclopediaCharacterPanel {
            tab: CharacterTab::GeneralStats,
            selected: true,
            extensions: TabExtensions {
                vocation: true,
                ..Default::default()
            },
            ..Default::default()
        };
        for (i, (step, (vocation, expected_pools))) in trace
            .iter()
            .zip(vocations.into_iter().zip(pools))
            .enumerate()
        {
            let command = u64::try_from(i)? + 1;
            let receipt = decode_step_result_receipt(step.step, false)
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(receipt.disposition, StepDisposition::Moved);
            let observation =
                decode_world_spatial(step.spatial).map_err(|error| format!("{error:?}"))?;
            view.apply(&StepOutcome {
                command_id: command,
                status: CommandStatus::Accepted,
                disposition: receipt.disposition,
                step_wait_ms: receipt.step_wait_ms,
                result_server_sequence: command * 4 - 3,
                world_spatial_delta: Some(AppliedDelta {
                    server_sequence: command * 4 - 2,
                    base_revision: command,
                    new_revision: command + 1,
                    value: observation,
                }),
                world_object_overlay_delta: None,
                gate_message_id: None,
            })?;

            outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
                server_sequence: command * 4 - 1,
                base_revision: command,
                new_revision: command + 1,
                value: decode_actor_vitals(step.vitals).map_err(|error| format!("{error:?}"))?,
            })]);
            let vitals = link.actor_vitals().ok_or("updated actor vitals")?;
            assert_eq!(
                (
                    vitals.health,
                    vitals.mana,
                    vitals.max_health,
                    vitals.max_mana
                ),
                expected_pools
            );

            request(&mut panel, Intent::Tab).ok_or("General Stats request")?;
            assert!(apply_result(
                &mut panel,
                &GatedCommandResult {
                    command_id: command + 1,
                    status: CommandStatus::Accepted,
                    server_sequence: command * 4,
                    payload: step.stats.to_vec(),
                }
            ));
            let display = panel_text(&panel);
            assert!(
                display
                    .lines()
                    .any(|line| line == format!("Vocation: {vocation}")),
                "{display}"
            );
            assert!(
                display
                    .lines()
                    .any(|line| line == format!("Level: {expected_level}")),
                "{display}"
            );
            assert_eq!(view.satellite_player(), (i32::try_from(i)? + 2, 0, 7));
        }
    }
    Ok(())
}
