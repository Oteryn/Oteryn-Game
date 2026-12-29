//! The start of exercise training from its window, over a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::input_focus::InputFocus;
use oteryn_session::property_services::loop_training::{
    self as wire, CAPABILITY_TRAINING_V1, COMMAND_TYPE_EXERCISE_TRAINING, ExerciseIntent,
    TrainingResult,
};

fn field(app: &mut App, index: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Field)>()
        .iter(world)
        .find_map(|(entity, field)| (field.0 == index).then_some(entity))
}

fn start(played: &mut Played) -> TestResult<ExerciseIntent> {
    played.press("Start")?;
    let payload = played.sent(COMMAND_TYPE_EXERCISE_TRAINING)?;
    Ok(wire::decode_exercise_training(&payload).map_err(fault)?)
}

/// `loop_training/wire.rs` of the dispatch starts the training and refuses a second start while
/// it runs.
#[test]
fn a_start_names_weapon_and_dummy_and_a_refused_one_keeps_the_charges() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut running = false;
            let mut played =
                Played::new(size, &[6, CAPABILITY_TRAINING_V1], &[], move |kind, _| {
                    if kind != COMMAND_TYPE_EXERCISE_TRAINING {
                        return Ok(Answer::reject(Vec::new()));
                    }
                    if std::mem::replace(&mut running, true) {
                        let refused = wire::encode_training_result(TrainingResult::REFUSED);
                        return Ok(Answer::reject(refused.map_err(fault)?));
                    }
                    let started = wire::encode_training_result(TrainingResult {
                        disposition: 1,
                        revision: 5,
                        pool_seconds: 0,
                        charges: 499,
                    });
                    Ok(Answer::accept(started.map_err(fault)?))
                })?;
            played.client.wait("training in this session", |app| {
                Live::play(app).is_some_and(|play| play.link.training_panel().selected)
            })?;
            played
                .client
                .app
                .world_mut()
                .resource_mut::<InputFocus>()
                .clear();
            played.client.press_chord("CTRL+ALT+N")?;
            for (index, name, value) in [
                (1, "the exercise weapon", "300"),
                (2, "the exercise dummy", "7"),
            ] {
                played
                    .client
                    .option_type(name, |app| field(app, index), value)?;
            }

            let wanted = ExerciseIntent::Start {
                weapon: 300.try_into()?,
                dummy: 7.try_into()?,
            };
            assert_eq!(start(&mut played)?, wanted);
            played.reads("Exercise training is running")?;
            played.reads("Remaining charges: 499")?;

            assert_eq!(start(&mut played)?, wanted);
            played.reads("The server refused the training request")?;
            played.reads("Remaining charges: 499")?;
        }
        Ok(())
    })
}
