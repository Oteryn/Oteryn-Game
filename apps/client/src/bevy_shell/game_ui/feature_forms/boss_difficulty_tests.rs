use super::*;

fn open_from_bosstiary(app: &mut App) -> TestResult {
    crate::bevy_shell::game_ui::bosstiary::install(app);
    assert!(crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    ));
    app.update();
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
