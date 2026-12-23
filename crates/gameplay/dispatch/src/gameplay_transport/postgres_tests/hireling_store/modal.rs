use super::*;
use oteryn_protocol_oteryn::server_modal::{
    Answer, COMMAND_TYPE_HIRELING_STORE_SELECTION, COMMAND_TYPE_SERVER_MODAL_ANSWER, Dialog, Reply,
    input::{InputAnswer, decode_reply_with_input},
};
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;

#[test]
fn server_modal_hireling_store_selection_dispatches_cancel_rename_and_sex_once() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("modal-hireling-store", || {
        super::scenario(Case::Modal)
    })
}

#[test]
fn server_modal_hireling_rename_lost_debit_answer_recovers_original_command_postgres() -> TestResult
{
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "modal-hireling-rename-lost",
        || super::scenario(Case::ModalRenameLost),
    )
}

#[test]
fn server_modal_hireling_checkout_read_refusal_allows_retry_and_cancel_postgres() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    for input in [true, false] {
        super::super::kill_reward_e2e_fixtures::scenario_thread::run(
            "modal-hireling-read",
            move || super::scenario(Case::ModalReadRefusal { input }),
        )?;
    }
    Ok(())
}

pub(super) async fn read_refusal(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    ledger: &Arc<SyncMutex<Ledger>>,
    input: bool,
) -> TestResult {
    bind_actor(owner, admitted).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut next = admitted.continuity.next_command_id;
    let serving = async {
        serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
    };
    let playing = async move {
        for (seed, cancel) in [(74, true), (75, false)] {
            let (_, payload) = command(seed, 25437, 120, None)?;
            let (status, payload) = exchange(
                &mut client,
                &mut next,
                (COMMAND_TYPE_HIRELING_STORE_SELECTION, payload),
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            let reply = if input {
                let (reply, dialog_input) = decode_reply_with_input(&payload).map_err(debug)?;
                assert!(dialog_input.is_none());
                reply
            } else {
                Reply::decode(&payload).map_err(debug)?
            };
            let Reply::Dialog(dialog) = reply else {
                return Err("Hireling selection dialog".into());
            };
            let select = Answer {
                dialog_id: dialog.id,
                button_id: 1,
                choice_id: Some(dialog.choices.first().ok_or("Hireling choice")?.0),
            };
            let answer_command = |answer: Answer| -> TestResult<(u32, Vec<u8>)> {
                let payload = if input {
                    InputAnswer {
                        answer,
                        value: None,
                        dont_show_again: false,
                    }
                    .encode()
                } else {
                    answer.encode()
                };
                Ok((COMMAND_TYPE_SERVER_MODAL_ANSWER, payload.map_err(debug)?))
            };

            // Fail the reservation lookup inside checkout, before the transaction or
            // the Platform debit can commit. The modal's Hireling list uses another table.
            sqlx::query(
                "ALTER TABLE game_hireling_store_reservations RENAME TO unavailable_reservations",
            )
            .execute(&harness.pool)
            .await?;
            let refused = exchange(&mut client, &mut next, answer_command(select)?).await;
            sqlx::query(
                "ALTER TABLE unavailable_reservations RENAME TO game_hireling_store_reservations",
            )
            .execute(&harness.pool)
            .await?;
            assert_eq!(refused?, (CommandStatus::Rejected, Vec::new()));
            assert_eq!(ledger.lock().map_err(debug)?.debits, 1);
            assert_eq!(
                count(harness, "SELECT count(*) FROM store_purchase_requests").await?,
                1
            );

            let next_answer = if cancel {
                Answer {
                    button_id: 2,
                    choice_id: None,
                    ..select
                }
            } else {
                select
            };
            let (status, payload) =
                exchange(&mut client, &mut next, answer_command(next_answer)?).await?;
            assert_eq!(
                status,
                CommandStatus::Accepted,
                "cancel={cancel}, input={input}"
            );
            assert_eq!(
                Reply::decode(&payload).map_err(debug)?,
                Reply::Answered(next_answer)
            );
            assert_eq!(
                ledger.lock().map_err(debug)?.debits,
                if cancel { 1 } else { 2 }
            );
        }
        let sex: i16 = sqlx::query_scalar("SELECT sex FROM game_house_hirelings")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(sex, 2);
        client.shutdown().await?;
        eprintln!("HIRELING_MODAL_READ_REFUSAL_POSTGRES_EXECUTED input={input}");
        Ok(())
    };
    let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, playing)
    })
    .await?;
    result
}

async fn bind_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    bind_modal_actor(owner, *admitted).await?;
    Ok(())
}

pub(super) async fn scenario(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Arc<SyncMutex<Ledger>>,
    rename_loss: bool,
) -> TestResult {
    bind_actor(owner, admitted).await?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut next = admitted.continuity.next_command_id;
    let game_session = admitted.game_session_id;
    let serving = async {
        let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let playing = async move {
        let (_, missing_name) = command(69, 25438, 250, None)?;
        assert_eq!(
            exchange(&mut client, &mut next, (6196, missing_name)).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        for (seed, offer, price, name) in [(70, 25438, 250, Some("Morgan")), (71, 25437, 120, None)]
        {
            let custom = name.map(|name| wire::StoreHirelingCustomization {
                hireling_id: None,
                name: Some(name.into()),
                sex: None,
            });
            let (_, payload) = command(seed, offer, price, custom)?;
            let result = exchange(&mut client, &mut next, (6196, payload.clone())).await?;
            assert_eq!(result.0, CommandStatus::Accepted);
            let Reply::Dialog(dialog) = Reply::decode(&result.1).map_err(debug)? else {
                return Err("selection dialog".into());
            };
            let expected = Dialog {
                id: dialog.id,
                title: "Choose a Hireling".into(),
                message: "Select a hireling below".into(),
                choices: vec![(
                    1,
                    if name.is_some() {
                        "#1 - Alex Moon"
                    } else {
                        "#1 - Morgan"
                    }
                    .into(),
                )],
                buttons: vec![(1, "Select".into()), (2, "Cancel".into())],
                default_button: None,
                cancel_button: Some(2),
                image: None,
            };
            assert_eq!(result.1, Reply::Dialog(expected).encode()?);
            assert_eq!(dialog.title, "Choose a Hireling");
            assert_eq!(dialog.choices.len(), 1);
            let repeated = exchange(&mut client, &mut next, (6196, payload)).await?;
            assert_eq!(repeated.1, result.1);
            let queried = exchange(&mut client, &mut next, (736, Vec::new())).await?;
            assert_eq!(queried.1, result.1);
            assert!(dialog.choices[0].1.contains(if name.is_some() {
                "Alex Moon"
            } else {
                "Morgan"
            }));
            assert_eq!(
                ledger.lock().expect("ledger").debits,
                if name.is_some() { 1 } else { 2 }
            );
            let answer = Answer {
                dialog_id: dialog.id,
                button_id: 1,
                choice_id: Some(dialog.choices[0].0),
            };
            let invalid = Answer {
                choice_id: Some(99),
                ..answer
            };
            assert_eq!(
                exchange(
                    &mut client,
                    &mut next,
                    (737, invalid.encode().map_err(debug)?)
                )
                .await?
                .0,
                CommandStatus::Rejected
            );
            for _ in 0..2 {
                let result = exchange(
                    &mut client,
                    &mut next,
                    (737, answer.encode().map_err(debug)?),
                )
                .await?;
                assert_eq!(result.0, CommandStatus::Accepted);
                assert_eq!(
                    Reply::decode(&result.1).map_err(debug)?,
                    Reply::Answered(answer)
                );
            }
            let result = exchange(&mut client, &mut next, (736, Vec::new())).await?;
            let Reply::Dialog(receipt) = Reply::decode(&result.1).map_err(debug)? else {
                return Err("purchase result dialog".into());
            };
            assert_eq!(receipt.message, "The purchase is complete.");
            let close = Answer {
                dialog_id: receipt.id,
                button_id: 1,
                choice_id: None,
            };
            assert_eq!(
                exchange(
                    &mut client,
                    &mut next,
                    (737, close.encode().map_err(debug)?)
                )
                .await?
                .0,
                CommandStatus::Accepted
            );
        }
        let state: (String, i16) = sqlx::query_as("SELECT name,sex FROM game_house_hirelings")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(state, ("Morgan".into(), 2));
        assert_eq!(ledger.lock().expect("ledger").debits, 3);
        let (_, payload) = command(72, 25437, 120, None)?;
        let result = exchange(&mut client, &mut next, (6196, payload)).await?;
        let Reply::Dialog(dialog) = Reply::decode(&result.1).map_err(debug)? else {
            return Err("cancel dialog".into());
        };
        let answer = Answer {
            dialog_id: dialog.id,
            button_id: 2,
            choice_id: None,
        };
        assert_eq!(
            exchange(
                &mut client,
                &mut next,
                (737, answer.encode().map_err(debug)?)
            )
            .await?
            .0,
            CommandStatus::Accepted
        );
        assert_eq!(ledger.lock().expect("ledger").debits, 3);
        let (_, payload) = if rename_loss {
            command(
                73,
                25438,
                250,
                Some(wire::StoreHirelingCustomization {
                    hireling_id: None,
                    name: Some("Riley".into()),
                    sex: None,
                }),
            )?
        } else {
            command(73, 25437, 120, None)?
        };
        let result = exchange(&mut client, &mut next, (6196, payload)).await?;
        let Reply::Dialog(dialog) = Reply::decode(&result.1).map_err(debug)? else {
            return Err("retry dialog".into());
        };
        let answer = Answer {
            dialog_id: dialog.id,
            button_id: 1,
            choice_id: Some(dialog.choices[0].0),
        };
        ledger.lock().expect("ledger").lose_next_answer = true;
        let reference = crate::foundation::CommandRef::new(
            game_session,
            crate::foundation::CommandId::new(next).map_err(debug)?,
        );
        let bytes = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: next,
                command_type: 737,
                payload: &answer.encode().map_err(debug)?,
            },
        )
        .map_err(debug)?;
        client
            .write_all(&u32::try_from(bytes.len())?.to_be_bytes())
            .await?;
        client.write_all(&bytes).await?;
        client.shutdown().await?;
        let mut output = Vec::new();
        client.read_to_end(&mut output).await?;
        let mut cursor = 0;
        while cursor < output.len() {
            let length = u32::from_be_bytes(output[cursor..cursor + 4].try_into()?) as usize;
            let envelope =
                decode_wire_envelope(&output[cursor + 4..cursor + 4 + length]).map_err(debug)?;
            assert_ne!(
                envelope.message_type(),
                MessageType::CommandResult,
                "lost debit answer must withhold the modal result"
            );
            cursor += 4 + length;
        }
        Ok::<_, Box<dyn std::error::Error>>((reference, answer))
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(serving, playing)
    })
    .await?;
    let (reference, answer) = result?;
    if let crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current)
    | crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(current, _) = end
    {
        *admitted = current;
    }
    let payload =
        super::super::store_fixtures::recover_store_result(owner, admitted, reference).await?;
    assert_eq!(
        Reply::decode(&payload).map_err(debug)?,
        Reply::Answered(answer)
    );
    let cancel = Answer {
        button_id: 2,
        choice_id: None,
        ..answer
    };
    let refused = super::super::store_fixtures::serve(
        owner,
        admitted,
        &[(737, cancel.encode().map_err(debug)?)],
    )
    .await?;
    assert_eq!(refused, [(CommandStatus::Rejected, Vec::new())]);
    assert_eq!(ledger.lock().expect("ledger").debits, 4);
    let sex: i16 = sqlx::query_scalar("SELECT sex FROM game_house_hirelings")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(sex, if rename_loss { 2 } else { 1 });
    let name: String = sqlx::query_scalar("SELECT name FROM game_house_hirelings")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(name, if rename_loss { "Riley" } else { "Morgan" });
    Ok(())
}

#[test]
fn server_modal_hireling_rename_collects_name_before_purchase() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("modal-hireling-name", || {
        super::scenario(Case::ModalInput)
    })
}

pub(super) async fn rename_input(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Arc<SyncMutex<Ledger>>,
) -> TestResult {
    use oteryn_protocol_oteryn::server_modal::input::{
        DialogInput, InputAnswer, InputKind, InputValue, decode_reply_with_input,
    };
    use oteryn_protocol_oteryn::server_modal::{
        COMMAND_TYPE_HIRELING_STORE_SELECTION as START, COMMAND_TYPE_SERVER_MODAL_ANSWER as ANSWER,
        COMMAND_TYPE_SERVER_MODAL_QUERY as QUERY,
    };

    bind_modal_actor(owner, *admitted).await?;
    let baseline = ledger.lock().map_err(debug)?.debits;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let mut next = admitted.continuity.next_command_id;
    let serving = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS);
    let playing = async move {
        let (_, payload) = command(70, 25438, 250, None)?;
        let offered = exchange(&mut client, &mut next, (START, payload.clone())).await?;
        assert_eq!(
            offered.0,
            CommandStatus::Accepted,
            "name-less rename opens the input dialog"
        );
        let (Reply::Dialog(prompt), Some(input)) = decode_reply_with_input(&offered.1)? else {
            return Err("rename input dialog missing".into());
        };
        assert_eq!(
            input,
            DialogInput {
                kind: InputKind::Text,
                minimum: 3,
                maximum: 18,
                initial: None,
            }
        );
        assert!(prompt.choices.is_empty());
        let cancel = InputAnswer {
            answer: Answer {
                dialog_id: prompt.id,
                button_id: prompt.cancel_button.ok_or("cancel button")?,
                choice_id: None,
            },
            value: None,
            dont_show_again: false,
        };
        assert_eq!(
            exchange(&mut client, &mut next, (ANSWER, cancel.encode()?))
                .await?
                .0,
            CommandStatus::Accepted
        );
        assert_eq!(ledger.lock().map_err(debug)?.debits, baseline);

        let again = exchange(&mut client, &mut next, (START, payload.clone())).await?;
        let (Reply::Dialog(prompt), Some(_)) = decode_reply_with_input(&again.1)? else {
            return Err("second rename input dialog missing".into());
        };
        assert_eq!(
            exchange(&mut client, &mut next, (QUERY, Vec::new())).await?,
            again
        );
        assert_eq!(
            exchange(&mut client, &mut next, (START, payload.clone())).await?,
            again
        );
        let answer_name = |text: &str| InputAnswer {
            answer: Answer {
                dialog_id: prompt.id,
                button_id: 1,
                choice_id: None,
            },
            value: Some(InputValue::Text(text.into())),
            dont_show_again: false,
        };
        for name in ["ab", "Morgan7"] {
            assert_eq!(
                exchange(
                    &mut client,
                    &mut next,
                    (ANSWER, answer_name(name).encode()?)
                )
                .await?
                .0,
                CommandStatus::Rejected
            );
        }
        let answer = answer_name("mORGAN");
        let ack = (
            CommandStatus::Accepted,
            Reply::Answered(answer.answer).encode()?,
        );
        let bytes = answer.encode()?;
        assert_eq!(
            exchange(&mut client, &mut next, (ANSWER, bytes.clone())).await?,
            ack
        );
        assert_eq!(
            exchange(&mut client, &mut next, (ANSWER, bytes)).await?,
            ack
        );
        assert_eq!(
            exchange(
                &mut client,
                &mut next,
                (ANSWER, answer_name("Taylor").encode()?)
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        assert_eq!(ledger.lock().map_err(debug)?.debits, baseline);

        let choice = exchange(&mut client, &mut next, (QUERY, Vec::new())).await?;
        let (Reply::Dialog(choice), None) = decode_reply_with_input(&choice.1)? else {
            return Err("Hireling selector missing".into());
        };
        assert_eq!(
            exchange(&mut client, &mut next, (START, payload.clone())).await?,
            (CommandStatus::Accepted, oteryn_protocol_oteryn::server_modal::input::encode_dialog_with_input(&choice, None)?),
            "the original request still owns the pending selector after Continue",
        );
        assert_ne!(choice.id, prompt.id);
        assert_eq!(choice.choices, vec![(1, "#1 - Alex Moon".into())]);
        let select = InputAnswer {
            answer: Answer {
                dialog_id: choice.id,
                button_id: 1,
                choice_id: Some(1),
            },
            value: None,
            dont_show_again: false,
        };
        let body = select.encode()?;
        let ack = (
            CommandStatus::Accepted,
            Reply::Answered(select.answer).encode()?,
        );
        assert_eq!(
            exchange(&mut client, &mut next, (ANSWER, body.clone())).await?,
            ack
        );
        assert_eq!(exchange(&mut client, &mut next, (ANSWER, body)).await?, ack);
        let name: String = sqlx::query_scalar("SELECT name FROM game_house_hirelings")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(name, "Morgan");
        assert_eq!(ledger.lock().map_err(debug)?.debits, baseline + 1);
        client.shutdown().await?;
        Ok(())
    };
    let (_, result) = tokio::join!(serving, playing);
    result
}

#[test]
fn server_modal_hireling_rename_does_not_replay_an_expired_prompt() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("modal-hireling-expired", || {
        super::scenario(Case::ModalExpired)
    })
}

pub(super) async fn expired_rename(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::super::daily_reward_fixtures::{results, serve_from};
    use oteryn_protocol_oteryn::server_modal::{
        COMMAND_TYPE_HIRELING_STORE_SELECTION as START, input::decode_reply_with_input,
    };

    bind_modal_actor(owner, *admitted).await?;
    let (_, wire) = command(70, 25438, 250, None)?;
    let original = admitted.continuity.next_command_id;
    let request = [(START, wire.as_slice())];
    let (_, frames) = serve_from(owner, admitted, original, &request).await?;
    let first = results(&frames)?;
    assert_eq!(first[0].1, CommandStatus::Accepted);
    assert!(matches!(decode_reply_with_input(&first[0].2)?, (Reply::Dialog(_), Some(_))));
    // The first connection exited and removed its modal root, while ingress retained the ordinal.
    let (_, frames) = serve_from(owner, admitted, original, &request).await?;
    assert_eq!(results(&frames)?, [(original, CommandStatus::DuplicateReplay, Vec::new())]);
    Ok(())
}

async fn bind_modal_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // Store-only fixtures do not bind combat leases; modal admission proves the
    // same exact actor/character lease as the other current-player projections.
    let fence = admitted.item_fence.ok_or("modal fence")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                admitted.runtime_actor.ok_or("modal actor")?,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        assert!(
            crate::gameplay_transport::battle_instinct_status::actor_is_current(&runtime, admitted)
        );
    }
    Ok(())
}

async fn exchange(
    client: &mut tokio::io::DuplexStream,
    next: &mut u64,
    command: (u32, Vec<u8>),
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let bytes = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: *next,
            command_type: command.0,
            payload: &command.1,
        },
    )
    .map_err(debug)?;
    *next += 1;
    client
        .write_all(&u32::try_from(bytes.len())?.to_be_bytes())
        .await?;
    client.write_all(&bytes).await?;
    loop {
        let length = client.read_u32().await? as usize;
        let mut bytes = vec![0; length];
        client.read_exact(&mut bytes).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

#[test]
fn hireling_selector_no_owned_hirelings_refuses_before_debit_postgres() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("hireling-selector-empty", || {
        super::scenario(Case::ModalEmpty { extended: false })
    })
}

#[test]
fn hireling_selector_no_owned_hirelings_returns_typed_refusal_with_753_postgres() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "hireling-selector-empty-753",
        || super::scenario(Case::ModalEmpty { extended: true }),
    )
}

#[test]
fn hireling_selector_proves_absence_only_before_checkout_postgres() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("hireling-selector-proof", || {
        super::scenario(Case::ModalCancelProof)
    })
}

#[test]
fn hireling_sex_change_fresh_retry_cancel_then_confirm_debits_once_postgres() -> TestResult {
    if !enabled() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run("hireling-sex-fresh-retry", || {
        super::scenario(Case::ModalFresh)
    })
}

pub(super) async fn empty_refusal(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Arc<SyncMutex<Ledger>>,
    extended: bool,
) -> TestResult {
    bind_actor(owner, admitted).await?;
    let (_, sex) = command(76, 25437, 120, None)?;
    let (_, rename) = command(
        77,
        25438,
        250,
        Some(wire::StoreHirelingCustomization {
            name: Some("Morgan".into()),
            ..Default::default()
        }),
    )?;
    let replies = super::super::store_fixtures::serve(
        owner,
        admitted,
        &[
            (COMMAND_TYPE_HIRELING_STORE_SELECTION, sex),
            (COMMAND_TYPE_HIRELING_STORE_SELECTION, rename),
        ],
    )
    .await?;
    assert_eq!(replies.len(), 2);
    for (status, payload) in replies {
        assert_eq!(status, CommandStatus::Rejected);
        if extended {
            assert_eq!(
                wire::decode_purchase_result(&payload),
                Ok(wire::StorePurchaseResult {
                    code: wire::StorePurchaseCode::OfferUnavailable,
                    order_id: None,
                    operation_id: None,
                })
            );
        } else {
            assert_eq!(payload, Vec::<u8>::new());
        }
    }
    assert_eq!(ledger.lock().map_err(debug)?.debits, 0);
    assert_eq!(ledger.lock().map_err(debug)?.balance, 10000);
    assert_eq!(
        count(harness, "SELECT count(*) FROM store_purchase_requests").await?,
        0
    );
    eprintln!("HIRELING_SELECTOR_EMPTY_POSTGRES_EXECUTED extended={extended}");
    Ok(())
}

pub(super) async fn fresh_retry(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    ledger: &Arc<SyncMutex<Ledger>>,
    hireling: [u8; 16],
    extended: bool,
) -> TestResult {
    let second = purchase(
        owner,
        admitted,
        command(77, 25440, 150, Some(new_hire("Morgan")))?,
    )
    .await?;
    assert_eq!(second.code, wire::StorePurchaseCode::Accepted);
    bind_actor(owner, admitted).await?;
    let (_, payload) = command(78, 25437, 120, None)?;
    let purchase_payload = payload.as_slice();
    let sex = || async {
        sqlx::query_scalar::<_, i16>("SELECT sex FROM game_house_hirelings WHERE hireling_id=$1")
            .bind(sqlx::types::Uuid::from_bytes(hireling))
            .fetch_one(&harness.pool)
            .await
    };
    assert_eq!(sex().await?, 1);
    let before_balance = ledger.lock().map_err(debug)?.balance;

    // The proof case starts by dropping the selector before ever sending Select.
    for (abandon, recovering) in [(true, false), (false, false), (false, true)] {
        if abandon && !extended {
            continue;
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut next = admitted.continuity.next_command_id;
        let serving = async {
            serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
            drop(server);
        };
        let playing = async {
            let mut dialog = open_selector(&mut client, &mut next, purchase_payload).await?;
            let select_button = if extended && !recovering { 3 } else { 1 };
            assert_eq!(
                dialog.buttons,
                [
                    (select_button, String::from("Select")),
                    (2, String::from("Cancel"))
                ]
            );
            if abandon {
                client.shutdown().await?;
                return Ok(());
            }
            if recovering {
                assert_eq!(
                    dialog.choices.len(),
                    1,
                    "retry must bind the original Hireling"
                );
                assert!(dialog.choices[0].1.contains("Alex Moon"));
                let cancel = Answer {
                    dialog_id: dialog.id,
                    button_id: 2,
                    choice_id: None,
                };
                assert_eq!(
                    submit_answer(&mut client, &mut next, cancel).await?,
                    Reply::Answered(cancel)
                );
                dialog = open_selector(&mut client, &mut next, purchase_payload).await?;
                assert_eq!(dialog.choices.len(), 1);
                assert_eq!(dialog.buttons[0].0, 1);
            } else {
                assert_eq!(dialog.choices.len(), 2);
                if extended {
                    let cancel = Answer {
                        dialog_id: dialog.id,
                        button_id: 2,
                        choice_id: None,
                    };
                    assert_eq!(
                        submit_answer(&mut client, &mut next, cancel).await?,
                        Reply::Answered(cancel)
                    );
                    assert_eq!(ledger.lock().map_err(debug)?.balance, before_balance);
                    dialog = open_selector(&mut client, &mut next, purchase_payload).await?;
                    assert_eq!(dialog.buttons[0].0, select_button);
                }
            }

            let choice = dialog
                .choices
                .iter()
                .find(|(_, name)| name.contains("Alex Moon"))
                .ok_or("original Hireling choice")?
                .0;
            let select = Answer {
                dialog_id: dialog.id,
                button_id: select_button,
                choice_id: Some(choice),
            };
            if recovering {
                assert_eq!(
                    submit_answer(&mut client, &mut next, select).await?,
                    Reply::Answered(select)
                );
            } else {
                // Complete the real checkout, but discard the reply before it can
                // acknowledge the saved purchase to the original client.
                let _lost_reply = submit_answer(&mut client, &mut next, select).await?;
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(serving, playing)
        })
        .await?;
        result?;
        if abandon {
            assert_eq!(sex().await?, 1);
            assert_eq!(ledger.lock().map_err(debug)?.balance, before_balance);
            *admitted = fresh_store_session(harness, owner, *admitted, 108).await?.0;
            continue;
        }
        assert_eq!(sex().await?, 2);
        assert_eq!(ledger.lock().map_err(debug)?.balance, before_balance - 120);
        assert_eq!(ledger.lock().map_err(debug)?.debits, 3);
        assert_eq!(
            count(
                harness,
                "SELECT count(*) FROM game_store_hireling_effects WHERE kind=4"
            )
            .await?,
            1
        );
        if !recovering {
            *admitted = fresh_store_session(harness, owner, *admitted, 109).await?.0;
        }
    }
    eprintln!("HIRELING_SELECTOR_FRESH_RETRY_POSTGRES_EXECUTED extended={extended}");
    Ok(())
}

async fn open_selector(
    client: &mut tokio::io::DuplexStream,
    next: &mut u64,
    purchase_payload: &[u8],
) -> TestResult<oteryn_protocol_oteryn::server_modal::Dialog> {
    let (status, reply) = exchange(
        client,
        next,
        (
            COMMAND_TYPE_HIRELING_STORE_SELECTION,
            purchase_payload.to_vec(),
        ),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    let Reply::Dialog(dialog) = Reply::decode(&reply).map_err(debug)? else {
        return Err("expected Hireling selector".into());
    };
    Ok(dialog)
}

async fn submit_answer(
    client: &mut tokio::io::DuplexStream,
    next: &mut u64,
    answer: Answer,
) -> TestResult<Reply> {
    let (status, bytes) = exchange(
        client,
        next,
        (
            COMMAND_TYPE_SERVER_MODAL_ANSWER,
            answer.encode().map_err(debug)?,
        ),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    Reply::decode(&bytes).map_err(debug)
}
