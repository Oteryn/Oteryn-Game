use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FreshAdmissionAuthority},
    item_view::ItemKey,
};
use oteryn_protocol_oteryn::mail::{CAPABILITY_MAIL_V1, MailIntent, MailOutcome, encode_intent};

const BOOK: &str = "oteryn:item.tibia.i401";
const DOCUMENT: &str = "oteryn:item.tibia.i2818";
const OLD_PAPER: &str = "oteryn:item.tibia.i8747";

#[derive(Clone, Copy)]
enum Case {
    Exhaustion,
    Profiles,
    ByteLimit,
    Wire,
    UnknownHandle,
    ZeroHandle,
    Reconnect,
    Trading,
    ControlLoss,
    Generation,
}

#[test]
fn f_i04_exhausted_write_window_preserves_book_revision() -> TestResult {
    run_case(
        Case::Exhaustion,
        "f_i04_exhausted_write_window_preserves_book_revision",
    )
}

#[test]
fn f_i04_donor_profiles_accept_exact_limits_and_transform_only_write_once_items() -> TestResult {
    run_case(
        Case::Profiles,
        "f_i04_donor_profiles_accept_exact_limits_and_transform_only_write_once_items",
    )
}

#[test]
fn f_i04_multibyte_write_over_donor_byte_limit_preserves_text() -> TestResult {
    run_case(
        Case::ByteLimit,
        "f_i04_multibyte_write_over_donor_byte_limit_preserves_text",
    )
}

#[test]
fn f_i04_command_124_writes_live_document_handle_to_postgres() -> TestResult {
    run_case(
        Case::Wire,
        "f_i04_command_124_writes_live_document_handle_to_postgres",
    )
}

#[test]
fn f_i04_unknown_handle_leaves_text_revision_unchanged() -> TestResult {
    run_case(
        Case::UnknownHandle,
        "f_i04_unknown_handle_leaves_text_revision_unchanged",
    )
}

#[test]
fn f_i04_zero_handle_is_rejected_and_leaves_text_revision_unchanged() -> TestResult {
    run_case(
        Case::ZeroHandle,
        "f_i04_zero_handle_is_rejected_and_leaves_text_revision_unchanged",
    )
}

#[test]
fn f_i04_write_during_trade_is_rejected_without_revision_change() -> TestResult {
    run_case(
        Case::Trading,
        "f_i04_write_during_trade_is_rejected_without_revision_change",
    )
}

#[test]
fn f_i04_write_after_control_loss_is_rejected_without_revision_change() -> TestResult {
    run_case(
        Case::ControlLoss,
        "f_i04_write_after_control_loss_is_rejected_without_revision_change",
    )
}

#[test]
fn f_i04_blocked_write_cannot_overwrite_after_connection_generation_changes() -> TestResult {
    run_case(
        Case::Generation,
        "f_i04_blocked_write_cannot_overwrite_after_connection_generation_changes",
    )
}

#[test]
fn f_i04_reconnect_replays_unread_write_reply_without_second_transform() -> TestResult {
    run_case(
        Case::Reconnect,
        "f_i04_reconnect_replays_unread_write_reply_without_second_transform",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| scenario(admin, case).await).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I04 writing worker panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_i04_write_policy", true, false).await?;
    super::reset();
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            deps.admitted.world_id,
            None,
        );
    let position = MovementLocalPosition {
        x: 6,
        y: 0,
        floor: 7,
    };
    let content_pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        pin.qualified_room().map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    let deps = Dependencies::with_content(content_pin, deps.room, deps.spells)?;
    deps.runtime
        .lock()
        .await
        .initialize_pinned_test_position(deps.actor, position)
        .map_err(debug)?;
    let recovery = if matches!(case, Case::Reconnect) {
        Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(controller.active().ok_or("native generation")?);
    deps.initialize(&owner).await;
    let mut admitted = deps.admitted;
    admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, u32::from(CAPABILITY_MAIL_V1)],
    )
    .ok_or("mail capabilities")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    super::item_look_fixtures::seed_main_backpack(&h, &[(BOOK, 1), (DOCUMENT, 1), (OLD_PAPER, 1)])
        .await?;

    let write = async |command, item, text: &str| {
        write(&owner, deps.actor, admitted, command, item, text).await
    };
    match case {
        Case::Exhaustion => {
            for (command, text) in [(1, "First revision"), (2, "Second revision")] {
                assert_eq!(
                    write(command, 71, text).await?,
                    Some(MailOutcome::TextWritten)
                );
                // Keep the seeded receipts inside the SQL rate window even on a slow runner.
                sqlx::query("UPDATE game_item_text_write_receipts SET written_at=clock_timestamp()+interval '1 minute'")
                    .execute(&h.pool).await?;
            }
            assert_eq!(
                write(3, 71, "Refused revision").await?,
                Some(MailOutcome::Exhausted)
            );
            assert_text(&h, 71, BOOK, "Second revision", "2").await?;
        }
        Case::Profiles => {
            // Crystal 201189f8 data/items/items.xml:804, :5803 and :23377.
            for (item, limit, definition, next) in [
                (71, 1023, BOOK, MailOutcome::TextWritten),
                (
                    72,
                    1023,
                    "oteryn:item.tibia.i2834",
                    MailOutcome::NotWritable,
                ),
                (73, 511, "oteryn:item.tibia.i8748", MailOutcome::NotWritable),
            ] {
                let oversized = "x".repeat(limit + 1);
                assert_eq!(
                    write(u64::from(item) + 20, item, &oversized).await?,
                    Some(MailOutcome::TooLong),
                );
                let text = format!("é{}", "x".repeat(limit - 2));
                assert_eq!(text.len(), limit);
                assert_eq!(
                    write(u64::from(item), item, &text).await?,
                    Some(MailOutcome::TextWritten)
                );
                assert_text(&h, item, definition, &text, "1").await?;
                assert_eq!(
                    write(u64::from(item) + 10, item, "Replacement").await?,
                    Some(next)
                );
                if next == MailOutcome::NotWritable {
                    assert_text(&h, item, definition, &text, "1").await?;
                } else {
                    assert_text(&h, item, definition, "Replacement", "2").await?;
                }
                sqlx::query("UPDATE game_item_text_write_receipts SET written_at=clock_timestamp()-interval '2 seconds'")
                    .execute(&h.pool).await?;
            }
        }
        Case::ByteLimit => {
            // Crystal 201189f8 src/game/game.cpp:4967 checks std::string length in bytes.
            let exact = format!("{}x", "é".repeat(511));
            let over = "é".repeat(512);
            assert_eq!(write(1, 71, &exact).await?, Some(MailOutcome::TextWritten));
            assert_eq!(write(2, 71, &over).await?, Some(MailOutcome::TooLong));
            assert_text(&h, 71, BOOK, &exact, "1").await?;
        }
        Case::Wire | Case::UnknownHandle | Case::ZeroHandle | Case::Reconnect => {
            wire_write(&h, &owner, admitted, case).await?;
        }
        Case::Trading | Case::ControlLoss | Case::Generation => {
            assert_eq!(write(1, 71, "Saved").await?, Some(MailOutcome::TextWritten));
            match case {
                Case::Trading => {
                    {
                        let runtime = deps.runtime.lock().await;
                        owner
                            .states
                            .player_trades
                            .fixture_open_offer(
                                &runtime,
                                admitted.game_session_id,
                                id(71),
                                owner.owner_now().get() / 1000,
                            )
                            .ok_or("open trade")?;
                    }
                    assert_eq!(
                        write(2, 71, "Replacement").await?,
                        Some(MailOutcome::Rejected)
                    );
                    assert!(!owner.states.player_trades.open(admitted.game_session_id));
                }
                Case::ControlLoss => {
                    // Mark runtime control loss while keeping the SQL fence current, so this
                    // assertion specifically exercises the mail owner's control-loss check.
                    deps.runtime
                        .lock()
                        .await
                        .record_control_loss(
                            deps.actor,
                            admitted.game_session_id,
                            crate::foundation::ControlLossMark {
                                epoch: 1,
                                grace_deadline: i64::MAX,
                            },
                        )
                        .map_err(debug)?;
                    assert_eq!(
                        write(2, 71, "Replacement").await?,
                        Some(MailOutcome::Rejected)
                    );
                }
                Case::Generation => {
                    let mut blocker = h.pool.begin().await?;
                    // The type-2 writer takes this lock before acquiring the admission
                    // tables. The carried-item read can finish before the writer blocks.
                    sqlx::query("SELECT pg_advisory_xact_lock($1)")
                        .bind(crate::durability::item_mint_audit::TYPE2_AUDIT_ACTIVATION_FENCE)
                        .execute(&mut *blocker)
                        .await?;
                    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                        .fetch_one(&mut *blocker)
                        .await?;
                    let advance_generation = async {
                        loop {
                            let waiting: bool = sqlx::query_scalar(
                                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                                 AND query = 'SELECT pg_advisory_xact_lock_shared($1)'
                                 AND $1=ANY(pg_blocking_pids(pid)))",
                            ).bind(pid).fetch_one(&h.pool).await?;
                            if waiting {
                                break;
                            }
                            tokio::task::yield_now().await;
                        }
                        let changed = sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
                            .bind(admitted.game_session_id.as_bytes().as_slice())
                            .execute(&mut *blocker).await?;
                        assert_eq!(changed.rows_affected(), 1);
                        blocker.commit().await?;
                        Ok::<_, sqlx::Error>(())
                    };
                    let request = async {
                        let outcome = write(2, 71, "Replacement").await?;
                        assert_eq!(outcome, Some(MailOutcome::Rejected));
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    tokio::time::timeout(std::time::Duration::from_secs(10), async {
                        let ((), ()) =
                            tokio::try_join!(request, async { Ok(advance_generation.await?) })?;
                        Ok::<_, Box<dyn std::error::Error>>(())
                    })
                    .await??;
                }
                _ => return Err("expected a write refusal scenario".into()),
            }
            assert_text(&h, 71, BOOK, "Saved", "1").await?;
        }
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn write(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    admitted: AdmittedSession,
    command: u64,
    item: u8,
    text: &str,
) -> TestResult<Option<MailOutcome>> {
    let payload = encode_intent(&MailIntent::WriteText {
        item_handle: u64::from(item),
        text: text.into(),
    })
    .map_err(debug)?;
    Ok(owner
        .mail_command(
            actor,
            admitted,
            command,
            &payload,
            Some(ItemKey::Instance(id(item))),
            None,
        )
        .await)
}

async fn assert_text(
    h: &Harness,
    item: u8,
    definition: &str,
    text: &str,
    revision: &str,
) -> TestResult {
    let row: (String, String, String) = sqlx::query_as(
        "SELECT definition_production_key,text,text_revision::text FROM game_item_instances
         JOIN game_item_texts USING (item_instance_id)
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(item).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(row, (definition.into(), text.into(), revision.into()));
    Ok(())
}

async fn wire_write(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    case: Case,
) -> TestResult {
    use super::e2e_eqp_wire::{disconnected, read_inventory_snapshot, read_result, send_command};
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::CommandStatus;
    use tokio::io::AsyncWriteExt;

    const WRITE: u32 = 124;
    const TEXT: &str = "A live document: żółw 🐢";
    const TRANSFORMED: &str = "oteryn:item.tibia.i2834";

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12, 14, 39, 115, 179],
    )
    .ok_or("inventory and mail capabilities")?;
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let document = index
        .definition_ref("Item", DOCUMENT, "definition-r1")
        .ok_or("document ref")?;
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "I04 writing")
    };
    let driving = async move {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let handle = inventory
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == document)
            .ok_or("live carried document handle")?
            .handle
            .get();
        let payload = encode_intent(&MailIntent::WriteText {
            item_handle: handle,
            text: TEXT.into(),
        })
        .map_err(debug)?;
        send_command(&mut client, generation, ordinal, WRITE, &payload).await?;
        if matches!(case, Case::Reconnect) {
            // Observe COMMIT independently, then drop the client without consuming the reply.
            loop {
                let committed: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_item_write_once_transforms)",
                )
                .fetch_one(&h.pool)
                .await?;
                if committed {
                    break;
                }
                tokio::task::yield_now().await;
            }
            drop(client);
            return Ok(payload);
        }
        let reply = read_result(&mut client, generation, ordinal, CommandStatus::Accepted).await?;
        assert_eq!(reply, [MailOutcome::TextWritten as u8]);
        assert_text(h, 72, TRANSFORMED, TEXT, "1").await?;
        if matches!(case, Case::UnknownHandle | Case::ZeroHandle) {
            let request = encode_intent(&MailIntent::WriteText {
                item_handle: if matches!(case, Case::ZeroHandle) {
                    0
                } else {
                    u64::MAX
                },
                text: "Unknown item".into(),
            })
            .map_err(debug)?;
            send_command(&mut client, generation, ordinal + 1, WRITE, &request).await?;
            let reply = read_result(
                &mut client,
                generation,
                ordinal + 1,
                CommandStatus::Accepted,
            )
            .await?;
            assert_eq!(reply, [MailOutcome::Rejected as u8]);
            assert_text(h, 72, TRANSFORMED, TEXT, "1").await?;
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (lost, payload) = tokio::time::timeout(std::time::Duration::from_secs(30), async move {
        tokio::try_join!(serving, driving)
    })
    .await??;
    if matches!(case, Case::Reconnect) {
        use super::e2e_eqp_wire::{Replay, publish_loss, signed_successor};
        use super::house_transfer_fixtures::RecoverySource;

        assert_text(h, 72, TRANSFORMED, TEXT, "1").await?;
        publish_loss(owner, lost).await?;
        let token = RecoverySource::token(72)?;
        let (successor, inventory, reply) = signed_successor(
            &h.pool,
            owner,
            lost,
            (72, &token),
            &Replay {
                ordinal,
                kind: WRITE,
                payload: &payload,
                target: None,
            },
        )
        .await?;
        assert_eq!(reply, [MailOutcome::TextWritten as u8]);
        let MailIntent::WriteText { item_handle, .. } =
            oteryn_protocol_oteryn::mail::decode_intent(&payload).map_err(debug)?
        else {
            return Err("original write payload".into());
        };
        let transformed = index
            .definition_ref("Item", TRANSFORMED, "definition-r1")
            .ok_or("transformed definition")?;
        let entry = inventory
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref == transformed)
            .ok_or("transformed document in successor inventory")?;
        assert_ne!(
            entry.handle.get(),
            item_handle,
            "the replay used a retired handle"
        );
        // Resolve the original write through the durable owner too. The original item now
        // has a read-only definition, so only its exact historical binding can succeed.
        let actor = successor.runtime_actor.ok_or("resumed actor")?;
        let item = Some(ItemKey::Instance(id(72)));
        assert_eq!(
            owner
                .mail_command(actor, successor, ordinal, &payload, item, None)
                .await,
            Some(MailOutcome::TextWritten),
        );
        let altered = encode_intent(&MailIntent::WriteText {
            item_handle,
            text: "Different inscription".into(),
        })
        .map_err(debug)?;
        assert_eq!(
            owner
                .mail_command(actor, successor, ordinal, &altered, item, None)
                .await,
            Some(MailOutcome::Rejected),
        );
        assert_text(h, 72, TRANSFORMED, TEXT, "1").await?;
        let effects: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_text_write_receipts),
                    (SELECT count(*) FROM game_item_write_once_transforms),
                    (SELECT count(*) FROM game_item_audit_outbox
                     WHERE item_instance_id=encode($1,'hex')::uuid)",
        )
        .bind(id(72).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(effects, (1, 1, 1));
    }
    Ok(())
}
