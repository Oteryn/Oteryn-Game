use super::*;
use oteryn_protocol_oteryn::server_modal::{
    Answer, COMMAND_TYPE_HIRELING_STORE_SELECTION, COMMAND_TYPE_SERVER_MODAL_ANSWER, Reply,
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
            crate::gameplay_transport::battle_instinct_status::actor_is_current(
                &runtime, *admitted
            )
        );
    }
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
            assert!(receipt.message.contains("Accepted"));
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
