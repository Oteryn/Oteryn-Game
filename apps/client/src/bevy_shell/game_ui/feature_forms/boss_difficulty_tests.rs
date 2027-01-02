use super::*;

fn open_from_bosstiary(app: &mut App) -> TestResult {
    crate::bevy_shell::game_ui::bosstiary::install(app);
    assert!(crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    ));
    app.update();
    crate::bevy_shell::game_ui::bosstiary::open_encounter_tab(app)?;
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Boss difficulty").then_some(parent.parent()))
        .ok_or("Bosstiary difficulty button")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    assert!(form_open(app, "Boss difficulty")?);
    Ok(())
}

/// Open, Preview, Start and Cancel send the typed boss, context and difficulty.
#[test]
fn boss_difficulty_buttons_map_to_their_requests() -> TestResult {
    use oteryn_client_runtime::boss_difficulty::{Reply, Request, encode_reply, encode_request};
    let (mut app, mut commands, outbox) = capable()?;
    open_from_bosstiary(&mut app)?;
    drain(&mut commands);
    let context = [1; 16];
    let boss_key = "oteryn:boss.mimar_haffar";
    let open = Request::OpenWithProgress {
        boss_key: boss_key.into(),
    };
    let window = |selected_difficulty| Reply::Window {
        context,
        boss_key: boss_key.into(),
        boss_creature_key: "oteryn:creature.mimar_haffar".into(),
        content_revision: "r1".into(),
        selected_difficulty,
        personal_highest: 4,
        unlocked_max: 5,
        maximum_difficulty: 25,
    };
    let closed = Reply::Closed { context };
    for (index, (action, wanted, reply, text)) in [
        (0, open.clone(), window(1), "Selected difficulty: 1"),
        (
            1,
            Request::Preview {
                context,
                difficulty: 3,
            },
            window(3),
            "Selected difficulty: 3",
        ),
        (
            2,
            Request::Start {
                context,
                difficulty: 3,
            },
            closed.clone(),
            "Difficulty window closed by server",
        ),
        (0, open, window(1), "Selected difficulty: 1"),
        (
            3,
            Request::Cancel { context },
            closed,
            "Difficulty window closed by server",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        set(&mut app, 0, boss_key);
        set(&mut app, 2, "3");
        click(&mut app, Some(action))?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err(format!("button {action} sent nothing").into());
        };
        assert_eq!(
            (command.capability, command.kind, command.payload),
            (
                225,
                431,
                encode_request(&wanted).map_err(|error| format!("{error:?}"))?
            ),
            "button {action}"
        );
        let sequence = u64::try_from(index)? + 1;
        outbox.bevy_boss_difficulty_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        });
        assert!(
            summary(&mut app).lines().any(|line| line == text),
            "button {action}"
        );
    }
    Ok(())
}

#[test]
fn boss_difficulty_form_renders_every_typed_refusal() -> TestResult {
    use oteryn_client_runtime::boss_difficulty::{Refusal, Reply, encode_reply};

    let (mut app, mut commands, outbox) = capable()?;
    open_from_bosstiary(&mut app)?;
    drain(&mut commands);
    for (reason, text) in [
        (
            Refusal::NoAcceptedProfile,
            "Your character has no accepted boss difficulty profile",
        ),
        (
            Refusal::ContextClosed,
            "This boss difficulty window is already closed",
        ),
        (
            Refusal::ContextMissing,
            "Open a new boss difficulty window first",
        ),
        (
            Refusal::ContentChanged,
            "Boss content changed. Open the difficulty window again",
        ),
        (
            Refusal::BossUnavailable,
            "This boss is unavailable for difficulty selection",
        ),
        (
            Refusal::ReplayConflict,
            "This action conflicts with an earlier difficulty request",
        ),
        (
            Refusal::DifficultyLocked,
            "You have not unlocked this difficulty",
        ),
        (
            Refusal::AdmissionRefused,
            "You could not enter the boss encounter",
        ),
    ] {
        for status in [
            CommandStatus::Rejected,
            CommandStatus::Accepted,
            CommandStatus::DuplicateReplay,
        ] {
            set(&mut app, 0, "oteryn:boss.mimar_haffar");
            click(&mut app, Some(0))?;
            let PlayCommand::Feature(command) = commands.try_recv()? else {
                return Err("boss difficulty command missing".into());
            };
            assert_eq!((command.capability, command.kind), (225, 431));
            outbox.bevy_boss_difficulty_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status,
                payload: encode_reply(&Reply::Refused {
                    context: None,
                    reason,
                })
                .map_err(|error| format!("{error:?}"))?,
            });
            let rendered = summary(&mut app);
            assert!(
                rendered.lines().any(|line| line == text),
                "{status:?} {reason:?}: {rendered}"
            );
        }
    }
    Ok(())
}

fn mimar_window() -> oteryn_client_runtime::boss_difficulty::Reply {
    oteryn_client_runtime::boss_difficulty::Reply::Window {
        context: [1; 16],
        boss_key: "oteryn:boss.mimar_haffar".into(),
        boss_creature_key: "oteryn:creature.mimar_haffar".into(),
        content_revision: "r1".into(),
        selected_difficulty: 1,
        personal_highest: 4,
        unlocked_max: 5,
        maximum_difficulty: 25,
    }
}

#[test]
fn boss_difficulty_start_retries_after_locked_difficulty() -> TestResult {
    retry_live_context(
        6,
        oteryn_client_runtime::boss_difficulty::Refusal::DifficultyLocked,
        "You have not unlocked this difficulty",
    )
}

#[test]
fn boss_difficulty_start_retries_after_admission_refusal() -> TestResult {
    retry_live_context(
        3,
        oteryn_client_runtime::boss_difficulty::Refusal::AdmissionRefused,
        "You could not enter the boss encounter",
    )
}

#[test]
fn boss_difficulty_cancels_after_no_accepted_profile() -> TestResult {
    use oteryn_client_runtime::boss_difficulty::{
        Refusal, Reply, Request, decode_request, encode_reply,
    };

    let (mut app, mut commands, outbox) = capable()?;
    open_from_bosstiary(&mut app)?;
    drain(&mut commands);
    let context = [1; 16];
    let boss_key = "oteryn:boss.the_primal_menace";
    set(&mut app, 0, boss_key);
    for (action, request, reply, message) in [
        (
            0,
            Request::OpenWithProgress {
                boss_key: boss_key.into(),
            },
            Reply::Window {
                context,
                boss_key: boss_key.into(),
                boss_creature_key: "oteryn:creature.the_primal_menace".into(),
                content_revision: "r1".into(),
                selected_difficulty: 0,
                personal_highest: 0,
                unlocked_max: 0,
                maximum_difficulty: 25,
            },
            "Selected difficulty: 0",
        ),
        (
            2,
            Request::Start {
                context,
                difficulty: 0,
            },
            Reply::Refused {
                context: Some(context),
                reason: Refusal::NoAcceptedProfile,
            },
            "Your character has no accepted boss difficulty profile",
        ),
        (
            3,
            Request::Cancel { context },
            Reply::Closed { context },
            "Difficulty window closed by server",
        ),
    ] {
        click(&mut app, Some(action))?;
        let PlayCommand::Feature(command) = commands
            .try_recv()
            .map_err(|error| format!("native action {action} did not send {request:?}: {error}"))?
        else {
            return Err("expected a difficulty command".into());
        };
        assert_eq!(decode_request(&command.payload), Ok(request));
        outbox.bevy_boss_difficulty_result(&accepted(
            encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        ));
        assert!(summary(&mut app).contains(message));
    }
    Ok(())
}

fn retry_live_context(
    refused_difficulty: u16,
    reason: oteryn_client_runtime::boss_difficulty::Refusal,
    message: &str,
) -> TestResult {
    use oteryn_client_runtime::boss_difficulty::{Reply, Request, decode_request, encode_reply};
    let (mut app, mut commands, outbox) = capable()?;
    open_from_bosstiary(&mut app)?;
    drain(&mut commands);
    set(&mut app, 0, "oteryn:boss.mimar_haffar");
    click(&mut app, Some(0))?;
    let PlayCommand::Feature(open) = commands.try_recv()? else {
        return Err("difficulty open missing".into());
    };
    assert!(matches!(
        decode_request(&open.payload),
        Ok(Request::OpenWithProgress { .. })
    ));
    outbox.bevy_boss_difficulty_result(&accepted(
        encode_reply(&mimar_window()).map_err(|error| format!("{error:?}"))?,
    ));

    for (sequence, difficulty, reply) in [
        (
            2,
            refused_difficulty,
            Reply::Refused {
                context: Some([1; 16]),
                reason,
            },
        ),
        (3, 2, Reply::Closed { context: [1; 16] }),
    ] {
        set(&mut app, 2, &difficulty.to_string());
        click(&mut app, Some(2))?;
        let PlayCommand::Feature(command) = commands.try_recv().map_err(|error| {
            format!("Start at difficulty {difficulty} did not send the original context: {error}")
        })?
        else {
            return Err("difficulty start missing".into());
        };
        assert_eq!(
            decode_request(&command.payload),
            Ok(Request::Start {
                context: [1; 16],
                difficulty
            })
        );
        outbox.bevy_boss_difficulty_result(&GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: CommandStatus::Accepted,
            payload: encode_reply(&reply).map_err(|error| format!("{error:?}"))?,
        });
        let rendered = summary(&mut app);
        assert!(rendered.contains(if sequence == 2 {
            message
        } else {
            "Difficulty window closed by server"
        }));
    }
    Ok(())
}

#[test]
fn boss_difficulty_reopens_for_new_bosstiary_selection() -> TestResult {
    use oteryn_client_runtime::boss_difficulty::{Request, decode_request, encode_reply};
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};

    let (mut app, mut commands, outbox) = capable()?;
    outbox.bevy_bosstiary_initialize();
    open_from_bosstiary(&mut app)?;
    let PlayCommand::Feature(catalogue) = commands.try_recv()? else {
        return Err("catalogue request missing".into());
    };
    assert_eq!(catalogue.kind, 133);
    outbox.bevy_bosstiary_result(&accepted(
        Page {
            entries: [
                ("mimar_haffar", "Mimar Haffar"),
                ("maior_domus", "Maior Domus"),
            ]
            .into_iter()
            .map(|(key, name)| Entry {
                key: format!("oteryn:creature.{key}"),
                name: name.into(),
                category: 3,
                kills: 0,
                thresholds: [5, 10, 20],
                points: [10, 30, 60],
                look: 1,
                object: false,
            })
            .collect(),
            next: None,
            points: 0,
        }
        .encode()
        .ok_or("catalogue page")?,
    ));
    set(&mut app, 0, "oteryn:boss.mimar_haffar");
    click(&mut app, Some(0))?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.kind == 431));
    outbox.bevy_boss_difficulty_result(&accepted(
        encode_reply(&mimar_window()).map_err(|error| format!("{error:?}"))?,
    ));
    assert!(summary(&mut app).contains("Boss: oteryn:boss.mimar_haffar"));
    click(&mut app, None)?;

    crate::bevy_shell::game_ui::bosstiary::pick_boss(&mut app, "Maior Domus")?;
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Boss difficulty").then_some(parent.parent()))
        .ok_or("Boss difficulty")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    assert_eq!(
        with_link(&app, |link| link.boss_encounter_panel().fields[0].clone())?,
        "oteryn:creature.maior_domus"
    );
    assert!(form_open(&app, "Boss difficulty")?);
    for action in [1, 2, 3] {
        set(&mut app, 1, "01010101010101010101010101010101");
        click(&mut app, Some(action))?;
        assert!(
            commands.try_recv().is_err(),
            "action {action} reused Mimar's context"
        );
    }
    assert!(!summary(&mut app).contains("Boss: oteryn:boss.mimar_haffar"));
    click(&mut app, Some(0))?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("difficulty open missing".into());
    };
    assert_eq!(
        decode_request(&command.payload),
        Ok(Request::OpenWithProgress {
            boss_key: "oteryn:boss.maior_domus".into(),
        })
    );
    Ok(())
}
