use super::*;

pub(super) const REMOTE_TOWN: u16 = 17;

#[derive(Clone, Copy)]
pub(in super::super) enum RecoveryCheck {
    Rollback,
    ChangedBinding { deposit: bool },
    ManualSort { cross_town: bool },
    UnknownRevision,
}

pub(super) async fn check(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    relay: Option<&Relay>,
    check: RecoveryCheck,
    gold: std::num::NonZeroU32,
) -> TestResult {
    let deposit = !matches!(
        check,
        RecoveryCheck::ManualSort { .. } | RecoveryCheck::ChangedBinding { deposit: false }
    );
    let cross_town = matches!(check, RecoveryCheck::ManualSort { cross_town: true });
    let town = if cross_town { REMOTE_TOWN } else { 16 };
    seed(h, deposit).await?;
    if matches!(check, RecoveryCheck::ManualSort { .. }) {
        seed_second_depot_row(h, town).await?;
    }
    let before = ledger(h, GOLD).await?;
    let capacity_before = depot_capacity(h).await?;
    let ordinal = admitted.continuity.next_command_id + 1;
    if relay.is_some() {
        Relay::mark(&h.pool, ordinal).await?;
    } else {
        install_rollback_at_commit(h, ordinal).await?;
    }

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let (inventory, _) = snapshot(&mut client).await?;
        let generation = admitted.continuity.connection_generation;
        let browse = DepotRequest {
            intent: DepotIntent {
                town: Some(town),
                box_number: 1,
                page: 0,
                action: DepotAction::Browse,
            },
            slot: None,
            cross_town,
        };
        send_depot(&mut client, generation, ordinal - 1, browse).await?;
        let (status, page, mut sequence) = result(&mut client, ordinal - 1).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let page = decode_depot_reply(&page).map_err(debug)?;
        assert_eq!(
            (page.outcome, page.town),
            (DepotOutcome::Opened, Some(town))
        );
        let action = if deposit {
            DepotAction::Deposit(
                inventory
                    .entries
                    .iter()
                    .find(|entry| entry.item_definition_ref == gold)
                    .ok_or("carried gold")?
                    .handle,
            )
        } else {
            DepotAction::WithdrawDisplayed(page.entries.first().ok_or("depot row")?.ordinal)
        };
        let request = DepotRequest {
            intent: DepotIntent {
                action,
                ..browse.intent
            },
            ..browse
        };
        // With one row remaining, the live Manual Sort reply would allocate
        // exactly one display ordinal after the highest one on the browsed page.
        let expected = if matches!(check, RecoveryCheck::ManualSort { .. }) {
            assert_eq!(page.entries.len(), 2);
            Some(DepotEntry {
                ordinal: page.entries[0].ordinal + 1,
                ..page.entries[1].clone()
            })
        } else {
            None
        };
        send_depot(&mut client, generation, ordinal, request).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(envelope.message_type(), MessageType::CommandResult);
                    sequence = sequence.max(envelope.server_sequence());
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>((request, expected, sequence))
    };
    let (end, driven) =
        tokio::time::timeout(DEADLINE, async { tokio::join!(serving, driving) }).await?;
    let (request, expected, sequence) = driven?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("first Depot connection ended with {end:?}").into());
    };
    maintain_ready(&h.root).await?;
    let original = ledger(h, GOLD).await?;
    if let Some(relay) = relay {
        assert!(relay.withheld.load(Ordering::SeqCst));
        let counts = match check {
            RecoveryCheck::ManualSort { .. } => [11, 23, 0],
            _ if deposit => [0, 23, 0],
            _ => [23, 0, 0],
        };
        if matches!(check, RecoveryCheck::ManualSort { .. }) {
            assert_eq!(original.counts, counts);
            assert_eq!(original.receipts.len(), before.receipts.len() + 1);
        } else {
            assert_commit(&before, &original, counts)?;
        }
    } else {
        let attempted: bool = sqlx::query_scalar("SELECT is_called FROM e2e_dep_rollback_attempt")
            .fetch_one(&h.pool)
            .await?;
        assert!(attempted, "the deferred fault must execute at COMMIT");
        assert_eq!(original, before);
        assert_eq!(depot_capacity(h).await?, capacity_before);
    }
    if matches!(check, RecoveryCheck::UnknownRevision) {
        change_depot_definition_revision(h).await?;
    }
    let before_retry = ledger(h, GOLD).await?;
    let reference = CommandRef::new(
        lost.game_session_id,
        CommandId::new(ordinal).map_err(debug)?,
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );

    let nonce = 81;
    let frame = resume_frame(lost, sequence, &RecoverySource::token(nonce)?)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let frame = read_frame(&mut server).await?;
        let resumed = admit_frame(&mut server, &frame, owner, &RecoveryIdentifiers(nonce))
            .await
            .map_err(|error| format!("Depot resume failed: {error:?}"))?;
        assert_eq!(resumed.continuity.next_command_id, ordinal + 1);
        let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let driving = async {
        write_frame(&mut client, &frame).await?;
        let accepted = read_frame(&mut client).await?;
        assert_eq!(
            decode_wire_envelope(&accepted)
                .map_err(debug)?
                .message_type(),
            MessageType::ServerResumeAccepted
        );
        let _ = snapshot(&mut client).await?;
        let generation = lost.continuity.connection_generation + 1;
        let changes = match check {
            RecoveryCheck::ChangedBinding { .. } => changed_bindings(request)?,
            RecoveryCheck::Rollback => vec![(
                "rolled-back page",
                DepotRequest {
                    intent: DepotIntent {
                        page: 1,
                        ..request.intent
                    },
                    ..request
                },
            )],
            _ => Vec::new(),
        };
        let mut statuses = Vec::new();
        for (field, retry) in changes {
            send_depot(&mut client, generation, ordinal, retry).await?;
            let (status, payload, _) = result(&mut client, ordinal).await?;
            let outcome = decode_depot_reply(&payload).map(|reply| reply.outcome).ok();
            statuses.push((field, status, outcome));
        }
        if matches!(check, RecoveryCheck::ChangedBinding { .. }) {
            // The first two varint fields are one-byte action and box values.
            // Change their order without changing the decoded request.
            let mut reordered = encode_depot_request(request).map_err(debug)?;
            let (action, tail) = reordered.split_at_mut(2);
            action.swap_with_slice(&mut tail[..2]);
            assert_eq!(
                decode_depot_request(
                    &reordered,
                    admitted.continuity.selected_capabilities.as_slice()
                )
                .map_err(debug)?,
                request
            );
            send(
                &mut client,
                generation,
                ordinal,
                COMMAND_TYPE_DEPOT_INTENT,
                &reordered,
            )
            .await?;
            let (status, payload, _) = result(&mut client, ordinal).await?;
            let outcome = decode_depot_reply(&payload).map(|reply| reply.outcome).ok();
            statuses.push(("field order", status, outcome));
        }

        send_depot(&mut client, generation, ordinal, request).await?;
        let (status, payload, _) = result(&mut client, ordinal).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        let reply = decode_depot_reply(&payload).map_err(debug)?;
        if let Some(expected) = expected {
            let mut follow_up = request;
            follow_up.intent.action = DepotAction::WithdrawDisplayed(
                reply.entries.first().ok_or("recovered Depot row")?.ordinal,
            );
            send_depot(&mut client, generation, ordinal + 1, follow_up).await?;
            let (status, payload, _) = result(&mut client, ordinal + 1).await?;
            let withdrawn = decode_depot_reply(&payload).map_err(debug)?;
            assert_eq!(
                (reply.entries, status, withdrawn.outcome, withdrawn.total),
                (
                    vec![expected],
                    CommandStatus::Accepted,
                    DepotOutcome::Moved,
                    0
                ),
                "the recovered page must match the live display ordinal and authorize the next withdraw"
            );
        } else if matches!(check, RecoveryCheck::Rollback) {
            assert_eq!(reply.outcome, DepotOutcome::Rejected);
        } else {
            assert_eq!(reply.outcome, DepotOutcome::Moved);
            if matches!(check, RecoveryCheck::UnknownRevision) {
                assert!(reply.entries.is_empty());
            }
        }
        assert!(
            statuses
                .iter()
                .all(|(_, status, outcome)| *status == CommandStatus::Rejected
                    && *outcome != Some(DepotOutcome::Moved)),
            "changed bindings must be rejected without replay: {statuses:?}"
        );
        client.shutdown().await?;
        Ok(())
    };
    tokio::time::timeout(DEADLINE, async { tokio::try_join!(serving, driving) }).await??;
    let after = ledger(h, GOLD).await?;
    if matches!(check, RecoveryCheck::ManualSort { .. }) {
        assert_eq!(after.counts, [34, 0, 0]);
        assert_eq!(after.receipts.len(), before_retry.receipts.len() + 1);
    } else {
        assert_eq!(after, before_retry);
    }
    Ok(())
}

fn changed_bindings(request: DepotRequest) -> TestResult<Vec<(&'static str, DepotRequest)>> {
    let intent = request.intent;
    let action = match intent.action {
        DepotAction::Deposit(handle) => DepotAction::Deposit(
            items::ItemHandle::new(handle.get() + 1).ok_or("different deposit handle")?,
        ),
        DepotAction::WithdrawDisplayed(ordinal) => DepotAction::WithdrawDisplayed(ordinal + 1),
        _ => return Err("expected a Depot move".into()),
    };
    let replace = |intent| DepotRequest { intent, ..request };
    let mut cases = vec![
        (
            "handle or ordinal",
            replace(DepotIntent { action, ..intent }),
        ),
        (
            "action",
            replace(DepotIntent {
                action: DepotAction::Browse,
                ..intent
            }),
        ),
        (
            "town",
            replace(DepotIntent {
                town: Some(17),
                ..intent
            }),
        ),
        (
            "box",
            replace(DepotIntent {
                box_number: 2,
                ..intent
            }),
        ),
        ("page", replace(DepotIntent { page: 1, ..intent })),
        (
            "cross-town",
            DepotRequest {
                cross_town: true,
                ..request
            },
        ),
    ];
    if matches!(intent.action, DepotAction::Deposit(_)) {
        cases.push((
            "slot",
            DepotRequest {
                slot: Some(0),
                ..request
            },
        ));
    }
    Ok(cases)
}

async fn send_depot(
    client: &mut DuplexStream,
    generation: u64,
    ordinal: u64,
    request: DepotRequest,
) -> TestResult {
    let wire = encode_depot_request(request).map_err(debug)?;
    send(
        client,
        generation,
        ordinal,
        COMMAND_TYPE_DEPOT_INTENT,
        &wire,
    )
    .await
}

async fn install_rollback_at_commit(h: &Harness, ordinal: u64) -> TestResult {
    // Use the existing deferred COMMIT trigger seam, recording the attempt
    // outside the rolled-back transaction just as the House wrap fixture does.
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "CREATE SEQUENCE e2e_dep_rollback_attempt;
         CREATE FUNCTION e2e_dep_rollback_at_commit() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN
            PERFORM nextval('e2e_dep_rollback_attempt');
            RAISE EXCEPTION 'fixture transaction timeout' USING ERRCODE = '25P04';
         END $$;
         CREATE CONSTRAINT TRIGGER e2e_dep_rollback_at_commit AFTER INSERT
         ON game_item_loop_move_receipts DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
         WHEN (NEW.command_id = {ordinal}) EXECUTE FUNCTION e2e_dep_rollback_at_commit()"
    )))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn seed_second_depot_row(h: &Harness, town: u16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances (item_instance_id,world_id,definition_family,
             definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         SELECT encode($2,'hex')::uuid,world_id,definition_family,definition_production_key,
             definition_revision_ref,11,lifecycle,minted_transaction_id
         FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(181).as_slice())
    .bind(id(182).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "WITH source AS (
             UPDATE game_item_character_depot_locations SET town_id=$3
             WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *
         )
         INSERT INTO game_item_character_depot_locations
             (item_instance_id,world_id,character_id,town_id,box_number,ordinal)
         SELECT encode($2,'hex')::uuid,world_id,character_id,town_id,box_number,2 FROM source",
    )
    .bind(id(181).as_slice())
    .bind(id(182).as_slice())
    .bind(i32::from(town))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE game_character_depot_box_counters SET town_id=$2, next_ordinal=3, committed=2
         WHERE character_id=encode($1,'hex')::uuid AND town_id=16 AND box_number=1",
    )
    .bind(id(41).as_slice())
    .bind(i32::from(town))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn change_depot_definition_revision(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_item_instances SET definition_revision_ref='fixture-unknown'
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(181).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}
