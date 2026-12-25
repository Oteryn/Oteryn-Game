#[derive(Clone, Copy)]
enum FastExerciseCase {
    Live,
    Start,
    End,
    Limit,
}

impl FastExerciseCase {
    fn start(self) -> i64 {
        match self {
            Self::Start => 1_731_369_600 - 4,
            Self::Limit => 1_731_887_999 - 125,
            Self::Live | Self::End => 1_731_887_999 - 4,
        }
    }
}

#[test]
fn fast_exercise_postgres_live_cadence_preserves_gain_per_charge() -> TestResult {
    scenario(ExerciseCase::FastExercise(FastExerciseCase::Live), None)
}

#[test]
fn fast_exercise_postgres_catchup_uses_each_ticks_utc_window() -> TestResult {
    scenario(ExerciseCase::FastExercise(FastExerciseCase::Start), None)?;
    scenario(ExerciseCase::FastExercise(FastExerciseCase::End), None)
}

#[test]
fn fast_exercise_postgres_catchup_keeps_the_thirty_tick_limit() -> TestResult {
    scenario(ExerciseCase::FastExercise(FastExerciseCase::Limit), None)
}

async fn prove_fast_exercise(
    case: FastExerciseCase,
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: UseCommand,
    items: &SessionItemView,
    started_at: u64,
) -> TestResult {
    let cases: &[(u64, u8, u8, u32)] = match case {
        FastExerciseCase::Live => &[
            (1, 2, 1, 500),
            (2, 2, 1, 499),
            (4, 2, 1, 497),
            (5, 2, 1, 496),
            (7, 3, 2, 495),
        ],
        FastExerciseCase::Start | FastExerciseCase::End => &[(7, 3, 2, 495)],
        FastExerciseCase::Limit => &[(65, 2, 1, 470)],
    };
    for &(seconds, operation, disposition, charges) in cases {
        owner.states.test_owner_time.store(
            started_at + seconds * 1_000_000 + 1,
            std::sync::atomic::Ordering::Relaxed,
        );
        let utc = case.start() + i64::try_from(seconds)?;
        let _clock = test_clock::set(oteryn_gameplay_foundation::scheduled_events::content_schedule().clone(), utc);
        let status = boxed_training_command(
            owner, admitted, UseCommand { command_id: seconds + 1, ..command },
            COMMAND_TYPE_EXERCISE_TRAINING, &[8, operation], Some(items),
        ).await.ok_or("fast exercise reply")?;
        assert_eq!((status.disposition, status.charges), (disposition, charges));
    }

    let tries: i64 = sqlx::query_scalar("SELECT sword_tries FROM game_character_build_state")
        .fetch_one(&harness.pool).await?;
    if matches!(case, FastExerciseCase::Limit) {
        assert_eq!(tries, 30 * 7);
    } else {
        let stored: i32 = sqlx::query_scalar(
            "SELECT charges FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!((stored, tries), (495, 5 * 7));
    }
    Ok(())
}
