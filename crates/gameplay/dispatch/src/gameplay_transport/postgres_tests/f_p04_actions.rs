use std::sync::Arc;
use std::time::Duration;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::quest_state::QuestCause;
use crate::durability::task_board::TaskBoardCommand;
use crate::foundation::{CommandId, CommandRef, CommandStatus, GameSessionId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::task_board::{TASK_BOARD_LOST_ACK, TaskBoardReply, projection};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_quests::quest::task_board::{self, full::TaskBoardAction};
use oteryn_protocol_oteryn::task_board as wire;
use tokio::io::AsyncWriteExt;

fn postgres_case(
    name: &'static str,
    exercise: impl for<'a, 'f, 's> AsyncFnOnce(
        &ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        AdmittedSession,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
            let result = async {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) =
                    crate::content::native_gameplay::test_support::cosmetics_fixture::activated_with_optional_cosmetics(
                        world,
                        Some(include_bytes!("../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json")),
                        None,
                    );
                let room = pin.qualified_room().clone();
                let channel_pin = ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(),
                    pin.frame_binding().digest(),
                    room.map_revision_digest(),
                    (2, 11, -7),
                );
                let deps = Dependencies::with_content(
                    channel_pin,
                    room,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &recovery.evidence;
                owner.active_generation = controller.active();
                let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
                owner.quest_catalogue = Some(Arc::new(
                    task_board::extend(lowered.catalogue()).map_err(debug)?,
                ));
                let mut admitted = deps.admitted;
                {
                    let mut runtime = owner.runtime.lock().await;
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                    runtime.bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        crate::foundation::CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        ).map_err(debug)?,
                    ).map_err(debug)?;
                }
                deps.initialize(&owner).await;
                owner.admit_progression_session(&mut admitted).await;
                assert!(owner.progression_binding(admitted.game_session_id).is_some());
                owner.refresh_quest_session(admitted.game_session_id, true).await;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?.0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                assert!(admitted.item_fence.is_some());
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[1, wire::CAPABILITY_TASK_BOARD_V1,
                        wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
                        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
                        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1],
                ).ok_or("Task Board capabilities")?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'p04-map',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2026-11-09 05:00:00+00','2026-11')")
                    .bind(world.as_bytes().as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
                    .bind(pin.identity().client_artifact_digest().as_slice())
                    .bind(pin.frame_binding().digest().as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,0)")
                    .bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
                exercise(&owner, &h, admitted).await
            }.await;
            h.cleanup().await?;
            result?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

fn request(action: u8, selection: u16, race: &str) -> TestResult<Vec<u8>> {
    wire::full::encode_request(&wire::full::Request {
        action,
        selection,
        race: race.into(),
    })
    .map_err(debug)
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<wire::full::Reply> {
    let next = admitted.continuity.next_command_id;
    let (status, raw) =
        super::boss_encounter_fixtures::exchange_kind(owner, admitted, next, kind, payload).await?;
    assert_eq!(status, CommandStatus::Accepted);
    if std::env::var_os("OTERYN_P04_CAPTURE_WIRE").is_some() {
        use std::fmt::Write;
        let mut bytes = String::with_capacity(raw.len() * 2);
        for byte in &raw {
            write!(&mut bytes, "{byte:02x}")?;
        }
        let action = wire::full::decode_request(payload).map_err(debug)?.action;
        println!("P04_WIRE {next} {kind} {action} {bytes}");
    }
    Ok(wire::full::decode_reply_with_extensions(&raw, false, true)
        .map_err(debug)?
        .0)
}

async fn board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: u8,
    selection: u16,
    race: &str,
) -> TestResult<wire::full::Reply> {
    command(
        owner,
        admitted,
        wire::COMMAND_TYPE_TASK_BOARD,
        &request(action, selection, race)?,
    )
    .await
}

async fn durable_board(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(
        sqlx::query_scalar("SELECT body FROM game_character_task_boards")
            .fetch_one(&h.pool)
            .await?,
    )
}

#[test]
fn task_board_refuses_unknown_creature_and_exhausted_list_and_offer_selections() -> TestResult {
    postgres_case(
        "p04_list_and_offer_limits",
        async |owner, h, mut admitted| {
            // Historical input has all five list slots unlocked and one prior offer
            // available. The requests below still go through the admitted wire route.
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let generated = board(owner, &mut admitted, 11, 0, "").await?;
            assert_eq!(
                (
                    generated.refusal,
                    generated.bounty.rerolls,
                    generated.bounty.offers.len()
                ),
                (0, 0, 3)
            );
            let mut data: task_board::full::TaskBoardData =
                serde_json::from_value(durable_board(h).await?)?;
            for slot in &mut data.bounty.lists {
                slot.unlocked = true;
            }
            data.bounty.offers.truncate(1);
            let saved = serde_json::to_value(data)?;
            historical_board(h, &saved).await?;
            let baseline = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!(baseline.bounty.offers.len(), 1);
            for (action, slot, race, refusal) in [
                (13, 0, "oteryn:creature.p04_unknown", 1),
                (14, 0, "oteryn:creature.p04_unknown", 1),
                (15, 0, "", 6),
                (8, 1, "", 1),
            ] {
                let reply = board(owner, &mut admitted, action, slot, race).await?;
                assert_eq!(
                    reply,
                    wire::full::Reply {
                        refusal,
                        ..baseline.clone()
                    },
                    "action {action}"
                );
                assert_eq!(durable_board(h).await?, saved);
            }
            Ok(())
        },
    )
}

#[test]
fn task_board_read_fault_rejects_and_write_fault_leaves_paid_command_pending() -> TestResult {
    postgres_case(
        "p04_read_and_write_faults",
        async |owner, h, mut admitted| {
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let snapshot = durable_board(h).await?;
            let reroll = request(11, 0, "")?;
            let id = admitted.continuity.next_command_id;
            sqlx::query(
                "ALTER TABLE game_character_task_boards RENAME COLUMN body TO p04_unreadable",
            )
            .execute(&h.pool)
            .await?;
            let read = super::boss_encounter_fixtures::exchange_kind(
                owner,
                &mut admitted,
                id,
                wire::COMMAND_TYPE_TASK_BOARD,
                &reroll,
            )
            .await;
            sqlx::query(
                "ALTER TABLE game_character_task_boards RENAME COLUMN p04_unreadable TO body",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(read?, (CommandStatus::Rejected, Vec::new()));
            assert_eq!(admitted.continuity.next_command_id, id + 1);
            assert_eq!(durable_board(h).await?, snapshot);

            // Fail the receipt insert at the end of the real paid transaction.
            sqlx::raw_sql(
                "CREATE SEQUENCE p04_write_fault_hits;
                GRANT USAGE ON SEQUENCE p04_write_fault_hits TO oteryn_game_runtime;
                CREATE FUNCTION p04_write_fault() RETURNS trigger LANGUAGE plpgsql AS
                $$ BEGIN PERFORM nextval('p04_write_fault_hits');
                RAISE EXCEPTION 'P04 receipt write fault' USING ERRCODE='23514'; END $$;
                CREATE TRIGGER p04_write_fault BEFORE INSERT ON game_task_board_receipts
                FOR EACH ROW EXECUTE FUNCTION p04_write_fault();",
            )
            .execute(&h.pool)
            .await?;
            let (end, results) = send_until_disconnect(owner, admitted, &reroll, false).await?;
            let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                return Err(format!("write fault ended {end:?}").into());
            };
            assert!(results.is_empty(), "{results:?}");
            assert_eq!(lost.continuity.next_command_id, id + 2);
            assert!(!owner.states.command_ingress.resumable(&lost));
            assert_eq!(durable_board(h).await?, snapshot);
            assert_eq!(token_ledger(h).await?, (1, 1));
            assert_eq!(receipt_count(h, admitted.game_session_id, id + 1).await?, 0);
            assert!(
                sqlx::query_scalar::<_, bool>("SELECT is_called FROM p04_write_fault_hits")
                    .fetch_one(&h.pool)
                    .await?,
                "SQL write fault reached the receipt insertion"
            );
            Ok(())
        },
    )
}

async fn token_ledger(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT balance,(SELECT count(*) FROM game_character_bounty_reroll_token_entries)
         FROM game_character_bounty_reroll_tokens",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn receipt_count(h: &Harness, session: GameSessionId, id: u64) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='command'
         AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric",
    )
    .bind(session.as_bytes().as_slice())
    .bind(id.to_string())
    .fetch_one(&h.pool)
    .await?)
}

async fn send_until_disconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    lose_ack: bool,
) -> TestResult<(ConnectionEnd, Vec<CommandStatus>)> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: wire::COMMAND_TYPE_TASK_BOARD,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let end = tokio::time::timeout(Duration::from_secs(30), async {
        if lose_ack {
            TASK_BOARD_LOST_ACK.scope((), serve).await
        } else {
            serve.await
        }
    })
    .await?;
    drop(server);
    let mut statuses = Vec::new();
    loop {
        let frame = match read_frame(&mut client).await {
            Ok(frame) => frame,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            statuses.push(reply.status);
        }
    }
    Ok((end, statuses))
}

async fn recover_paid_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    action: TaskBoardAction,
    payload: &[u8],
) -> TestResult<(AdmittedSession, wire::full::Reply)> {
    let id = admitted.continuity.next_command_id;
    let session = admitted.game_session_id;
    let reference = CommandRef::new(session, CommandId::new(id).map_err(debug)?);
    let (end, results) = send_until_disconnect(owner, admitted, payload, true).await?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("expected lost acknowledgement, got {end:?}").into());
    };
    assert!(results.is_empty(), "{results:?}");
    assert_eq!(receipt_count(h, session, id).await?, 1);
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );

    super::maintain_ready(owner.root).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current fence read")?
        .ok_or("current fence")?;
    let original = owner
        .root
        .read_task_board_command_receipt(
            owner.character,
            fence,
            TaskBoardCommand {
                cause: QuestCause::Command(reference),
                action,
                payload_binding: payload.to_vec(),
                fee_change: None,
            },
        )
        .await
        .map_err(debug)?
        .ok_or("immutable Task Board receipt")?;
    let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
    let reply =
        projection::full(&original, true, Some(&catalogue.items)).ok_or("receipt projection")?;
    let expected =
        wire::full::encode_reply_with_extensions(&reply, wire::full::Markers::default(), true)
            .map_err(debug)?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        wire::COMMAND_TYPE_TASK_BOARD,
        payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(replay, expected);
    assert_eq!(resumed.continuity.next_command_id, id + 1);
    assert!(resumed.continuity.connection_generation > admitted.continuity.connection_generation);
    assert!(
        !owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    assert_eq!(receipt_count(h, session, id).await?, 1);
    Ok((resumed, reply))
}

#[test]
fn task_board_paid_reroll_replays_after_lost_ack_and_old_generation_cannot_charge() -> TestResult {
    postgres_case(
        "p04_paid_reroll_lost_ack",
        async |owner, h, mut admitted| {
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            assert_eq!(token_ledger(h).await?, (1, 1));
            let payload = request(11, 0, "")?;
            let (mut resumed, reply) =
                recover_paid_command(owner, h, admitted, TaskBoardAction::RerollBounty, &payload)
                    .await?;
            assert_eq!(
                (
                    reply.refusal,
                    reply.bounty.rerolls,
                    reply.bounty.offers.len()
                ),
                (0, 0, 3)
            );
            assert_eq!(token_ledger(h).await?, (0, 2));
            // A fresh paid ordinal would succeed with the replenished balance, but
            // the predecessor still presents its old connection and item fence.
            let query = board(owner, &mut resumed, 4, 0, "").await?;
            assert_eq!(query.bounty, reply.bounty);
            advance_reset(h).await?;
            let claim = command(
                owner,
                &mut resumed,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let saved = durable_board(h).await?;
            let ordinal = resumed.continuity.next_command_id;
            assert!(matches!(
                owner
                    .task_board_wire(admitted, ordinal, wire::COMMAND_TYPE_TASK_BOARD, &payload)
                    .await,
                TaskBoardReply::Rejected
            ));
            assert_eq!(durable_board(h).await?, saved);
            assert_eq!(token_ledger(h).await?, (1, 3));
            assert_eq!(receipt_count(h, resumed.game_session_id, ordinal).await?, 0);
            let charged = board(owner, &mut resumed, 11, 0, "").await?;
            assert_eq!((charged.refusal, charged.bounty.rerolls), (0, 0));
            assert_eq!(token_ledger(h).await?, (0, 4));
            Ok(())
        },
    )
}

async fn advance_reset(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT e.world_id,e.reset_epoch+1,e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest,e.calendar,e.calendar_revision,e.activated_at+interval '7 days',to_char(((e.activated_at+interval '7 days') AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM') FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)")
        .execute(&mut *tx).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=reset_epoch+1")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn task_board_weekly_delivery_replays_after_lost_ack_with_one_debit_and_credit() -> TestResult {
    postgres_case(
        "p04_weekly_delivery_lost_ack",
        async |owner, h, mut admitted| {
            let started = board(owner, &mut admitted, 5, 0, "").await?;
            assert_eq!(started.refusal, 0);
            let delivery = started
                .weekly
                .deliveries
                .first()
                .ok_or("weekly delivery slot")?;
            let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
            let item = catalogue
                .items
                .values()
                .find(|item| item.definition_ref.get() == delivery.item)
                .ok_or("delivery item")?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let entry: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_stash_entries(entry_id,transaction_id,character_id,world_id,definition_key,definition_revision,amount,quantity_before,quantity_after) VALUES($1::uuid,game_character_uuid_v7(),encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6,0,$6)")
            .bind(&entry).bind(id(41).as_slice()).bind(id(42).as_slice()).bind(&item.key).bind(&item.revision)
            .bind(i64::from(delivery.required)).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(&item.key).bind(&item.revision)
            .bind(i64::from(delivery.required)).bind(&entry).execute(&mut *tx).await?;
            tx.commit().await?;

            let before_xp = experience(h).await?;
            let (_resumed, reply) = recover_paid_command(
                owner,
                h,
                admitted,
                TaskBoardAction::Deliver { slot: 0 },
                &request(6, 0, "")?,
            )
            .await?;
            assert_eq!(reply.refusal, 0);
            assert!(
                reply
                    .weekly
                    .deliveries
                    .first()
                    .ok_or("delivered slot")?
                    .delivered
            );
            assert_eq!(reply.weekly.pending_soulseals, 1);
            // Crystal 201189f8 src/io/ioweeklytasks.cpp:989-1029, at admitted level 1.
            assert_eq!(started.weekly.delivery_experience, 50);
            assert_eq!(experience(h).await?, before_xp + 50);
            let debits: Vec<i64> = sqlx::query_scalar(
            "SELECT amount FROM game_character_stash_entries WHERE definition_key=$1 AND quantity_after<quantity_before"
        ).bind(&item.key).fetch_all(&h.pool).await?;
            assert_eq!(debits, [i64::from(delivery.required)]);
            Ok(())
        },
    )
}

#[test]
fn task_board_weekly_kill_awards_recalculate_across_level_up_before_monday_settlement() -> TestResult
{
    postgres_case(
        "p04_weekly_xp_and_reset_snapshot",
        async |owner, h, mut admitted| {
            let start = board(owner, &mut admitted, 5, 0, "").await?;
            let mut data: task_board::full::TaskBoardData =
                serde_json::from_value(durable_board(h).await?)?;
            let weekly = data.weekly.as_mut().ok_or("accepted weekly programme")?;
            let race = weekly
                .kills
                .first()
                .ok_or("specific creature slot")?
                .race
                .clone();
            weekly.any_kills = weekly.any_required - 2;
            let specific = weekly.kills.first_mut().ok_or("specific creature slot")?;
            specific.current = specific.required - 2;
            historical_board(h, &serde_json::to_value(&data)?).await?;

            let (profile, ruleset, revision): (String, String, String) = sqlx::query_as(
            "SELECT profile_revision,ruleset_revision,content_revision FROM game_character_progression_state"
        ).fetch_one(&h.pool).await?;
            let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
            let policy = catalogue
                .progression
                .as_ref()
                .ok_or("progression policy")?
                .policy_for(&profile, &ruleset, &revision)
                .map_err(debug)?;
            use crate::durability::character_progression::{
                ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
            };
            use oteryn_simulation_determinism::ExactI64;

            let before = policy
                .thresholds
                .iter()
                .find(|row| row.level == 83)
                .ok_or("level 83 experience threshold")?
                .minimum_experience
                .get()
                - 1;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "XP seed fence read")?
                .ok_or("XP seed fence")?;
            let occurrence = ExperienceRewardOccurrence::from_bytes([
                21, 21, 21, 21, 21, 21, 0x70, 21, 0x80, 21, 21, 21, 21, 21, 21, 21,
            ])
            .map_err(debug)?;
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let setup = slot
                .commit_experience(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    ExperienceAwardRequest {
                        occurrence,
                        amount: ExactI64::new(before - experience(h).await?),
                        context: policy.context.clone(),
                        policy_revision: policy.policy_revision.clone(),
                        reward_revision: policy.reward_revision.clone(),
                        policy,
                    },
                    None,
                )
                .await
                .map_err(debug)?;
            let ExperienceCommitOutcome::Committed(setup) = setup else {
                return Err(format!("pre-breakpoint XP award: {setup:?}").into());
            };
            assert_eq!(
                (setup.level_after, setup.experience_after.get()),
                (82, before)
            );
            drop(slot);
            owner
                .refresh_quest_session(admitted.game_session_id, true)
                .await;

            for (tag, expected) in [(1, before), (2, before + 162_050 + 165_503)] {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "current fence")?
                    .ok_or("gameplay fence")?;
                let mut occurrence = [29; 16];
                occurrence[0] = tag;
                occurrence[6] = 0x70;
                occurrence[8] = 0x80;
                assert!(owner.credit_task_board_kill(fence, &race, occurrence).await);
                // Crystal 201189f8 src/io/ioweeklytasks.cpp:228-267,989-1029.
                // The any-creature completion levels 82 -> 83 before the race completion.
                assert_eq!(experience(h).await?, expected);
                assert!(owner.credit_task_board_kill(fence, &race, occurrence).await);
                assert_eq!(experience(h).await?, expected);
            }
            let pending = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!((pending.points, pending.soulseals), (0, 0));
            assert_eq!(
                (
                    pending.weekly.pending_points,
                    pending.weekly.pending_soulseals
                ),
                (50, 2)
            );
            advance_reset(h).await?;
            let settled = board(owner, &mut admitted, 4, 0, "").await?;
            // Crystal 201189f8 src/io/ioweeklytasks.cpp:428-519.
            assert_eq!(settled.period, start.period + 7);
            assert!(!settled.weekly.started);
            assert_eq!((settled.points, settled.soulseals), (50, 2));
            assert_eq!(
                settled.weekly_results,
                Some(wire::full::WeeklyResults {
                    period: start.period,
                    points: 50,
                    soulseals: 2,
                })
            );
            assert_eq!(board(owner, &mut admitted, 4, 0, "").await?, settled);
            let daily = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((daily.refusal, daily.bounty.rerolls), (0, 1));
            assert!(daily.bounty.daily_bounty_claimed_for_committed_reset);
            let reroll = board(owner, &mut admitted, 11, 0, "").await?;
            assert_eq!((reroll.refusal, reroll.bounty.rerolls), (0, 0));
            assert_eq!(
                board(owner, &mut admitted, 11, 0, "").await?,
                wire::full::Reply {
                    refusal: 4,
                    ..reroll
                }
            );
            Ok(())
        },
    )
}

#[test]
fn task_board_talisman_upgrade_costs_and_bonus_breakpoints_match_snapshots() -> TestResult {
    postgres_case(
        "p04_talisman_level_snapshot",
        async |owner, h, mut admitted| {
            // Crystal 201189f8 src/io/iobountytasks.cpp:668-670 gives the cost formula.
            // Canary 47dfd51f data/modules/scripts/taskboard/rules.lua:39-67,1188-1238
            // supplies the accepted talisman bonus curve and maximum.
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (key, value) in [
                (task_board::BOUNTY_POINTS, 10_000_i64),
                (task_board::TALISMAN_PATHS[0], 0),
                (task_board::TALISMAN_PATHS[1], 15),
                (task_board::TALISMAN_PATHS[2], 55),
                (task_board::TALISMAN_PATHS[3], 354),
            ] {
                sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$1,$2,$3,character_revision FROM game_character_roots ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
                .bind(key).bind(task_board::QUEST).bind(value).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            let before = board(owner, &mut admitted, 4, 0, "").await?;
            let path = |level, bonus, next_cost| wire::full::TalismanPath {
                level,
                bonus,
                next_cost,
            };
            assert_eq!(
                before.talisman,
                [
                    path(0, 0, 5),
                    path(15, 1000, 185),
                    path(55, 2000, 665),
                    path(354, 9980, 4253)
                ]
            );
            for (slot, balance, level) in [
                (0, 9995, path(1, 300, 17)),
                (1, 9810, path(16, 1025, 197)),
                (2, 9145, path(56, 2010, 677)),
                (3, 4892, path(355, 10000, 0)),
            ] {
                let reply = board(owner, &mut admitted, 18, slot, "").await?;
                assert_eq!(
                    (
                        reply.refusal,
                        reply.bounty_points,
                        reply.talisman[usize::from(slot)]
                    ),
                    (0, balance, level)
                );
            }
            let maximum = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!(
                board(owner, &mut admitted, 18, 3, "").await?,
                wire::full::Reply {
                    refusal: 6,
                    ..maximum
                }
            );
            Ok(())
        },
    )
}

#[test]
fn task_board_rejects_when_the_ingress_cannot_bind_the_receipt_owner() -> TestResult {
    postgres_case("p04_failed_receipt_binding", async |owner, h, admitted| {
        use crate::gameplay_transport::tcp_tls::read_frame;
        use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

        let id = admitted.continuity.next_command_id;
        let payload = request(17, 0, "")?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: id,
                command_type: wire::COMMAND_TYPE_TASK_BOARD,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let fee_read = Arc::new(tokio::sync::Notify::new());
        let bind = Arc::new(tokio::sync::Notify::new());
        let serving = async {
            let end = crate::gameplay_transport::task_board::TASK_BOARD_FEE_READ
                .scope(
                    (Arc::clone(&fee_read), Arc::clone(&bind)),
                    serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
                )
                .await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            write_frame(&mut client, &frame).await?;
            // Drop the remembered command after a successful fee read and before binding.
            fee_read.notified().await;
            owner
                .states
                .command_ingress
                .forget(admitted.game_session_id);
            bind.notify_one();
            loop {
                let frame = read_frame(&mut client).await?;
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                if env.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(env.payload()).map_err(debug)?;
                    assert_eq!(
                        (reply.command_id, reply.status, reply.payload),
                        (id, CommandStatus::Rejected, &[][..])
                    );
                    break;
                }
            }
            client.shutdown().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serving, driving)
        })
        .await?;
        result?;
        assert_eq!(receipt_count(h, admitted.game_session_id, id).await?, 0);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_task_boards")
                .fetch_one(&h.pool)
                .await?,
            0
        );
        Ok(())
    })
}

#[test]
fn task_board_gold_bounty_requires_matching_kills_and_credits_fixed_rewards() -> TestResult {
    postgres_case(
        "p04_bounty_reward_snapshot",
        async |owner, h, mut admitted| {
            use task_board::full::{BountyStatus, BountyTask, TaskBoardData};

            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            assert_eq!(board(owner, &mut admitted, 11, 0, "").await?.refusal, 0);
            let mut data: TaskBoardData = serde_json::from_value(durable_board(h).await?)?;
            data.bounty.state = BountyStatus::Active;
            data.bounty.offers.clear();
            // Fixed historical Gold roll from Crystal 201189f8 iobountytasks.cpp:
            // 249-266 and 600-665. Beginner costs 50 kills at the lower bound,
            // gives 3 * 4 points and 5 * 30 * 4 XP for a Rat.
            data.bounty.active = Some(BountyTask {
                content_generation: None,
                rarity_bonus_raised_grade: None,
                race: "oteryn:creature.rat".into(),
                required: 50,
                current: 48,
                experience: 600,
                points: 12,
                grade: 2,
                slot: 0,
                difficulty: 0,
                elite: false,
                dust: 0,
            });
            historical_board(h, &serde_json::to_value(data)?).await?;
            let before = experience(h).await?;
            for (tag, race, kills, state) in [
                (1, "oteryn:creature.cave_rat", 48, 2),
                (2, "oteryn:creature.rat", 49, 2),
                (3, "oteryn:creature.rat", 50, 3),
            ] {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "current fence")?
                    .ok_or("gameplay fence")?;
                let mut occurrence = [28; 16];
                occurrence[0] = tag;
                occurrence[6] = 0x70;
                occurrence[8] = 0x80;
                assert!(owner.credit_task_board_kill(fence, race, occurrence).await);
                let reply = board(owner, &mut admitted, 4, 0, "").await?;
                assert_eq!(reply.bounty.state, state);
                assert_eq!(reply.bounty.current, kills);
                assert_eq!((reply.bounty_points, reply.bounty.rerolls), (0, 0));
                assert_eq!(experience(h).await?, before);
            }
            let paid = board(owner, &mut admitted, 9, 0, "").await?;
            assert_eq!(
                (paid.refusal, paid.bounty_points, paid.bounty.rerolls),
                (0, 12, 1)
            );
            assert_eq!(experience(h).await?, before + 600);
            Ok(())
        },
    )
}

async fn historical_board(h: &Harness, body: &serde_json::Value) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_task_boards SET body=$1")
        .bind(body)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?,
    )
}
use std::sync::Arc;
use std::time::Duration;

use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::quest_state::QuestCause;
use crate::durability::task_board::TaskBoardCommand;
use crate::foundation::{CommandId, CommandRef, CommandStatus, GameSessionId, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::task_board::{TASK_BOARD_LOST_ACK, TaskBoardReply, projection};
use crate::gameplay_transport::tcp_tls::write_frame;
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_quests::quest::task_board::{self, full::TaskBoardAction};
use oteryn_protocol_oteryn::task_board as wire;
use tokio::io::AsyncWriteExt;

fn postgres_case(
    name: &'static str,
    exercise: impl for<'a, 'f, 's> AsyncFnOnce(
        &ComposedFreshAdmission<'a, 'f, 's>,
        &Harness,
        AdmittedSession,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
            let result = async {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let recovery = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
                let world = WorldId::decode(&id(42)).map_err(debug)?;
                let (controller, pin) =
                    crate::content::native_gameplay::test_support::cosmetics_fixture::activated_with_optional_cosmetics(
                        world,
                        Some(include_bytes!("../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json")),
                        None,
                    );
                let room = pin.qualified_room().clone();
                let channel_pin = ChannelContentPin::from_activation(
                    world,
                    pin.activation_sequence(),
                    pin.identity().server_artifact_digest(),
                    pin.identity().client_artifact_digest(),
                    pin.frame_binding().digest(),
                    room.map_revision_digest(),
                    (2, 11, -7),
                );
                let deps = Dependencies::with_content(
                    channel_pin,
                    room,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let mut owner = deps.owner(&h, &authority);
                owner.evidence = &recovery.evidence;
                owner.active_generation = controller.active();
                let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
                owner.quest_catalogue = Some(Arc::new(
                    task_board::extend(lowered.catalogue()).map_err(debug)?,
                ));
                let mut admitted = deps.admitted;
                {
                    let mut runtime = owner.runtime.lock().await;
                    runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                    runtime.bind_attacker_lease(
                        deps.actor,
                        admitted.game_session_id,
                        crate::foundation::CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        ).map_err(debug)?,
                    ).map_err(debug)?;
                }
                deps.initialize(&owner).await;
                owner.admit_progression_session(&mut admitted).await;
                assert!(owner.progression_binding(admitted.game_session_id).is_some());
                owner.refresh_quest_session(admitted.game_session_id, true).await;
                let current = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(admitted.game_session_id)
                    .await?.0;
                admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                assert!(admitted.item_fence.is_some());
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[1, wire::CAPABILITY_TASK_BOARD_V1,
                        wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
                        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
                        wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_CLAIMED_V1],
                ).ok_or("Task Board capabilities")?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'p04-map',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,TIMESTAMPTZ '2026-11-09 05:00:00+00','2026-11')")
                    .bind(world.as_bytes().as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
                    .bind(pin.identity().client_artifact_digest().as_slice())
                    .bind(pin.frame_binding().digest().as_slice()).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,0)")
                    .bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
                tx.commit().await?;
                exercise(&owner, &h, admitted).await
            }.await;
            h.cleanup().await?;
            result?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

fn request(action: u8, selection: u16, race: &str) -> TestResult<Vec<u8>> {
    wire::full::encode_request(&wire::full::Request {
        action,
        selection,
        race: race.into(),
    })
    .map_err(debug)
}

async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult<wire::full::Reply> {
    let next = admitted.continuity.next_command_id;
    let (status, raw) =
        super::boss_encounter_fixtures::exchange_kind(owner, admitted, next, kind, payload).await?;
    assert_eq!(status, CommandStatus::Accepted);
    if std::env::var_os("OTERYN_P04_CAPTURE_WIRE").is_some() {
        use std::fmt::Write;
        let mut bytes = String::with_capacity(raw.len() * 2);
        for byte in &raw {
            write!(&mut bytes, "{byte:02x}")?;
        }
        let action = wire::full::decode_request(payload).map_err(debug)?.action;
        println!("P04_WIRE {next} {kind} {action} {bytes}");
    }
    Ok(wire::full::decode_reply_with_extensions(&raw, false, true)
        .map_err(debug)?
        .0)
}

async fn board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: u8,
    selection: u16,
    race: &str,
) -> TestResult<wire::full::Reply> {
    command(
        owner,
        admitted,
        wire::COMMAND_TYPE_TASK_BOARD,
        &request(action, selection, race)?,
    )
    .await
}

async fn durable_board(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(
        sqlx::query_scalar("SELECT body FROM game_character_task_boards")
            .fetch_one(&h.pool)
            .await?,
    )
}

#[test]
fn task_board_refuses_unknown_creature_and_exhausted_list_and_offer_selections() -> TestResult {
    postgres_case(
        "p04_list_and_offer_limits",
        async |owner, h, mut admitted| {
            // Historical input has all five list slots unlocked and one prior offer
            // available. The requests below still go through the admitted wire route.
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let generated = board(owner, &mut admitted, 11, 0, "").await?;
            assert_eq!(
                (
                    generated.refusal,
                    generated.bounty.rerolls,
                    generated.bounty.offers.len()
                ),
                (0, 0, 3)
            );
            let mut data: task_board::full::TaskBoardData =
                serde_json::from_value(durable_board(h).await?)?;
            for slot in &mut data.bounty.lists {
                slot.unlocked = true;
            }
            data.bounty.offers.truncate(1);
            let saved = serde_json::to_value(data)?;
            historical_board(h, &saved).await?;
            let baseline = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!(baseline.bounty.offers.len(), 1);
            for (action, slot, race, refusal) in [
                (13, 0, "oteryn:creature.p04_unknown", 1),
                (14, 0, "oteryn:creature.p04_unknown", 1),
                (15, 0, "", 6),
                (8, 1, "", 1),
            ] {
                let reply = board(owner, &mut admitted, action, slot, race).await?;
                assert_eq!(
                    reply,
                    wire::full::Reply {
                        refusal,
                        ..baseline.clone()
                    },
                    "action {action}"
                );
                assert_eq!(durable_board(h).await?, saved);
            }
            Ok(())
        },
    )
}

#[test]
fn task_board_read_fault_rejects_and_write_fault_leaves_paid_command_pending() -> TestResult {
    postgres_case(
        "p04_read_and_write_faults",
        async |owner, h, mut admitted| {
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let snapshot = durable_board(h).await?;
            let reroll = request(11, 0, "")?;
            let id = admitted.continuity.next_command_id;
            sqlx::query(
                "ALTER TABLE game_character_task_boards RENAME COLUMN body TO p04_unreadable",
            )
            .execute(&h.pool)
            .await?;
            let read = super::boss_encounter_fixtures::exchange_kind(
                owner,
                &mut admitted,
                id,
                wire::COMMAND_TYPE_TASK_BOARD,
                &reroll,
            )
            .await;
            sqlx::query(
                "ALTER TABLE game_character_task_boards RENAME COLUMN p04_unreadable TO body",
            )
            .execute(&h.pool)
            .await?;
            assert_eq!(read?, (CommandStatus::Rejected, Vec::new()));
            assert_eq!(admitted.continuity.next_command_id, id + 1);
            assert_eq!(durable_board(h).await?, snapshot);

            // Fail the receipt insert at the end of the real paid transaction.
            sqlx::raw_sql(
                "CREATE SEQUENCE p04_write_fault_hits;
                GRANT USAGE ON SEQUENCE p04_write_fault_hits TO oteryn_game_runtime;
                CREATE FUNCTION p04_write_fault() RETURNS trigger LANGUAGE plpgsql AS
                $$ BEGIN PERFORM nextval('p04_write_fault_hits');
                RAISE EXCEPTION 'P04 receipt write fault' USING ERRCODE='23514'; END $$;
                CREATE TRIGGER p04_write_fault BEFORE INSERT ON game_task_board_receipts
                FOR EACH ROW EXECUTE FUNCTION p04_write_fault();",
            )
            .execute(&h.pool)
            .await?;
            let (end, results) = send_until_disconnect(owner, admitted, &reroll, false).await?;
            let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
                return Err(format!("write fault ended {end:?}").into());
            };
            assert!(results.is_empty(), "{results:?}");
            assert_eq!(lost.continuity.next_command_id, id + 2);
            assert!(!owner.states.command_ingress.resumable(&lost));
            assert_eq!(durable_board(h).await?, snapshot);
            assert_eq!(token_ledger(h).await?, (1, 1));
            assert_eq!(receipt_count(h, admitted.game_session_id, id + 1).await?, 0);
            assert!(
                sqlx::query_scalar::<_, bool>("SELECT is_called FROM p04_write_fault_hits")
                    .fetch_one(&h.pool)
                    .await?,
                "SQL write fault reached the receipt insertion"
            );
            Ok(())
        },
    )
}

async fn token_ledger(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT balance,(SELECT count(*) FROM game_character_bounty_reroll_token_entries)
         FROM game_character_bounty_reroll_tokens",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn receipt_count(h: &Harness, session: GameSessionId, id: u64) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='command'
         AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric",
    )
    .bind(session.as_bytes().as_slice())
    .bind(id.to_string())
    .fetch_one(&h.pool)
    .await?)
}

async fn send_until_disconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    payload: &[u8],
    lose_ack: bool,
) -> TestResult<(ConnectionEnd, Vec<CommandStatus>)> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: admitted.continuity.next_command_id,
            command_type: wire::COMMAND_TYPE_TASK_BOARD,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let end = tokio::time::timeout(Duration::from_secs(30), async {
        if lose_ack {
            TASK_BOARD_LOST_ACK.scope((), serve).await
        } else {
            serve.await
        }
    })
    .await?;
    drop(server);
    let mut statuses = Vec::new();
    loop {
        let frame = match read_frame(&mut client).await {
            Ok(frame) => frame,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            statuses.push(reply.status);
        }
    }
    Ok((end, statuses))
}

async fn recover_paid_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    action: TaskBoardAction,
    payload: &[u8],
) -> TestResult<(AdmittedSession, wire::full::Reply)> {
    let id = admitted.continuity.next_command_id;
    let session = admitted.game_session_id;
    let reference = CommandRef::new(session, CommandId::new(id).map_err(debug)?);
    let (end, results) = send_until_disconnect(owner, admitted, payload, true).await?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("expected lost acknowledgement, got {end:?}").into());
    };
    assert!(results.is_empty(), "{results:?}");
    assert_eq!(receipt_count(h, session, id).await?, 1);
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );

    super::maintain_ready(owner.root).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "current fence read")?
        .ok_or("current fence")?;
    let original = owner
        .root
        .read_task_board_command_receipt(
            owner.character,
            fence,
            TaskBoardCommand {
                cause: QuestCause::Command(reference),
                action,
                payload_binding: payload.to_vec(),
                fee_change: None,
            },
        )
        .await
        .map_err(debug)?
        .ok_or("immutable Task Board receipt")?;
    let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
    let reply =
        projection::full(&original, true, Some(&catalogue.items)).ok_or("receipt projection")?;
    let expected =
        wire::full::encode_reply_with_extensions(&reply, wire::full::Markers::default(), true)
            .map_err(debug)?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        wire::COMMAND_TYPE_TASK_BOARD,
        payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(replay, expected);
    assert_eq!(resumed.continuity.next_command_id, id + 1);
    assert!(resumed.continuity.connection_generation > admitted.continuity.connection_generation);
    assert!(
        !owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    assert_eq!(receipt_count(h, session, id).await?, 1);
    Ok((resumed, reply))
}

#[test]
fn task_board_paid_reroll_replays_after_lost_ack_and_old_generation_cannot_charge() -> TestResult {
    postgres_case(
        "p04_paid_reroll_lost_ack",
        async |owner, h, mut admitted| {
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            assert_eq!(token_ledger(h).await?, (1, 1));
            let payload = request(11, 0, "")?;
            let (mut resumed, reply) =
                recover_paid_command(owner, h, admitted, TaskBoardAction::RerollBounty, &payload)
                    .await?;
            assert_eq!(
                (
                    reply.refusal,
                    reply.bounty.rerolls,
                    reply.bounty.offers.len()
                ),
                (0, 0, 3)
            );
            assert_eq!(token_ledger(h).await?, (0, 2));
            // A fresh paid ordinal would succeed with the replenished balance, but
            // the predecessor still presents its old connection and item fence.
            let query = board(owner, &mut resumed, 4, 0, "").await?;
            assert_eq!(query.bounty, reply.bounty);
            advance_reset(h).await?;
            let claim = command(
                owner,
                &mut resumed,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let saved = durable_board(h).await?;
            let ordinal = resumed.continuity.next_command_id;
            assert!(matches!(
                owner
                    .task_board_wire(admitted, ordinal, wire::COMMAND_TYPE_TASK_BOARD, &payload)
                    .await,
                TaskBoardReply::Rejected
            ));
            assert_eq!(durable_board(h).await?, saved);
            assert_eq!(token_ledger(h).await?, (1, 3));
            assert_eq!(receipt_count(h, resumed.game_session_id, ordinal).await?, 0);
            let charged = board(owner, &mut resumed, 11, 0, "").await?;
            assert_eq!((charged.refusal, charged.bounty.rerolls), (0, 0));
            assert_eq!(token_ledger(h).await?, (0, 4));
            Ok(())
        },
    )
}

async fn advance_reset(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) SELECT e.world_id,e.reset_epoch+1,e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest,e.calendar,e.calendar_revision,e.activated_at+interval '7 days',to_char(((e.activated_at+interval '7 days') AT TIME ZONE 'Europe/Berlin')-interval '6 hours','YYYY-MM') FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)")
        .execute(&mut *tx).await?;
    sqlx::query("UPDATE game_world_reset_active SET reset_epoch=reset_epoch+1")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn task_board_weekly_delivery_replays_after_lost_ack_with_one_debit_and_credit() -> TestResult {
    postgres_case(
        "p04_weekly_delivery_lost_ack",
        async |owner, h, mut admitted| {
            let started = board(owner, &mut admitted, 5, 0, "").await?;
            assert_eq!(started.refusal, 0);
            let delivery = started
                .weekly
                .deliveries
                .first()
                .ok_or("weekly delivery slot")?;
            let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
            let item = catalogue
                .items
                .values()
                .find(|item| item.definition_ref.get() == delivery.item)
                .ok_or("delivery item")?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let entry: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
                .fetch_one(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_stash_entries(entry_id,transaction_id,character_id,world_id,definition_key,definition_revision,amount,quantity_before,quantity_after) VALUES($1::uuid,game_character_uuid_v7(),encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6,0,$6)")
            .bind(&entry).bind(id(41).as_slice()).bind(id(42).as_slice()).bind(&item.key).bind(&item.revision)
            .bind(i64::from(delivery.required)).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(&item.key).bind(&item.revision)
            .bind(i64::from(delivery.required)).bind(&entry).execute(&mut *tx).await?;
            tx.commit().await?;

            let before_xp = experience(h).await?;
            let (_resumed, reply) = recover_paid_command(
                owner,
                h,
                admitted,
                TaskBoardAction::Deliver { slot: 0 },
                &request(6, 0, "")?,
            )
            .await?;
            assert_eq!(reply.refusal, 0);
            assert!(
                reply
                    .weekly
                    .deliveries
                    .first()
                    .ok_or("delivered slot")?
                    .delivered
            );
            assert_eq!(reply.weekly.pending_soulseals, 1);
            // Crystal 201189f8 src/io/ioweeklytasks.cpp:989-1029, at admitted level 1.
            assert_eq!(started.weekly.delivery_experience, 50);
            assert_eq!(experience(h).await?, before_xp + 50);
            let debits: Vec<i64> = sqlx::query_scalar(
            "SELECT amount FROM game_character_stash_entries WHERE definition_key=$1 AND quantity_after<quantity_before"
        ).bind(&item.key).fetch_all(&h.pool).await?;
            assert_eq!(debits, [i64::from(delivery.required)]);
            Ok(())
        },
    )
}

#[test]
fn task_board_weekly_kill_awards_recalculate_across_level_up_before_monday_settlement() -> TestResult
{
    postgres_case(
        "p04_weekly_xp_and_reset_snapshot",
        async |owner, h, mut admitted| {
            let start = board(owner, &mut admitted, 5, 0, "").await?;
            let mut data: task_board::full::TaskBoardData =
                serde_json::from_value(durable_board(h).await?)?;
            let weekly = data.weekly.as_mut().ok_or("accepted weekly programme")?;
            let race = weekly
                .kills
                .first()
                .ok_or("specific creature slot")?
                .race
                .clone();
            weekly.any_kills = weekly.any_required - 2;
            let specific = weekly.kills.first_mut().ok_or("specific creature slot")?;
            specific.current = specific.required - 2;
            historical_board(h, &serde_json::to_value(&data)?).await?;

            let (profile, ruleset, revision): (String, String, String) = sqlx::query_as(
            "SELECT profile_revision,ruleset_revision,content_revision FROM game_character_progression_state"
        ).fetch_one(&h.pool).await?;
            let catalogue = owner.shared_task_board_catalogue().ok_or("catalogue")?;
            let policy = catalogue
                .progression
                .as_ref()
                .ok_or("progression policy")?
                .policy_for(&profile, &ruleset, &revision)
                .map_err(debug)?;
            use crate::durability::character_progression::{
                ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
            };
            use oteryn_simulation_determinism::ExactI64;

            let before = policy
                .thresholds
                .iter()
                .find(|row| row.level == 83)
                .ok_or("level 83 experience threshold")?
                .minimum_experience
                .get()
                - 1;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "XP seed fence read")?
                .ok_or("XP seed fence")?;
            let occurrence = ExperienceRewardOccurrence::from_bytes([
                21, 21, 21, 21, 21, 21, 0x70, 21, 0x80, 21, 21, 21, 21, 21, 21, 21,
            ])
            .map_err(debug)?;
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let setup = slot
                .commit_experience(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    ExperienceAwardRequest {
                        occurrence,
                        amount: ExactI64::new(before - experience(h).await?),
                        context: policy.context.clone(),
                        policy_revision: policy.policy_revision.clone(),
                        reward_revision: policy.reward_revision.clone(),
                        policy,
                    },
                    None,
                )
                .await
                .map_err(debug)?;
            let ExperienceCommitOutcome::Committed(setup) = setup else {
                return Err(format!("pre-breakpoint XP award: {setup:?}").into());
            };
            assert_eq!(
                (setup.level_after, setup.experience_after.get()),
                (82, before)
            );
            drop(slot);
            owner
                .refresh_quest_session(admitted.game_session_id, true)
                .await;

            for (tag, expected) in [(1, before), (2, before + 162_050 + 165_503)] {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "current fence")?
                    .ok_or("gameplay fence")?;
                let mut occurrence = [29; 16];
                occurrence[0] = tag;
                occurrence[6] = 0x70;
                occurrence[8] = 0x80;
                assert!(owner.credit_task_board_kill(fence, &race, occurrence).await);
                // Crystal 201189f8 src/io/ioweeklytasks.cpp:228-267,989-1029.
                // The any-creature completion levels 82 -> 83 before the race completion.
                assert_eq!(experience(h).await?, expected);
                assert!(owner.credit_task_board_kill(fence, &race, occurrence).await);
                assert_eq!(experience(h).await?, expected);
            }
            let pending = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!((pending.points, pending.soulseals), (0, 0));
            assert_eq!(
                (
                    pending.weekly.pending_points,
                    pending.weekly.pending_soulseals
                ),
                (50, 2)
            );
            advance_reset(h).await?;
            let settled = board(owner, &mut admitted, 4, 0, "").await?;
            // Crystal 201189f8 src/io/ioweeklytasks.cpp:428-519.
            assert_eq!(settled.period, start.period + 7);
            assert!(!settled.weekly.started);
            assert_eq!((settled.points, settled.soulseals), (50, 2));
            assert_eq!(
                settled.weekly_results,
                Some(wire::full::WeeklyResults {
                    period: start.period,
                    points: 50,
                    soulseals: 2,
                })
            );
            assert_eq!(board(owner, &mut admitted, 4, 0, "").await?, settled);
            let daily = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((daily.refusal, daily.bounty.rerolls), (0, 1));
            assert!(daily.bounty.daily_bounty_claimed_for_committed_reset);
            let reroll = board(owner, &mut admitted, 11, 0, "").await?;
            assert_eq!((reroll.refusal, reroll.bounty.rerolls), (0, 0));
            assert_eq!(
                board(owner, &mut admitted, 11, 0, "").await?,
                wire::full::Reply {
                    refusal: 4,
                    ..reroll
                }
            );
            Ok(())
        },
    )
}

#[test]
fn task_board_talisman_upgrade_costs_and_bonus_breakpoints_match_snapshots() -> TestResult {
    postgres_case(
        "p04_talisman_level_snapshot",
        async |owner, h, mut admitted| {
            // Crystal 201189f8 src/io/iobountytasks.cpp:668-670 gives the cost formula.
            // Canary 47dfd51f data/modules/scripts/taskboard/rules.lua:39-67,1188-1238
            // supplies the accepted talisman bonus curve and maximum.
            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (key, value) in [
                (task_board::BOUNTY_POINTS, 10_000_i64),
                (task_board::TALISMAN_PATHS[0], 0),
                (task_board::TALISMAN_PATHS[1], 15),
                (task_board::TALISMAN_PATHS[2], 55),
                (task_board::TALISMAN_PATHS[3], 354),
            ] {
                sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$1,$2,$3,character_revision FROM game_character_roots ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
                .bind(key).bind(task_board::QUEST).bind(value).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            let before = board(owner, &mut admitted, 4, 0, "").await?;
            let path = |level, bonus, next_cost| wire::full::TalismanPath {
                level,
                bonus,
                next_cost,
            };
            assert_eq!(
                before.talisman,
                [
                    path(0, 0, 5),
                    path(15, 1000, 185),
                    path(55, 2000, 665),
                    path(354, 9980, 4253)
                ]
            );
            for (slot, balance, level) in [
                (0, 9995, path(1, 300, 17)),
                (1, 9810, path(16, 1025, 197)),
                (2, 9145, path(56, 2010, 677)),
                (3, 4892, path(355, 10000, 0)),
            ] {
                let reply = board(owner, &mut admitted, 18, slot, "").await?;
                assert_eq!(
                    (
                        reply.refusal,
                        reply.bounty_points,
                        reply.talisman[usize::from(slot)]
                    ),
                    (0, balance, level)
                );
            }
            let maximum = board(owner, &mut admitted, 4, 0, "").await?;
            assert_eq!(
                board(owner, &mut admitted, 18, 3, "").await?,
                wire::full::Reply {
                    refusal: 6,
                    ..maximum
                }
            );
            Ok(())
        },
    )
}

#[test]
fn task_board_rejects_when_the_ingress_cannot_bind_the_receipt_owner() -> TestResult {
    postgres_case("p04_failed_receipt_binding", async |owner, h, admitted| {
        use crate::gameplay_transport::tcp_tls::read_frame;
        use oteryn_protocol_oteryn::{MessageType, decode_command_result, decode_wire_envelope};

        let id = admitted.continuity.next_command_id;
        let payload = request(17, 0, "")?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: id,
                command_type: wire::COMMAND_TYPE_TASK_BOARD,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            let mut blocker = h.pool.begin().await?;
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *blocker)
                .await?;
            sqlx::query("LOCK TABLE game_item_container_slots IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *blocker)
                .await?;
            write_frame(&mut client, &frame).await?;
            // The fee preread is after the route has remembered the wire and
            // before the receipt owner binds it. Retire only this ingress record.
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                     AND $1=ANY(pg_blocking_pids(pid))
                     AND query LIKE 'SELECT s.item_instance_id::text, i.definition_family,%game_item_container_slots s%')"
                ).bind(pid).fetch_one(&h.pool).await?;
                if waiting {
                    break;
                }
                tokio::task::yield_now().await;
            }
            owner
                .states
                .command_ingress
                .forget(admitted.game_session_id);
            blocker.rollback().await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let env = decode_wire_envelope(&frame).map_err(debug)?;
                if env.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(env.payload()).map_err(debug)?;
                    assert_eq!(
                        (reply.command_id, reply.status, reply.payload),
                        (id, CommandStatus::Rejected, &[][..])
                    );
                    break;
                }
            }
            client.shutdown().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (_, result) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(serving, driving)
        })
        .await?;
        result?;
        assert_eq!(receipt_count(h, admitted.game_session_id, id).await?, 0);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_task_boards")
                .fetch_one(&h.pool)
                .await?,
            0
        );
        Ok(())
    })
}

#[test]
fn task_board_gold_bounty_requires_matching_kills_and_credits_fixed_rewards() -> TestResult {
    postgres_case(
        "p04_bounty_reward_snapshot",
        async |owner, h, mut admitted| {
            use task_board::full::{BountyStatus, BountyTask, TaskBoardData};

            let claim = command(
                owner,
                &mut admitted,
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                &request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, "")?,
            )
            .await?;
            assert_eq!((claim.refusal, claim.bounty.rerolls), (0, 1));
            assert_eq!(board(owner, &mut admitted, 11, 0, "").await?.refusal, 0);
            let mut data: TaskBoardData = serde_json::from_value(durable_board(h).await?)?;
            data.bounty.state = BountyStatus::Active;
            data.bounty.offers.clear();
            // Fixed historical Gold roll from Crystal 201189f8 iobountytasks.cpp:
            // 249-266 and 600-665. Beginner costs 50 kills at the lower bound,
            // gives 3 * 4 points and 5 * 30 * 4 XP for a Rat.
            data.bounty.active = Some(BountyTask {
                content_generation: None,
                rarity_bonus_raised_grade: None,
                race: "oteryn:creature.rat".into(),
                required: 50,
                current: 48,
                experience: 600,
                points: 12,
                grade: 2,
                slot: 0,
                difficulty: 0,
                elite: false,
                dust: 0,
            });
            historical_board(h, &serde_json::to_value(data)?).await?;
            let before = experience(h).await?;
            for (tag, race, kills, state) in [
                (1, "oteryn:creature.cave_rat", 48, 2),
                (2, "oteryn:creature.rat", 49, 2),
                (3, "oteryn:creature.rat", 50, 3),
            ] {
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "current fence")?
                    .ok_or("gameplay fence")?;
                let mut occurrence = [28; 16];
                occurrence[0] = tag;
                occurrence[6] = 0x70;
                occurrence[8] = 0x80;
                assert!(owner.credit_task_board_kill(fence, race, occurrence).await);
                let reply = board(owner, &mut admitted, 4, 0, "").await?;
                assert_eq!(reply.bounty.state, state);
                assert_eq!(reply.bounty.current, kills);
                assert_eq!((reply.bounty_points, reply.bounty.rerolls), (0, 0));
                assert_eq!(experience(h).await?, before);
            }
            let paid = board(owner, &mut admitted, 9, 0, "").await?;
            assert_eq!(
                (paid.refusal, paid.bounty_points, paid.bounty.rerolls),
                (0, 12, 1)
            );
            assert_eq!(experience(h).await?, before + 600);
            Ok(())
        },
    )
}

async fn historical_board(h: &Harness, body: &serde_json::Value) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_character_task_boards SET body=$1")
        .bind(body)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&h.pool)
            .await?,
    )
}
