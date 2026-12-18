//! W21 row 303 captured on the compiled Thais and Ahau regions after PostgreSQL readback.
//! The capture contains the command payloads and their decoded envelope metadata from the live node.
use crate::combat_input::PlayCommand;
use crate::play::{FeatureForm, play_channel};
use oteryn_client_runtime::{
    boss_difficulty::{Refusal, Reply},
    raw_feature::{CommandStatus, GatedCommandResult},
};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use serde::Deserialize;

#[derive(Deserialize)]
struct Capture {
    scenario: String,
    selected_capabilities: Vec<u32>,
    boss_key: String,
    difficulty: u16,
    exchanges: [Exchange; 5],
}

#[derive(Deserialize)]
struct Exchange {
    step: String,
    capability: u32,
    command_type: u32,
    request: Vec<u8>,
    command_id: u64,
    server_sequence: u64,
    status: u32,
    reply: Vec<u8>,
}

#[test]
fn w21_recorded_wire_reaches_native_difficulty_controls() -> Result<(), Box<dyn std::error::Error>>
{
    let capture: Capture = serde_json::from_str(include_str!("w21_difficulty.json"))?;
    assert_eq!(capture.scenario, "W21.full");
    assert!(capture.selected_capabilities.contains(&117));
    assert!(capture.selected_capabilities.contains(&225));

    let (mut link, mut commands, mut outbox) = play_channel();
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Boss difficulty")
        .ok_or("boss difficulty form missing")?;
    let open_key = [NormalizedInputEvent::Key {
        code: KeyCode::new(28)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    }];
    assert!(link.boss_difficulty_input(&open_key));
    let initial = link.feature_form_view(form);
    assert!(initial.open);
    assert_eq!(initial.buttons, ["Open", "Preview", "Start", "Cancel"]);
    let mut fields = initial.fields;
    fields[0] = capture.boss_key.clone();
    link.feature_form_submit(form, 0, fields.clone());
    assert!(
        commands.try_recv().is_err(),
        "command before capability selection"
    );
    outbox.boss_difficulty_initialize(true, capture.selected_capabilities.contains(&492));

    let preview_request = capture.exchanges[1].request.clone();
    let mut retained_fields = None;
    let mut opened_context = None;
    for ((action, step), exchange) in [
        (0, "open"),
        (1, "preview"),
        (2, "start"),
        (3, "cancel"),
        (1, "fresh-preview"),
    ]
    .into_iter()
    .zip(capture.exchanges)
    {
        if step == "fresh-preview" {
            assert!(commands.try_recv().is_err());
            (link, commands, outbox) = play_channel();
            outbox.boss_difficulty_initialize(true, capture.selected_capabilities.contains(&492));
            assert!(link.boss_difficulty_input(&open_key));
            fields = retained_fields.take().ok_or("preview context missing")?;
        }
        assert_eq!(exchange.step, step);
        link.feature_form_submit(form, action, fields);
        assert_eq!((exchange.capability, exchange.command_type), (225, 431));
        if step == "fresh-preview" {
            // The current form owns its context. Transcribed fields from the old
            // session cannot submit a stale preview. Replay the server refusal below.
            assert_eq!(exchange.request, preview_request);
            assert!(commands.try_recv().is_err());
            assert!(!link.feature_form_view(form).pending);
            assert_eq!(link.boss_difficulty_panel().context, None);
        } else {
            let PlayCommand::Feature(command) = commands.try_recv()? else {
                return Err(format!("{step}: expected feature command").into());
            };
            assert_eq!((command.capability, command.kind), (225, 431));
            assert_eq!(
                (command.capability, command.kind),
                (exchange.capability, exchange.command_type)
            );
            assert_eq!(command.payload, exchange.request, "{step}");
            assert!(link.feature_form_view(form).pending, "{step}");
        }
        assert_eq!(exchange.status, CommandStatus::Accepted as u32);
        outbox.boss_difficulty_result(&GatedCommandResult {
            command_id: exchange.command_id,
            server_sequence: exchange.server_sequence,
            status: CommandStatus::Accepted,
            payload: exchange.reply,
        });

        let view = link.feature_form_view(form);
        assert!(!view.pending, "{step}");
        let panel = link.boss_difficulty_panel();
        fields = view.fields;
        match step {
            "open" => {
                let Some(Reply::Window {
                    context,
                    boss_key,
                    selected_difficulty,
                    maximum_difficulty,
                    ..
                }) = panel.reply
                else {
                    return Err("open: expected window".into());
                };
                assert_eq!(boss_key, capture.boss_key);
                assert_ne!(context, [0; 16]);
                opened_context = Some(context);
                assert_ne!(selected_difficulty, capture.difficulty);
                assert_eq!(fields[2], selected_difficulty.to_string());
                assert!(
                    view.text
                        .contains(&format!("Difficulty 0-{maximum_difficulty}"))
                );
                assert_eq!(fields[0], capture.boss_key);
                assert_eq!(fields[1].len(), 32);
                fields[2] = capture.difficulty.to_string();
            }
            "preview" => {
                assert!(matches!(
                    panel.reply,
                    Some(Reply::Window { context, selected_difficulty, .. })
                        if Some(context) == opened_context && selected_difficulty == capture.difficulty
                ));
                assert_eq!(fields[2], capture.difficulty.to_string());
                assert!(
                    view.text
                        .contains(&format!("Selected difficulty: {}", capture.difficulty))
                );
                retained_fields = Some(fields.clone());
            }
            "start" => {
                assert_eq!(panel.context, opened_context);
                assert!(matches!(
                    panel.reply,
                    Some(Reply::Window { context, selected_difficulty, .. })
                        if Some(context) == opened_context && selected_difficulty == capture.difficulty
                ));
                let refusal = "Your character has no accepted boss difficulty profile";
                assert_eq!(panel.feedback, Some(refusal));
                assert!(view.text.contains(refusal));
                assert_eq!(Some(&fields), retained_fields.as_ref());
            }
            "cancel" => {
                assert!(
                    matches!(panel.reply, Some(Reply::Closed { context }) if Some(context) == opened_context)
                );
                assert!(fields[1].is_empty());
                assert!(view.text.contains("Difficulty window closed by server"));
            }
            "fresh-preview" => {
                assert_eq!(
                    panel.reply,
                    Some(Reply::Refused {
                        context: opened_context,
                        reason: Refusal::ContextMissing,
                    })
                );
                assert!(fields[1].is_empty());
                assert!(
                    view.text
                        .contains("Open a new boss difficulty window first")
                );
            }
            _ => return Err("unexpected recorded step".into()),
        }
    }
    assert!(commands.try_recv().is_err());
    Ok(())
}
