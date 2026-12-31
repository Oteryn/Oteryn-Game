use super::*;
use std::time::{Duration, Instant};

fn scenario(seconds: u32) -> Scenario {
    Scenario {
        steps: [
            StepKind::Login,
            StepKind::SelectCharacter,
            StepKind::AwaitAdmitted,
            StepKind::AwaitSnapshot,
            StepKind::Logout,
        ]
        .map(|kind| Step {
            kind,
            timeout_seconds: seconds,
        })
        .into(),
    }
}

fn ready(observation: &mut Observation, input: Input, available: bool) {
    observation.available[input as usize] = available;
}

#[test]
fn automation_parses_toml_and_json_scenarios() -> Result<(), &'static str> {
    let toml = r#"
        # The sample can stop at any milestone.
        [[steps]]
        kind = "login"
        timeout_seconds = 90

        [[steps]]
        timeout_seconds = 30 # independent budget
        kind = "select_character"
    "#;
    let json = r#"{"steps":[{"kind":"login","timeout_seconds":90},{"kind":"select_character","timeout_seconds":30}]}"#;
    let parsed = Scenario::parse(toml, "toml")?;
    assert_eq!(parsed, Scenario::parse(json, "json")?);
    assert_eq!(
        parsed.steps,
        [
            Step {
                kind: StepKind::Login,
                timeout_seconds: 90
            },
            Step {
                kind: StepKind::SelectCharacter,
                timeout_seconds: 30
            },
        ],
    );
    assert_eq!(
        Scenario::parse("steps = []", "toml")?,
        Scenario::parse(r#"{"steps":[]}"#, "json")?
    );
    Ok(())
}

#[test]
fn automation_rejects_invalid_steps_and_budgets() {
    for source in [
        "",
        r#"{"steps":[{"kind":"login"}]}"#,
        r#"{"steps":[{"kind":"logout","timeout_seconds":1}]}"#,
        r#"{"steps":[{"kind":"move","timeout_seconds":1}]}"#,
        r#"{"steps":[{"kind":"login","timeout_seconds":0}]}"#,
        r#"{"steps":[{"kind":"login","timeout_seconds":1,"password":"invalid"}]}"#,
    ] {
        assert!(Scenario::parse(source, "json").is_err());
    }
    for source in [
        "",
        "[[steps]]\nkind = \"login\"\nkind = \"login\"\ntimeout_seconds = 30",
        "[[steps]]\nkind = \"login\"\ntimeout_seconds = -1",
        "[[steps]]\nkind = \"login\"\ntimeout_seconds = 0",
        "steps = []\n[[steps]]\nkind = \"login\"\ntimeout_seconds = 30",
    ] {
        assert!(Scenario::parse(source, "toml").is_err());
    }
}

#[test]
fn automation_drives_controls_once_and_waits_for_owner_milestones() {
    let start = Instant::now();
    let mut driver = Driver::new(scenario(90), start);
    let mut observation = Observation::default();
    for input in [Input::OpenLogin, Input::SubmitLogin, Input::ChooseRoute] {
        ready(&mut observation, input, true);
        assert_eq!(
            driver.advance(start, &observation),
            Transition::Activate(input)
        );
        assert_eq!(driver.advance(start, &observation), Transition::Wait);
        ready(&mut observation, input, false);
    }

    ready(&mut observation, Input::PlayCharacter, true);
    assert_eq!(driver.advance(start, &observation), Transition::Wait);
    observation.oauth_received = true;
    assert_eq!(
        driver.advance(start, &observation),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Login
        },
    );
    assert_eq!(
        driver.advance(start, &observation),
        Transition::Activate(Input::PlayCharacter)
    );
    ready(&mut observation, Input::PlayCharacter, false);
    assert_eq!(driver.advance(start, &observation), Transition::Wait);
    observation.character_selected = true;
    assert_eq!(
        driver.advance(start, &observation),
        Transition::StepOk {
            index: 2,
            kind: StepKind::SelectCharacter
        },
    );
    assert_eq!(driver.advance(start, &observation), Transition::Wait);
    observation.admitted = true;
    assert_eq!(
        driver.advance(start, &observation),
        Transition::StepOk {
            index: 3,
            kind: StepKind::AwaitAdmitted
        },
    );
    assert_eq!(driver.advance(start, &observation), Transition::Wait);
    observation.snapshot_committed = true;
    assert_eq!(
        driver.advance(start, &observation),
        Transition::StepOk {
            index: 4,
            kind: StepKind::AwaitSnapshot
        },
    );
    for input in [Input::RequestLogout, Input::ConfirmLogout] {
        ready(&mut observation, input, true);
        assert_eq!(
            driver.advance(start, &observation),
            Transition::Activate(input)
        );
        assert_eq!(driver.advance(start, &observation), Transition::Wait);
        ready(&mut observation, input, false);
    }
    observation.logged_out = true;
    assert_eq!(
        driver.advance(start, &observation),
        Transition::StepOk {
            index: 5,
            kind: StepKind::Logout
        },
    );
    assert_eq!(driver.advance(start, &observation), Transition::Finished);
}

#[test]
fn automation_enforces_a_fresh_deadline_per_step_and_reports_failures() {
    let start = Instant::now();
    let mut driver = Driver::new(scenario(10), start);
    let mut observation = Observation {
        oauth_received: true,
        ..Observation::default()
    };
    ready(&mut observation, Input::PlayCharacter, true);
    assert_eq!(
        driver.advance(start + Duration::from_secs(9), &observation),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Login
        },
    );
    assert_eq!(
        driver.advance(start + Duration::from_secs(10), &observation),
        Transition::Activate(Input::PlayCharacter),
    );
    assert_eq!(
        driver.advance(start + Duration::from_secs(18), &observation),
        Transition::Wait
    );
    observation.character_selected = true;
    assert_eq!(
        driver.advance(start + Duration::from_secs(19), &observation),
        Transition::Failed {
            index: 2,
            kind: Some(StepKind::SelectCharacter),
            reason: "timeout"
        },
    );

    let mut driver = Driver::new(scenario(10), start);
    observation.failure = Some("admission_failed");
    assert_eq!(
        driver.advance(start, &observation),
        Transition::Failed {
            index: 1,
            kind: Some(StepKind::Login),
            reason: "admission_failed"
        },
    );
}

#[test]
fn automation_empty_scenario_finishes_when_the_login_dialog_is_ready() {
    let start = Instant::now();
    let mut driver = Driver::new(Scenario { steps: vec![] }, start);
    let mut observation = Observation::default();
    assert_eq!(driver.advance(start, &observation), Transition::Wait);
    ready(&mut observation, Input::OpenLogin, true);
    assert_eq!(
        driver.advance(start, &observation),
        Transition::Activate(Input::OpenLogin)
    );
    ready(&mut observation, Input::SubmitLogin, true);
    assert_eq!(driver.advance(start, &observation), Transition::Finished);
}

#[test]
fn automation_accepts_the_one_tile_move_only_between_snapshot_and_logout() {
    let ordered = r#"{"steps":[
        {"kind":"login","timeout_seconds":1},{"kind":"select_character","timeout_seconds":1},
        {"kind":"await_admitted","timeout_seconds":1},{"kind":"await_snapshot","timeout_seconds":1},
        {"kind":"move_one_tile","timeout_seconds":1},{"kind":"logout","timeout_seconds":1}]}"#;
    assert!(Scenario::parse(ordered, "json").is_ok());
    for source in [
        r#"{"steps":[{"kind":"login","timeout_seconds":1},{"kind":"move_one_tile","timeout_seconds":1}]}"#,
        r#"{"steps":[{"kind":"login","timeout_seconds":1},{"kind":"select_character","timeout_seconds":1},
            {"kind":"await_admitted","timeout_seconds":1},{"kind":"await_snapshot","timeout_seconds":1},
            {"kind":"logout","timeout_seconds":1},{"kind":"move_one_tile","timeout_seconds":1}]}"#,
    ] {
        assert!(Scenario::parse(source, "json").is_err());
    }
    let toml = "[[steps]]\nkind = \"move_one_tile\"\ntimeout_seconds = 30";
    assert_eq!(
        Scenario::parse(toml, "toml"),
        Err("scenario steps must follow the login-to-logout order")
    );
}

fn move_driver(start: Instant) -> Driver {
    Driver::new(
        Scenario {
            steps: vec![Step {
                kind: StepKind::MoveOneTile,
                timeout_seconds: 10,
            }],
        },
        start,
    )
}

fn replies(count: u64, accepted_move: bool) -> Observation {
    Observation {
        move_replies: MoveReplies {
            count,
            accepted_move,
        },
        ..Observation::default()
    }
}

#[test]
fn automation_move_passes_only_on_a_new_accepted_server_reply() {
    let start = Instant::now();
    // A reply that predates the step never counts, even when it moved.
    let mut driver = move_driver(start);
    assert_eq!(
        driver.advance(start, &replies(3, true)),
        Transition::Move(0)
    );
    assert_eq!(driver.advance(start, &replies(3, true)), Transition::Wait);
    assert_eq!(
        driver.advance(start, &replies(4, true)),
        Transition::StepOk {
            index: 1,
            kind: StepKind::MoveOneTile
        },
    );
    assert_eq!(
        driver.advance(start, &replies(4, true)),
        Transition::Finished
    );
}

#[test]
fn automation_move_goes_on_after_a_press_that_was_never_sent() {
    let start = Instant::now();
    let mut driver = move_driver(start);
    let none = replies(0, false);
    assert_eq!(driver.advance(start, &none), Transition::Move(0));
    driver.moved(StepPress::Held);
    assert_eq!(driver.advance(start, &none), Transition::Move(0));
    driver.moved(StepPress::Blocked);
    assert_eq!(driver.advance(start, &none), Transition::Move(1));
    driver.moved(StepPress::Sent);
    assert_eq!(driver.advance(start, &none), Transition::Wait);
    assert_eq!(
        driver.advance(start, &replies(1, false)),
        Transition::Move(2)
    );
}

#[test]
fn automation_move_tries_each_direction_after_a_reply_then_fails() {
    let start = Instant::now();
    let mut driver = move_driver(start);
    for direction in 0..MOVE_DIRECTIONS {
        let count = u64::from(direction);
        assert_eq!(
            driver.advance(start, &replies(count, false)),
            Transition::Move(direction)
        );
        // No second step before the server answered the first.
        assert_eq!(
            driver.advance(start, &replies(count, false)),
            Transition::Wait
        );
    }
    assert_eq!(
        driver.advance(start, &replies(u64::from(MOVE_DIRECTIONS), false)),
        Transition::Failed {
            index: 1,
            kind: Some(StepKind::MoveOneTile),
            reason: "move_not_accepted"
        },
    );

    let mut driver = move_driver(start);
    assert_eq!(
        driver.advance(start, &replies(0, false)),
        Transition::Move(0)
    );
    assert_eq!(
        driver.advance(start + Duration::from_secs(10), &replies(0, false)),
        Transition::Failed {
            index: 1,
            kind: Some(StepKind::MoveOneTile),
            reason: "timeout"
        },
    );
}

#[test]
fn automation_accepts_repeated_moves_and_waits_only_in_the_world() {
    let source = |kinds: &[&str]| {
        let steps = kinds
            .iter()
            .map(|kind| format!(r#"{{"kind":"{kind}","timeout_seconds":1}}"#))
            .collect::<Vec<_>>();
        format!(r#"{{"steps":[{}]}}"#, steps.join(","))
    };
    let entry = [
        "login",
        "select_character",
        "await_admitted",
        "await_snapshot",
    ];
    for world in [
        vec!["move_one_tile", "wait", "move_one_tile", "wait", "logout"],
        vec!["wait", "wait"],
        vec!["survey", "logout"],
    ] {
        let kinds = [entry.as_slice(), &world].concat();
        assert!(Scenario::parse(&source(&kinds), "json").is_ok());
    }
    for kinds in [
        vec!["wait"],
        vec!["survey"],
        vec!["login", "wait"],
        [entry.as_slice(), &["logout", "wait"]].concat(),
        [entry.as_slice(), &["logout", "logout"]].concat(),
        [entry.as_slice(), &["wait", "login"]].concat(),
    ] {
        assert!(Scenario::parse(&source(&kinds), "json").is_err());
    }
}

#[test]
fn automation_wait_ends_after_its_time_or_on_a_session_failure() {
    let start = Instant::now();
    let wait = || {
        let steps = vec![Step {
            kind: StepKind::Wait,
            timeout_seconds: 10,
        }];
        Driver::new(Scenario { steps }, start)
    };
    let mut driver = wait();
    let mut observation = Observation::default();
    assert_eq!(
        driver.advance(start + Duration::from_secs(9), &observation),
        Transition::Wait
    );
    assert_eq!(
        driver.advance(start + Duration::from_secs(10), &observation),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Wait
        },
    );
    observation.failure = Some("session_ended");
    assert_eq!(
        wait().advance(start + Duration::from_secs(10), &observation),
        Transition::Failed {
            index: 1,
            kind: Some(StepKind::Wait),
            reason: "session_ended"
        },
    );
}

#[test]
fn automation_survey_ends_with_its_checks_or_after_its_time() {
    let start = Instant::now();
    let survey = || {
        let steps = vec![Step {
            kind: StepKind::Survey,
            timeout_seconds: 10,
        }];
        Driver::new(Scenario { steps }, start)
    };
    let done = Observation {
        surveyed: true,
        ..Observation::default()
    };
    assert_eq!(
        survey().advance(start + Duration::from_secs(1), &done),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Survey
        },
    );
    let mut driver = survey();
    let observation = Observation::default();
    assert_eq!(
        driver.advance(start + Duration::from_secs(9), &observation),
        Transition::Wait
    );
    assert_eq!(
        driver.advance(start + Duration::from_secs(10), &observation),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Survey
        },
    );
}

#[test]
fn automation_repeated_moves_each_need_a_new_reply_and_turn_the_first_direction() {
    let start = Instant::now();
    let steps = (0..5)
        .map(|_| Step {
            kind: StepKind::MoveOneTile,
            timeout_seconds: 10,
        })
        .collect();
    let mut driver = Driver::new(Scenario { steps }, start);
    for (index, direction) in [0, 1, 2, 3, 0].into_iter().enumerate() {
        let count = index as u64;
        // The previous step's accepted reply does not complete this one.
        let before = replies(count, count > 0);
        assert_eq!(driver.advance(start, &before), Transition::Move(direction));
        assert_eq!(driver.advance(start, &before), Transition::Wait);
        assert_eq!(
            driver.advance(start, &replies(count + 1, true)),
            Transition::StepOk {
                index: index + 1,
                kind: StepKind::MoveOneTile
            },
        );
    }
}

#[test]
fn automation_passes_login_when_quick_login_skips_the_pickers() {
    let start = Instant::now();
    let mut driver = Driver::new(scenario(90), start);
    let mut observation = Observation {
        oauth_received: true,
        ..Observation::default()
    };
    ready(&mut observation, Input::SubmitLogin, true);
    assert_eq!(
        driver.advance(start, &observation),
        Transition::Activate(Input::SubmitLogin)
    );
    observation = Observation {
        oauth_received: true,
        character_selected: true,
        admitted: true,
        ..Observation::default()
    };
    for (index, kind) in [
        (1, StepKind::Login),
        (2, StepKind::SelectCharacter),
        (3, StepKind::AwaitAdmitted),
    ] {
        assert_eq!(
            driver.advance(start, &observation),
            Transition::StepOk { index, kind }
        );
    }
}

#[test]
fn automation_survey_out_of_time_waits_for_the_item_to_be_put_back() {
    let start = Instant::now();
    let end = start + Duration::from_secs(10);
    let survey = || {
        let steps = vec![Step {
            kind: StepKind::Survey,
            timeout_seconds: 10,
        }];
        Driver::new(Scenario { steps }, start)
    };
    let restoring = Observation {
        restoring: true,
        ..Observation::default()
    };
    let mut driver = survey();
    assert_eq!(driver.advance(end, &restoring), Transition::Wait);
    assert_eq!(
        driver.advance(end + Duration::from_secs(1), &Observation::default()),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Survey
        },
    );
    let mut driver = survey();
    assert_eq!(driver.advance(end, &restoring), Transition::Wait);
    assert_eq!(
        driver.advance(end + super::driver::RESTORE_GRACE, &restoring),
        Transition::Failed {
            index: 1,
            kind: Some(StepKind::Survey),
            reason: "item_not_put_back"
        },
    );
}

#[test]
fn automation_asks_for_the_logout_again_after_a_refusal_or_a_closed_question() {
    let start = Instant::now();
    let scenario = Scenario {
        steps: vec![Step {
            kind: StepKind::Logout,
            timeout_seconds: 30,
        }],
    };
    let mut driver = Driver::new(scenario, start);
    let mut observation = Observation::default();
    // The server refuses the first logout, the second question closes, the third is accepted.
    for (round, answered) in [true, false, true].into_iter().enumerate() {
        let now = start + LOGOUT_ROUND * u32::try_from(round).unwrap_or_default();
        ready(&mut observation, Input::RequestLogout, true);
        assert_eq!(
            driver.advance(now, &observation),
            Transition::Activate(Input::RequestLogout),
            "round {round}"
        );
        assert_eq!(driver.advance(now, &observation), Transition::Wait);
        if answered {
            ready(&mut observation, Input::RequestLogout, false);
            ready(&mut observation, Input::ConfirmLogout, true);
            assert_eq!(
                driver.advance(now, &observation),
                Transition::Activate(Input::ConfirmLogout),
                "round {round}"
            );
            ready(&mut observation, Input::ConfirmLogout, false);
        }
        let soon = now + Duration::from_secs(1);
        ready(&mut observation, Input::RequestLogout, true);
        assert_eq!(driver.advance(soon, &observation), Transition::Wait);
    }
    observation.logged_out = true;
    assert_eq!(
        driver.advance(start + LOGOUT_ROUND * 3, &observation),
        Transition::StepOk {
            index: 1,
            kind: StepKind::Logout
        },
    );
}

const LOGOUT_ROUND: Duration = Duration::from_secs(4);
