use super::*;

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
