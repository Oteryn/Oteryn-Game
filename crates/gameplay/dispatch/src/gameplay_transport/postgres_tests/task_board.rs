//! TASKBOARD-1: expanded commands use real admitted bytes, fenced receipts, custody,
//! a real auto-attack kill, completion XP and the committed reset owner.
//! The setup is the kill reward end-to-end fixture's (production generation, Thalom open cells).
#![allow(clippy::expect_used)]

use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::task_board;
use oteryn_protocol_oteryn::task_board as wire;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

use super::fixture::{Harness, debug, id, run};
use super::{TestResult, prepare_current_session};
use crate::domain::forge_creature::ForgeCreature;
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandStatus, GameSessionId, MessageType, MovementLocalPosition,
    NodeId, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome, IDLE_LIVENESS,
    SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::kill_reward::DrainOutcome;
use crate::gameplay_transport::{ComposedFreshAdmission, character_gameplay_fence};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

#[path = "task_board/capacity_case.rs"]
mod capacity_case;
#[path = "task_board/cosmetic_cases.rs"]
mod cosmetic_cases;
#[path = "task_board/new_balance_case.rs"]
mod currency_case;
#[path = "task_board/delivery_publication.rs"]
mod delivery_publication;
#[path = "task_board/depot_case.rs"]
mod depot_case;
#[path = "task_board/elite_case.rs"]
mod elite_case;
#[path = "task_board/outfit_catalogues.rs"]
mod outfit_catalogues;
#[path = "task_board/progression_case.rs"]
mod progression_case;
#[path = "task_board/read_failures.rs"]
mod read_failures;
#[path = "task_board/rollback_cases.rs"]
mod rollback_cases;
#[path = "task_board/scenarios.rs"]
mod scenarios;
#[path = "task_board/token_case.rs"]
mod token_case;
#[path = "task_board/training_holder.rs"]
mod training_holder;
use rollback_cases::{RollbackFault, assert_rollback_refusal};
use scenarios::*;

const OPEN_PLAYER: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: -7,
};
const OPEN_RAT: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};
const PASS: Duration = Duration::from_secs(3);
// The admitted level is eight: the existing hunting XP owner applies
// floor(5 * (1200 + (1200 - 25 * (8 - 2))) / 1200) = 9.
const RAT_XP_AT_LEVEL_8: i64 = 9;

#[test]
fn task_board_real_dispatch_weekly_bounty_custody_reset_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        eprintln!("<TASK_BOARD> POSTGRES_CASE_SKIPPED: OTERYN_TEST_POSTGRES_ADMIN_URL is not set");
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-e2e", scenario)
}

fn request(action: u8, task: u8) -> Vec<u8> {
    wire::encode_task_board_request(&wire::TaskBoardRequest { action, task }).expect("request")
}

type CommandReplies = Vec<(u64, CommandStatus, Vec<u8>)>;

/// Normal exchanges must retain one terminal result for every supplied command.
async fn serve_from(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    first: u64,
    payloads: &[Vec<u8>],
) -> TestResult<CommandReplies> {
    let (end, values) = serve_attempt(owner, admitted, first, payloads).await?;
    assert_eq!(values.len(), payloads.len(), "{end:?}; {values:?}");
    Ok(values)
}

/// The same real connection exchange also exposes its end for isolated rollback cases.
async fn serve_attempt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    first: u64,
    payloads: &[Vec<u8>],
) -> TestResult<(ConnectionEnd, CommandReplies)> {
    serve_attempt_kind(
        owner,
        admitted,
        first,
        payloads,
        wire::COMMAND_TYPE_TASK_BOARD,
    )
    .await
}

async fn serve_attempt_kind(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    first: u64,
    payloads: &[Vec<u8>],
    kind: u32,
) -> TestResult<(ConnectionEnd, CommandReplies)> {
    serve_exchange(owner, admitted, first, payloads, kind, false).await
}

/// A closed client side ends the connection before a parked command gets its turn, so
/// `await_replies` keeps that side open until every command has its result.
async fn serve_exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    first: u64,
    payloads: &[Vec<u8>],
    kind: u32,
    await_replies: bool,
) -> TestResult<(ConnectionEnd, CommandReplies)> {
    let mut input = Vec::new();
    for (command_id, payload) in (first..).zip(payloads) {
        let bytes = oteryn_protocol_oteryn::encode_client_command(
            admitted.continuity.connection_generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(bytes.len())?.to_be_bytes());
        input.extend(bytes);
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(&input).await?;
    let mut output = Vec::new();
    let end = if await_replies {
        let current = *admitted;
        let serving =
            async move { serve_admitted(&mut server, current, owner, IDLE_LIVENESS).await };
        let reading = async {
            while command_replies(&output)?.len() < payloads.len()
                && client.read_buf(&mut output).await? > 0
            {}
            client.shutdown().await?;
            TestResult::Ok(())
        };
        let (end, read) = tokio::join!(Box::pin(serving), reading);
        read?;
        end
    } else {
        client.shutdown().await?;
        let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        assert_eq!(current.game_session_id, admitted.game_session_id);
        assert_eq!(
            current.continuity.connection_generation,
            admitted.continuity.connection_generation
        );
        *admitted = *current;
    }
    Ok((end, command_replies(&output)?))
}

/// The command results of every complete frame in `output`.
fn command_replies(output: &[u8]) -> TestResult<CommandReplies> {
    let mut cursor = 0;
    let mut values = Vec::new();
    while let Some(prefix) = output.get(cursor..cursor + 4) {
        let length = u32::from_be_bytes(prefix.try_into()?) as usize;
        let Some(frame) = output.get(cursor + 4..cursor + 4 + length) else {
            break;
        };
        let envelope = decode_wire_envelope(frame).map_err(debug)?;
        cursor += length + 4;
        if envelope.message_type() == MessageType::CommandResult {
            let value =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            values.push((value.command_id, value.status, value.payload.to_vec()));
        }
    }
    Ok(values)
}

async fn task_board_lost_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    harness: &Harness,
    case: LostAckCase,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{session_ingress::UseReceipt, task_board::TASK_BOARD_LOST_ACK};

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            1,
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
            wire::full::CAPABILITY_TASK_BOARD_DAILY_BOUNTY_V1,
        ],
    )
    .ok_or("task-board selection")?;
    let token_before = if matches!(case, LostAckCase::DailyTokenClaim) {
        let claimable = full_board(owner, &mut admitted, 4, 0, "").await?;
        assert!(claimable.bounty.daily_reroll_at > 0);
        assert!(!claimable.bounty.daily_bounty_claimed_for_committed_reset);
        Some(lost_ack_token_balance(harness).await?)
    } else {
        None
    };
    if matches!(case, LostAckCase::EliteQuery) {
        let enabled = full_command(
            owner,
            &mut admitted,
            wire::full::COMMAND_ELITE_BOUNTY,
            19,
            1,
        )
        .await?;
        assert!(enabled.bounty.elite, "elite Query starts enabled");
    }
    if matches!(case, LostAckCase::EliteToggle) {
        let disabled = full_command(
            owner,
            &mut admitted,
            wire::full::COMMAND_ELITE_BOUNTY,
            4,
            0,
        )
        .await?;
        assert!(!disabled.bounty.elite, "elite Toggle starts disabled");
    }
    let command_id = admitted.continuity.next_command_id;
    let (kind, payload) = case.wire();
    let frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: kind,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let end = TASK_BOARD_LOST_ACK
        .scope((), serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS))
        .await;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost task-board acknowledgement ended with {end:?}").into());
    };
    let reference = CommandRef::new(
        lost.game_session_id,
        CommandId::new(command_id).map_err(debug)?,
    );
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='command' AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric",
    )
    .bind(lost.game_session_id.as_bytes().as_slice())
    .bind(command_id.to_string())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(receipts, 1);
    let ingress = &owner.states.command_ingress;
    let (pending, original, receipt) = ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("one outstanding task-board receipt")?;
    assert_eq!(pending, reference);
    assert_eq!(original, payload);
    assert!(matches!(receipt, UseReceipt::TaskBoard));
    if matches!(case, LostAckCase::WeeklyExpiry) {
        use crate::gameplay_transport::connection::{ControlLossResult, GraceExpiryResult};
        let character = id(41);
        let route = || sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE((SELECT value FROM game_character_quest_tracks
             WHERE character_id=encode($1,'hex')::uuid AND track_key=$2), 0)",
        ).bind(character.as_slice()).bind("oteryn:quest-progress/m01c-feral-trappers-route")
            .fetch_one(&harness.pool);
        assert_eq!(route().await?, 0, "the work after the board commit remains outstanding");
        assert!(owner.track_restored(
            lost.game_session_id,
            lost.runtime_actor.ok_or("board actor")?,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            owner.current_quest_fence_durable(lost.game_session_id).await?.ok_or("board fence")?,
        ));
        assert_eq!(owner.lose_control_for_cause(lost, Duration::ZERO, None).await, ControlLossResult::Recorded);
        assert_eq!(Box::pin(owner.expire_session_control_loss(lost)).await, GraceExpiryResult::Released);
        assert_eq!(route().await?, 1, "expiry must settle the accepted weekly programme");
        assert!(!ingress.pending_reconciliation(reference));
        eprintln!("PG_MARKER grace expiry settled weekly route");
        return Ok(());
    }
    let last_sequence = admitted.continuity.server_sequence;
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let (mut resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        kind,
        &payload,
        last_sequence,
    )
    .await?;
    assert_eq!(resumed.continuity.next_command_id, command_id + 1);
    assert!(!ingress.pending_reconciliation(reference));
    case.assert_exact_reply(owner, &mut resumed, &replay).await?;
    match case {
        LostAckCase::EliteQuery => {
            let reply = wire::full::decode_reply(&replay).map_err(debug)?;
            assert!(reply.bounty.elite, "Query preserves the enabled preference");
        }
        LostAckCase::EliteToggle => {
            let reply = wire::full::decode_reply(&replay).map_err(debug)?;
            assert!(reply.bounty.elite, "Toggle changes the disabled preference");
        }
        LostAckCase::DailyTokenClaim => {
            assert_eq!(
                lost_ack_token_balance(harness).await?,
                token_before.ok_or("daily token baseline")? + 1,
                "the claim credits exactly one reroll token"
            );
        }
        LostAckCase::Legacy | LostAckCase::Full | LostAckCase::WeeklyResults | LostAckCase::WeeklyExpiry => {}
    }
    let receipts_after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='command' AND cause_id=encode($1,'hex')::uuid AND cause_ordinal=$2::text::numeric",
    )
    .bind(resumed.game_session_id.as_bytes().as_slice())
    .bind(command_id.to_string())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(receipts_after, 1, "the board command committed exactly once");
    eprintln!("TASK_BOARD_LOST_ACK_OK case={}", case.name());
    Ok(())
}

#[derive(Clone, Copy)]
enum LostAckCase {
    Legacy,
    Full,
    WeeklyResults,
    WeeklyExpiry,
    EliteQuery,
    EliteToggle,
    DailyTokenClaim,
}

impl LostAckCase {
    fn wire(self) -> (u32, Vec<u8>) {
        match self {
            Self::WeeklyExpiry => (wire::COMMAND_TYPE_TASK_BOARD, full_request(5, 0, "")),
            Self::Legacy => (wire::COMMAND_TYPE_TASK_BOARD, request(0, 0)),
            Self::Full => (wire::COMMAND_TYPE_TASK_BOARD, full_request(4, 0, "")),
            Self::WeeklyResults => (
                wire::full::COMMAND_WEEKLY_RESULTS,
                full_request(4, 0, ""),
            ),
            Self::EliteQuery => (wire::full::COMMAND_ELITE_BOUNTY, full_request(4, 0, "")),
            Self::EliteToggle => (wire::full::COMMAND_ELITE_BOUNTY, full_request(19, 1, "")),
            Self::DailyTokenClaim => (
                wire::full::COMMAND_CLAIM_DAILY_BOUNTY_TOKEN,
                full_request(wire::full::ACTION_CLAIM_DAILY_BOUNTY_TOKEN, 0, ""),
            ),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Full => "full",
            Self::WeeklyResults => "weekly-results",
            Self::WeeklyExpiry => "weekly-expiry",
            Self::EliteQuery => "elite-query",
            Self::EliteToggle => "elite-toggle",
            Self::DailyTokenClaim => "daily-token-claim",
        }
    }

    async fn assert_exact_reply(
        self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        reply: &[u8],
    ) -> TestResult {
        match self {
            Self::WeeklyExpiry => return Err("weekly expiry ends the session".into()),
            Self::Legacy => {
                let recovered = wire::decode_task_board_reply(reply).map_err(debug)?;
                assert_eq!(recovered, board(owner, admitted, 0, 0).await?);
            }
            Self::Full => {
                let recovered = wire::full::decode_reply(reply).map_err(debug)?;
                assert_eq!(recovered, full_board(owner, admitted, 4, 0, "").await?);
            }
            Self::WeeklyResults => {
                let recovered = wire::full::decode_reply(reply).map_err(debug)?;
                assert_eq!(
                    recovered,
                    full_command(owner, admitted, wire::full::COMMAND_WEEKLY_RESULTS, 4, 0)
                        .await?
                );
            }
            Self::EliteQuery | Self::EliteToggle => {
                let recovered = wire::full::decode_reply(reply).map_err(debug)?;
                assert_eq!(
                    recovered,
                    full_command(owner, admitted, wire::full::COMMAND_ELITE_BOUNTY, 4, 0)
                        .await?
                );
            }
            Self::DailyTokenClaim => {
                let recovered = wire::full::decode_reply(reply).map_err(debug)?;
                assert_eq!(recovered, full_board(owner, admitted, 4, 0, "").await?);
            }
        }
        Ok(())
    }
}

fn lost_ack_scenario(case: LostAckCase) -> TestResult {
    scenario_with_bootstrap(
        None,
        false,
        BootstrapCase::Standard,
        None,
        false,
        Some(case),
    )
}

async fn lost_ack_token_balance(harness: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance FROM game_character_bounty_reroll_tokens WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .fetch_optional(&harness.pool)
    .await?
    .unwrap_or(0))
}

async fn full_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    action: u8,
    selection: u16,
) -> TestResult<wire::full::Reply> {
    let first = admitted.continuity.next_command_id;
    let (_, replies) = serve_attempt_kind(
        owner,
        admitted,
        first,
        &[full_request(action, selection, "")],
        kind,
    )
    .await?;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].1, CommandStatus::Accepted, "{replies:?}");
    wire::full::decode_reply(&replies[0].2).map_err(debug)
}

/// One accepted board command; returns its decoded board.
async fn board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: u8,
    task: u8,
) -> TestResult<wire::TaskBoardReply> {
    let first = admitted.continuity.next_command_id;
    let values = serve_from(owner, admitted, first, &[request(action, task)]).await?;
    assert_eq!(values[0].1, CommandStatus::Accepted, "{values:?}");
    wire::decode_task_board_reply(&values[0].2).map_err(debug)
}

/// The legacy query of a client that waits for a busy holder.
async fn parked_board(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<wire::TaskBoardReply> {
    let first = admitted.continuity.next_command_id;
    let (end, values) = serve_exchange(
        owner,
        admitted,
        first,
        &[request(0, 0)],
        wire::COMMAND_TYPE_TASK_BOARD,
        true,
    )
    .await?;
    assert_eq!(values.len(), 1, "{end:?}; {values:?}");
    assert_eq!(values[0].1, CommandStatus::Accepted, "{values:?}");
    wire::decode_task_board_reply(&values[0].2).map_err(debug)
}

async fn experience(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state")
            .fetch_one(&harness.pool)
            .await?,
    )
}

async fn quest_receipts(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
            .fetch_one(&harness.pool)
            .await?,
    )
}

fn scenario() -> TestResult {
    scenario_with_fault(None)
}

fn scenario_with_fault(fault: Option<RollbackFault>) -> TestResult {
    scenario_with_mode(fault, false)
}

#[test]
fn task_board_elite_real_dispatch_rarity_combat_xp_and_premium_dust() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-elite", || {
        scenario_with_mode(None, true)
    })
}

fn scenario_with_mode(fault: Option<RollbackFault>, elite_case_enabled: bool) -> TestResult {
    scenario_with_bootstrap(fault, elite_case_enabled, BootstrapCase::Standard, None, false, None)
}

#[test]
fn task_board_control_epoch_initializer_allows_live_query_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-control-epoch", || {
        scenario_with_bootstrap(None, false, BootstrapCase::ControlEpoch, None, false, None)
    })
}

#[test]
fn coutfit_task_board_production_cosmetics_purchase_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-production-cosmetics", || {
        scenario_with_bootstrap(None, false, BootstrapCase::ProductionCosmetics, None, false, None)
    })
}

#[test]
fn task_board_production_mount_offers_purchase_and_unlock() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-mounts", || {
        scenario_with_bootstrap(None, false, BootstrapCase::ProductionMounts, None, false, None)
    })
}

#[derive(Clone, Copy)]
enum BoardUpdateCase {
    CanonicalDelivery,
    TrainingHolderBusy,
    DailyBounty,
    DeliveryPublication,
    ReadFailure(read_failures::Fault),
}

fn delivery_publication_scenario() -> TestResult {
    scenario_with_bootstrap(
        None,
        false,
        BootstrapCase::Standard,
        Some(BoardUpdateCase::DeliveryPublication),
        false,
        None,
    )
}

#[test]
fn task_board_canonical_delivery_uses_active_catalogue_in_dispatch() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-canonical-delivery", || {
        scenario_with_bootstrap(None, false, BootstrapCase::Standard, Some(BoardUpdateCase::CanonicalDelivery), false, None)
    })
}

#[test]
fn task_board_daily_bounty_claim_is_fenced_replayable_and_once_per_reset_in_dispatch() -> TestResult {
    match std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") {
        Ok(_) => {}
        Err(std::env::VarError::NotPresent) => return Ok(()),
        Err(std::env::VarError::NotUnicode(_)) => {
            return Err("OTERYN_TEST_POSTGRES_ADMIN_URL is not valid Unicode".into());
        }
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-daily-bounty", || {
        scenario_with_bootstrap(None, false, BootstrapCase::Standard, Some(BoardUpdateCase::DailyBounty), false, None)
    })
}

#[test]
fn task_board_stock_falconer_and_feral_trapper_outfits_debit_and_unlock() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-stock-outfits", || {
        scenario_with_bootstrap(None, false, BootstrapCase::Standard, None, true, None)
    })
}

#[test]
fn task_board_postgres_stock_cosmetic_achievement_awards() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("task-board-cosmetic-awards", || {
        scenario_with_bootstrap(None, false, BootstrapCase::StockCosmeticAwards, None, false, None)
    })
}

#[derive(PartialEq, Eq)]
enum BootstrapCase {
    Standard,
    ControlEpoch,
    ProductionCosmetics,
    ProductionMounts,
    StockCosmeticAwards,
}

#[allow(clippy::too_many_lines)]
fn training_holder_contention_scenario() -> TestResult {
    scenario_with_bootstrap(None, false, BootstrapCase::Standard,
        Some(BoardUpdateCase::TrainingHolderBusy), false, None)
}

fn scenario_with_bootstrap(
    fault: Option<RollbackFault>,
    elite_case_enabled: bool,
    case: BootstrapCase,
    update_case: Option<BoardUpdateCase>,
    stock_outfits: bool,
    lost_ack: Option<LostAckCase>,
) -> TestResult {
    run(async move |admin| {
        let tag = match update_case {
            Some(BoardUpdateCase::CanonicalDelivery) => "task_board_canonical_delivery",
            Some(BoardUpdateCase::DailyBounty) => "task_board_daily_bounty",
            Some(BoardUpdateCase::TrainingHolderBusy) => "p04_training_holder_busy",
            Some(BoardUpdateCase::DeliveryPublication) => "task_board_delivery_publication",
            Some(BoardUpdateCase::ReadFailure(fault)) => fault.tag(),
            None => fault.map_or("task_board_e2e", RollbackFault::tag),
        };
        let harness = Harness::create_with_admission_seed(admin, tag, false, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if lost_ack.is_some() {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let channel = ChannelId::decode(&id(43)).map_err(debug)?;
        let session = GameSessionId::decode(&id(50)).map_err(debug)?;
        let cosmetics = (!stock_outfits
            && !matches!(case, BootstrapCase::StockCosmeticAwards
                | BootstrapCase::ProductionCosmetics | BootstrapCase::ProductionMounts))
            .then(cosmetic_cases::cosmetics_packet)
            .transpose()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::cosmetics_fixture::activated_with_optional_cosmetics(
                world,
                Some(include_bytes!(
                    "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                )),
                cosmetics.as_deref(),
            );
        let active = controller.active().expect("activated generation");
        let native = active.native_gameplay().expect("native gameplay state");
        let room = pin.qualified_room().clone();
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (OPEN_PLAYER.x, OPEN_PLAYER.y, OPEN_PLAYER.floor),
        );
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3::text::numeric(20,0), NULL, $4, $5, $6)")
            .bind(id(42).as_slice())
            .bind(id(43).as_slice())
            .bind(pin.activation_sequence().to_string())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&harness.pool)
            .await?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            channel_pin.clone(),
        )
        .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .realize_native_qualification_spawn(channel_pin, "oteryn:creature.rat", OPEN_RAT)
            .map_err(debug)?;
        let (rat, rat_actor) = {
            let creature = runtime
                .visible_entities()
                .creatures
                .first()
                .copied()
                .expect("the rat is visible");
            (
                EntityRef {
                    identity: creature.actor.placement_identity(),
                    generation: creature.generation,
                },
                creature.actor,
            )
        };
        let door_content =
            crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
                .map_err(debug)?;
        let fence = super::fixture::fence(1)?;
        let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
            fence.runtime_scope,
            fence.scope_ownership_generation,
            door_content,
        );
        let door = crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .map_err(debug)?;
        let descriptor = crate::native_admission_source::descriptor::ProducerDescriptor::new(
            "platform-test".into(),
            ("127.0.0.1".into(), 1),
            "source.test".into(),
            "source.test".into(),
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec(),
            )],
            vec![rustls::pki_types::CertificateDer::from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec(),
            )],
            rustls::pki_types::PrivateKeyDer::try_from(
                include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der")
                    .to_vec(),
            )?,
        )
        .map_err(debug)?;
        let evidence =
            crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
        let spells = crate::spell::cast::v1_spell_book().map_err(debug)?;
        let achievements =
            crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
        let charms =
            crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
        let runtime = Mutex::new(runtime);
        let door = Mutex::new(door);
        let mut admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: Some(ControllerBinding {
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[9; 16])
                    .map_err(debug)?,
                account_id: id(40),
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
            root: &harness.root,
            character: &authority,
            holder: &harness.node,
            evidence: &evidence,
            world_id: world,
            channel_id: channel,
            required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                crate::foundation::RuntimeScopeRefV1::channel(world, channel),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .expect("an empty declared set binds"),
            runtime: &runtime,
            door: &door,
            spells: &spells,
            achievements: &achievements,
            imported_charms: &charms,
            room: &room,
        }.build();
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        owner.clock_origin = std::time::Instant::now()
            .checked_sub(Duration::from_secs(60))
            .expect("a monotonic clock older than a minute");
        {
            let runtime = owner.runtime.lock().await;
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        actor,
                        session,
                        crate::spell::cast::CharacterCastFacts {
                            vocation: crate::spell::Vocation::Monk,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (3, 7_000_000),
                        owner.owner_now(),
                    )
                    .is_some()
            );
            // This tests task credit, not combat odds. A trained fist makes even the
            // minimum real swing lethal after the production rat's defence and armor,
            // independent of the content digest that seeds the swing draws.
            let mut skills = [(10, 0); 7];
            skills[0] = (1_000, 0);
            let build = crate::durability::character_build::DurableBuildState::new(
                "monk",
                (
                    crate::gameplay_transport::actor_spell::tests::FACTS
                        .magic_level
                        .try_into()?,
                    0,
                ),
                skills,
            )
            .map_err(debug)?;
            assert!(
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .load_owned_build(&runtime, actor, session, &build,)
            );
        }
        owner.admit_progression_session(&mut admitted).await;
        assert!(owner.progression_binding(session).is_some());

        // The boot catalogue as `load_quest_catalogue` builds it: embedded quests plus the board.
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(
            task_board::extend(lowered.catalogue()).map_err(debug)?,
        ));
        owner.refresh_quest_session(session, true).await;
        let current = character_gameplay_fence::current(&owner, session, false)
            .await
            .ok_or("current fence")?;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;

        if case == BootstrapCase::ControlEpoch {
            // Execute the same Control initializer as login_local, against its
            // recorded activation. Runtime queries still cannot invent a calendar.
            let sql =
                include_str!("../../../../../../tools/qualification/node_boot/world_epoch.sql");
            let digest = pin
                .identity()
                .server_artifact_digest()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let initialized: bool = sqlx::query_scalar(sql)
                .bind(sqlx::types::Uuid::from_bytes(*world.as_bytes()))
                .bind(sqlx::types::Uuid::from_bytes(*channel.as_bytes()))
                .bind(&digest)
                .bind(&digest)
                .fetch_one(&harness.pool)
                .await?;
            assert!(initialized);
            let period: Option<i64> =
                sqlx::query_scalar("SELECT game_task_board_period(encode($1,'hex')::uuid)")
                    .bind(world.as_bytes().as_slice())
                    .fetch_one(&harness.pool)
                    .await?;
            assert!(period.is_some());
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[1, wire::CAPABILITY_TASK_BOARD_V1],
            )
            .ok_or("board selection")?;
            let first = admitted.continuity.next_command_id;
            let values = serve_from(
                &owner,
                &mut admitted,
                first,
                &[request(0, 0), request(0, 0)],
            )
            .await?;
            for (_, status, payload) in values {
                assert_eq!(status, CommandStatus::Accepted);
                wire::decode_task_board_reply(&payload).map_err(debug)?;
            }
            eprintln!("PG_EXECUTED task_board_control_epoch initialized=1 live_queries=2");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        inactive_death_without_calendar(&owner, &harness, &admitted).await?;
        // The existing reset owner supplies period identity. Initializer is owner-only;
        // this fixture calls it with the actual active native generation's digests.
        sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$2,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
            .bind(world.as_bytes().as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice()).bind("taskboard-test-map")
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
            .execute(&harness.pool).await?;

        if let Some(case) = lost_ack {
            task_board_lost_ack(&owner, admitted, &harness, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }

        // Without the selected capability the command is no Task Board command.
        let first = admitted.continuity.next_command_id;
        let values = serve_from(&owner, &mut admitted, first, &[request(0, 0)]).await?;
        assert_ne!(values[0].1, CommandStatus::Accepted, "{values:?}");
        // Original Task Board clients retain their reply shape and cannot use the new query.
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[1, wire::CAPABILITY_TASK_BOARD_V1],
        )
        .ok_or("original selection")?;
        let first = admitted.continuity.next_command_id;
        let (_, unselected) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[full_request(4, 0, "")],
            wire::full::COMMAND_WEEKLY_RESULTS,
        )
        .await?;
        assert_eq!(unselected.len(), 1);
        assert_eq!(unselected[0].1, CommandStatus::Rejected);
        assert!(
            full_board(&owner, &mut admitted, 4, 0, "")
                .await?
                .weekly_results
                .is_none()
        );
        // Expanded Task Board is intentionally offered only in bundle-world rollout.
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                1,
                wire::CAPABILITY_TASK_BOARD_V1,
                wire::full::CAPABILITY_WEEKLY_RESULTS_V1,
            ],
        )
        .ok_or("selection")?;

        if let Some(case) = update_case {
            match case {
                BoardUpdateCase::CanonicalDelivery => {
                    let started = full_board(&owner, &mut admitted, 5, 0, "").await?;
                    assert_eq!(started.refusal, 0, "level one can start Beginner tasks");
                    assert!(started.weekly.started);
                    canonical_delivery_refs_use_active_catalogue(&owner, &mut admitted, &started).await?;
                }
                BoardUpdateCase::TrainingHolderBusy => {
                    training_holder::exercise(&owner, &harness, (actor, session), (rat, rat_actor)).await?;
                }
                BoardUpdateCase::DailyBounty => {
                    daily_bounty_token_dispatch_claims_once_per_reset(&owner, &harness, &mut admitted).await?;
                }
                BoardUpdateCase::DeliveryPublication => {
                    progression_case::fixture_admitted_level(&owner, &harness, 8).await?;
                    assert_eq!(full_board(&owner, &mut admitted, 5, 0, "").await?.refusal, 0);
                    let result = delivery_publication::exercise(&owner, &harness, admitted).await;
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    harness.cleanup().await?;
                    return result;
                }
                BoardUpdateCase::ReadFailure(fault) => {
                    let result = read_failures::check(&owner, &harness, &mut admitted, fault).await;
                    drop(owner);
                    drop(authority);
                    drop(seal);
                    harness.cleanup().await?;
                    return result;
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }

        if case == BootstrapCase::ProductionCosmetics {
            let result = cosmetic_cases::production_case(&owner, &harness, &mut admitted).await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }

        if case == BootstrapCase::ProductionMounts {
            progression_case::fixture_admitted_level(&owner, &harness, 8).await?;
            assert_eq!(full_board(&owner, &mut admitted, 5, 0, "").await?.refusal, 0);
            cosmetic_cases::production_mounts(&owner, &harness, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }

        if case == BootstrapCase::StockCosmeticAwards {
            cosmetic_cases::stock_achievement_case(&owner, &harness, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }

        let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
        let legacy = {
            // The connection parks the busy query itself and registers its holder ticket.
            let (registered, mut queued) = tokio::sync::mpsc::unbounded_channel();
            let mut query = std::pin::pin!(crate::gameplay_transport::ROPE_HOLDER_REGISTRATIONS.scope(
                registered,
                parked_board(&owner, &mut admitted),
            ));
            tokio::select! {
                result = query.as_mut() => {
                    return Err(format!("legacy query finished before holder return: {result:?}").into());
                }
                wait = tokio::time::timeout(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                    queued.recv(),
                ) => assert!(wait?.is_some(), "the parked query registers its holder ticket"),
            }
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            query.await?
        };
        assert!(!legacy.refused);
        assert!(
            legacy.tasks.is_empty(),
            "the retired fixed board cannot remain a second implementation"
        );
        assert!(board(&owner, &mut admitted, 1, 1).await?.refused);
        assert!(board(&owner, &mut admitted, 2, 1).await?.refused);
        assert_eq!(
            full_board(&owner, &mut admitted, 5, 1, "").await?.refusal,
            3,
            "level one cannot start Adept tasks"
        );
        // This Character entered the fixture at level one; accepted progression at
        // level eight is now fixture input. All task mutations below use real dispatch.
        // Capacity admission must run before the accepted Elite preference toggles
        // create the Task Board quest state and track. The Elite case reaches level
        // eight through the real XP receipt chain instead of the fixture shortcut.
        if !elite_case_enabled {
            progression_case::fixture_admitted_level(&owner, &harness, 8).await?;
            capacity_case::global_quest_capacity(&owner, &harness, &mut admitted).await?;
        }
        let first = admitted.continuity.next_command_id;
        let (_, elite) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[vec![8, 19, 16, 1, 26, 0]],
            6174,
        )
        .await?;
        assert_eq!(elite.len(), 1);
        assert_eq!(elite[0].1, CommandStatus::Accepted);
        let first = admitted.continuity.next_command_id;
        let (_, normal) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[vec![8, 19, 16, 0, 26, 0]],
            6174,
        )
        .await?;
        assert_eq!(normal[0].1, CommandStatus::Accepted);
        if elite_case_enabled {
            // T201 keeps the real XP receipt chain intact before mutating bounty state.
            let policy = progression_case::policy(&owner, &harness).await?;
            let total = policy
                .thresholds
                .iter()
                .find(|row| row.level == 8)
                .ok_or("level eight threshold")?
                .minimum_experience
                .get();
            progression_case::award_total(&owner, &harness, &admitted, total, 8, 64_998).await?;
            elite_case::run_case(&owner, &harness, &mut admitted, actor, rat_actor).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }

        let start_id = admitted.continuity.next_command_id;
        let started = full_board(&owner, &mut admitted, 5, 0, "").await?;
        assert_eq!(started.refusal, 0);
        let expected_hash = owner
            .quest_catalogue
            .as_ref()
            .and_then(|catalogue| catalogue.definition_hash(task_board::QUEST))
            .ok_or("boot Task Board definition hash")?;
        let stored_hash: Vec<u8> = sqlx::query_scalar(
            "SELECT definition_hash FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2")
            .bind(id(41).as_slice()).bind(task_board::QUEST)
            .fetch_one(&harness.pool).await?;
        assert_eq!(
            stored_hash.as_slice(),
            expected_hash.as_slice(),
            "the durable quest pin must identify the actual boot catalogue definition"
        );
        assert_eq!(
            (started.weekly.kills.len(), started.weekly.deliveries.len()),
            (6, 6)
        );
        assert!(
            started
                .weekly
                .kills
                .iter()
                .filter(|task| !task.race.is_empty())
                .all(|task| (50..=100).contains(&task.required) && task.current == 0)
        );
        let replay = serve_from(&owner, &mut admitted, start_id, &[full_request(5, 0, "")]).await?;
        assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::full::decode_reply(&replay[0].2).map_err(debug)?,
            started
        );
        assert_eq!(
            full_board(&owner, &mut admitted, 5, 0, "").await?.refusal,
            2
        );
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence read")?
            .ok_or("current fence")?;
        assert!(
            owner
                .credit_task_board_kill(fence, "oteryn:creature.rat", death_occurrence(65_000))
                .await
        );
        let after_old_death = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert!(
            after_old_death
                .weekly
                .kills
                .iter()
                .all(|task| task.current == 0),
            "a death durably ignored before board creation cannot count after creation"
        );
        println!(
            "<TASK_BOARD> POSTGRES_CASE_COMPLETED: inactive_death_without_calendar_replays_noop"
        );
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: weekly_start_and_exact_replay");
        let before_real_kill = experience(&harness).await?;
        // A real rat kill: auto-attack swings, then the durable kill settle credits the task.
        let (rat_forge, expected_rat_xp) = {
            let runtime = owner.runtime.lock().await;
            assert!(
                runtime.daily_boost().is_none(),
                "the native source-map fixture has no daily creature boost"
            );
            // Earlier wire exchanges can mark the rat; the manual attack/settlement
            // loop below does not advance the Forge population.
            let rat_forge = runtime.companion_snapshot(rat_actor).map_err(debug)?.forge;
            let expected_rat_xp = match rat_forge {
                None => RAT_XP_AT_LEVEL_8,
                Some(ForgeCreature::Influenced(stacks)) => {
                    assert!(
                        (1..=5).contains(&stacks),
                        "the pre-kill Forge tag has valid stacks: {rat_forge:?}"
                    );
                    RAT_XP_AT_LEVEL_8
                }
                Some(ForgeCreature::Fiendish) => 2 * RAT_XP_AT_LEVEL_8,
            };
            let now = owner.owner_now();
            assert_eq!(
                owner.states.attack.lock().await.set_target(
                    &runtime,
                    Some(&room),
                    actor,
                    session,
                    now,
                    Some(rat),
                    1
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
            );
            (rat_forge, expected_rat_xp)
        };
        let mut swings = 0;
        loop {
            owner.refresh_attack_weapon(actor, session).await;
            owner.drain_auto_attacks().await;
            if owner
                .states
                .attack
                .lock()
                .await
                .kills()
                .has_session(session)
            {
                break;
            }
            swings += 1;
            assert!(swings < 64, "the held rat dies to auto-attack swings");
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(PASS)
                .expect("a monotonic clock older than the passes");
        }
        let mut drains = 0;
        while owner.drain_kill_rewards(session).await != DrainOutcome::Drained {
            drains += 1;
            assert!(drains < 8, "the queued kill settles");
        }
        assert_eq!(
            experience(&harness).await?,
            before_real_kill + expected_rat_xp,
            "the real kill's XP matches its pre-kill Forge tag: {rat_forge:?}"
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_xp_receipts")
                .fetch_one(&harness.pool)
                .await?,
            1,
            "the real kill's XP receipt is committed"
        );

        let credited = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert_eq!(
            credited
                .weekly
                .kills
                .iter()
                .find(|task| task.race.is_empty())
                .expect("any kill")
                .current,
            1
        );
        let task = credited
            .weekly
            .kills
            .iter()
            .find(|task| !task.race.is_empty())
            .expect("generated kill")
            .clone();
        use super::achievement_granters::{assert_progress, seed_progress};
        const VERMINBANE: &str = "oteryn:achievement/verminbane";
        const ERRAND_RUNNER: &str = "oteryn:achievement/errand_runner";
        const WORKHORSE: &str = "oteryn:achievement/workhorse";
        const PEST_CONTROL: &str = "oteryn:achievement/pest_control";
        const SOURCE: &str = "oteryn:task-board";
        for (key, progress) in [(VERMINBANE, 99), (ERRAND_RUNNER, 98), (WORKHORSE, 498), (PEST_CONTROL, 9_999)] {
            seed_progress(&harness, key, progress).await?;
        }
        let before_completion = experience(&harness).await?;
        for count in task.current..task.required {
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "fence read")?
                .ok_or("current fence")?;
            let occurrence = death_occurrence(u16::try_from(100 + count)?);
            assert!(
                owner
                    .credit_task_board_kill(fence, &task.race, occurrence)
                    .await
            );
            assert!(
                owner
                    .credit_task_board_kill(fence, &task.race, occurrence)
                    .await
            );
        }
        let completed = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert_eq!(
            completed
                .weekly
                .kills
                .iter()
                .find(|entry| entry.race == task.race)
                .expect("same kill")
                .current,
            task.required
        );
        assert_eq!(
            experience(&harness).await?,
            before_completion + i64::try_from(credited.weekly.kill_experience)?
        );
        assert_eq!(
            completed.points, 0,
            "weekly points settle at the owner period boundary"
        );
        assert_progress(&harness, VERMINBANE, 100, true, SOURCE).await?;
        assert_progress(&harness, ERRAND_RUNNER, 99, false, SOURCE).await?;
        assert_progress(&harness, WORKHORSE, 499, false, SOURCE).await?;
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: real_kill_credit_and_completion_xp");

        progression_case::fixture_vocation(
            &owner,
            &admitted,
            crate::durability::character_build::NO_VOCATION,
        )
        .await?;
        assert_eq!(
            full_board(&owner, &mut admitted, 7, 0, "").await?.refusal,
            2,
            "a durable no-vocation build cannot open bounty offers"
        );
        progression_case::fixture_vocation(&owner, &admitted, "monk").await?;
        let opened = full_board(&owner, &mut admitted, 7, 0, "").await?;
        assert_eq!(opened.refusal, 0);
        assert_eq!((opened.bounty.state, opened.bounty.offers.len()), (1, 3));
        let selected = full_board(&owner, &mut admitted, 8, 0, "").await?;
        assert_eq!(selected.refusal, 0);
        let bounty = selected.bounty.active.clone().expect("active bounty");
        let legacy = board(&owner, &mut admitted, 0, 0).await?;
        assert!(
            legacy.tasks.is_empty(),
            "legacy query keeps an empty task list while Weekly and Bounty hunts are active"
        );
        assert_eq!((legacy.refused, legacy.selected, legacy.kills), (false, 0, 0));
        assert_eq!(
            (u64::try_from(legacy.points)?, u64::try_from(legacy.bounty_points)?),
            (selected.points, selected.bounty_points),
        );
        for action in [1, 2] {
            let refused = board(&owner, &mut admitted, action, 1).await?;
            assert_eq!(refused, wire::TaskBoardReply { refused: true, ..legacy.clone() });
        }
        let full = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert!(full.weekly.started && full.weekly.kills.iter().any(|task| !task.race.is_empty()));
        assert_eq!(full.weekly, selected.weekly);
        assert_eq!(full.bounty, selected.bounty);
        assert_eq!(
            full_board(&owner, &mut admitted, 9, 0, "").await?.refusal,
            2
        );
        assert_eq!(
            full_board(&owner, &mut admitted, 8, 1, "").await?.refusal,
            2
        );
        for count in 0..bounty.required {
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "fence read")?
                .ok_or("current fence")?;
            let occurrence = death_occurrence(u16::try_from(500 + count)?);
            assert!(
                owner
                    .credit_task_board_kill(fence, &bounty.race, occurrence)
                    .await
            );
            assert!(
                owner
                    .credit_task_board_kill(fence, &bounty.race, occurrence)
                    .await
            );
        }
        assert_eq!(
            full_board(&owner, &mut admitted, 4, 0, "")
                .await?
                .bounty
                .state,
            3
        );
        let bounty_grant = assert_progress(&harness, PEST_CONTROL, 10_000, true, SOURCE).await?;
        let before_claim = experience(&harness).await?;
        let claim_id = admitted.continuity.next_command_id;
        let claimed = full_board(&owner, &mut admitted, 9, 0, "").await?;
        assert_eq!(claimed.refusal, 0);
        assert_eq!(
            (
                claimed.bounty.state,
                claimed.bounty_points,
                claimed.bounty.rerolls
            ),
            (1, u64::from(bounty.points), 1)
        );
        assert_eq!(
            experience(&harness).await?,
            before_claim + i64::try_from(bounty.experience)?
        );
        let replay = serve_from(&owner, &mut admitted, claim_id, &[full_request(9, 0, "")]).await?;
        assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::full::decode_reply(&replay[0].2).map_err(debug)?,
            claimed
        );
        assert_eq!(
            full_board(&owner, &mut admitted, 9, 0, "").await?.refusal,
            2
        );
        assert_eq!(assert_progress(&harness, PEST_CONTROL, 10_000, true, SOURCE).await?, bounty_grant);
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: bounty_select_complete_claim_once");

        if fault == Some(RollbackFault::TokenLedger) {
            token_case::missing_participant(&owner, &harness, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        let before_retired = full_board(&owner, &mut admitted, 4, 0, "").await?;
        let first = admitted.continuity.next_command_id;
        let retired =
            serve_from(&owner, &mut admitted, first, &[vec![8, 12, 16, 0, 26, 0]]).await?;
        assert_eq!(retired[0].1, CommandStatus::Rejected);
        let after_retired = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert_eq!(after_retired.bounty, before_retired.bounty);
        println!(
            "<TASK_BOARD> POSTGRES_CASE_COMPLETED: retired_daily_claim_rejected_without_token_or_timer_change"
        );
        assert_eq!(after_retired.bounty.daily_reroll_at, 0);
        let reroll_id = admitted.continuity.next_command_id;
        let rerolled = full_board(&owner, &mut admitted, 11, 0, "").await?;
        assert_eq!((rerolled.refusal, rerolled.bounty.rerolls), (0, 0));
        let replay =
            serve_from(&owner, &mut admitted, reroll_id, &[full_request(11, 0, "")]).await?;
        assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::full::decode_reply(&replay[0].2).map_err(debug)?,
            rerolled
        );
        let before_refusal = token_case::value_snapshot(&harness).await?;
        let refused = full_board(&owner, &mut admitted, 11, 0, "").await?;
        assert_eq!((refused.refusal, refused.bounty.rerolls), (4, 0));
        assert_eq!(refused.bounty, rerolled.bounty);
        assert_eq!(token_case::value_snapshot(&harness).await?, before_refusal);
        println!(
            "<TASK_BOARD> POSTGRES_CASE_COMPLETED: retired_daily_claim_and_paid_reroll_ledger"
        );

        let preferred = full_board(&owner, &mut admitted, 13, 0, &bounty.race).await?;
        assert_eq!(preferred.refusal, 0);
        assert_eq!(preferred.bounty.lists[0].preferred, bounty.race);
        let unwanted = full_board(&owner, &mut admitted, 14, 0, &task.race).await?;
        assert_eq!(unwanted.refusal, 0);
        assert_eq!(unwanted.bounty.lists[0].unwanted, task.race);
        assert_eq!(
            full_board(&owner, &mut admitted, 15, 0, "").await?.refusal,
            4
        );
        assert_eq!(
            full_board(&owner, &mut admitted, 10, 3, "").await?.refusal,
            3
        );
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: preferred_unwanted_and_level_refusal");

        expansion_case(&owner, &harness, &mut admitted).await?;
        let stash_fault = fault.filter(|case| case.is_stash());
        delivery_cases(&owner, &harness, &mut admitted, stash_fault).await?;
        if stash_fault.is_some() {
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        assert_progress(&harness, ERRAND_RUNNER, 100, true, SOURCE).await?;
        assert_progress(&harness, WORKHORSE, 500, true, SOURCE).await?;
        assert_progress(&harness, VERMINBANE, 100, true, SOURCE).await?;
        let accrued = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert!(accrued.weekly.pending_points > 0 && accrued.weekly.pending_soulseals > 0);
        let refused_start_id = admitted.continuity.next_command_id;
        let refused_start = full_board(&owner, &mut admitted, 5, 0, "").await?;
        assert_eq!(refused_start.refusal, 2);
        assert_eq!(refused_start.weekly, accrued.weekly);
        assert_eq!(
            (
                refused_start.points,
                refused_start.soulseals,
                refused_start.bounty_points
            ),
            (accrued.points, accrued.soulseals, accrued.bounty_points)
        );
        let refused_replay = serve_from(
            &owner,
            &mut admitted,
            refused_start_id,
            &[full_request(5, 0, "")],
        )
        .await?;
        assert_eq!(refused_replay[0].1, CommandStatus::DuplicateReplay);
        assert_eq!(
            wire::full::decode_reply(&refused_replay[0].2).map_err(debug)?,
            refused_start
        );
        println!(
            "<TASK_BOARD> POSTGRES_CASE_COMPLETED: second_start_preserves_progress_and_accrued_rewards"
        );
        item_shop_and_talisman_cases(&owner, &harness, &mut admitted).await?;
        if fault == Some(RollbackFault::TalismanUpgrade) {
            rollback_cases::talisman_upgrade_rollback(&owner, &harness, &mut admitted).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        let cosmetic_fault = fault == Some(RollbackFault::CosmeticGrant);
        if stock_outfits {
            let previous_balance = 340_000 - i64::try_from(accrued.weekly.pending_points)?;
            fixture_track(&harness, task_board::POINTS, previous_balance).await?;
        } else {
            cosmetic_cases::cosmetics_case(&owner, &harness, &mut admitted, cosmetic_fault).await?;
        }
        if cosmetic_fault {
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        let before_reset = full_board(&owner, &mut admitted, 4, 0, "").await?;
        fixture_next_reset(&harness).await?;
        let reset = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert!(!reset.weekly.started);
        assert_eq!(reset.period, before_reset.period + 7);
        assert_eq!(
            reset.points,
            before_reset.points + before_reset.weekly.pending_points
        );
        assert_eq!(
            reset.soulseals,
            before_reset.soulseals + before_reset.weekly.pending_soulseals
        );
        if stock_outfits {
            assert!(before_reset.weekly.pending_points > 0);
            assert_eq!(reset.points, 340_000, "the settled week funds the final purchase");
            cosmetic_cases::stock_outfit_purchases(&owner, &harness, &mut admitted, reset.points)
                .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return Ok(());
        }
        let settled_points = reset.points;
        let again = full_board(&owner, &mut admitted, 4, 0, "").await?;
        assert_eq!(
            (again.points, again.soulseals),
            (reset.points, reset.soulseals)
        );
        let results = reset.weekly_results.as_ref().ok_or("Monday results")?;
        assert_eq!(results.period, before_reset.period);
        assert_eq!(
            u64::from(results.points),
            before_reset.weekly.pending_points
        );
        assert_eq!(
            u64::from(results.soulseals),
            before_reset.weekly.pending_soulseals
        );
        let first = admitted.continuity.next_command_id;
        let (_, queried) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[full_request(4, 0, "")],
            wire::full::COMMAND_WEEKLY_RESULTS,
        )
        .await?;
        assert_eq!(queried.len(), 1);
        assert_eq!(queried[0].1, CommandStatus::Accepted);
        assert_eq!(
            wire::full::decode_reply(&queried[0].2)
                .map_err(debug)?
                .weekly_results,
            reset.weekly_results
        );
        let (_, replay) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[full_request(4, 0, "")],
            wire::full::COMMAND_WEEKLY_RESULTS,
        )
        .await?;
        assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
        assert_eq!(replay[0].2, queried[0].2);
        let first = admitted.continuity.next_command_id;
        let (_, wrong_action) = serve_attempt_kind(
            &owner,
            &mut admitted,
            first,
            &[full_request(5, 1, "")],
            wire::full::COMMAND_WEEKLY_RESULTS,
        )
        .await?;
        assert_eq!(wrong_action[0].1, CommandStatus::Rejected);
        let level: i64 = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert!(
            (30..400).contains(&level),
            "earlier earned XP admits Adept but not Master: {level}"
        );
        let too_hard = full_board(&owner, &mut admitted, 5, 3, "").await?;
        assert_eq!(too_hard.refusal, 3);
        assert_eq!(too_hard.weekly_results, reset.weekly_results);
        let next = full_board(&owner, &mut admitted, 5, 1, "").await?;
        assert_eq!(next.refusal, 0);
        assert_eq!(next.weekly.difficulty, 1);
        assert!(next.weekly.started && next.weekly_results.is_none());
        assert_eq!(
            (next.points, next.soulseals),
            (reset.points, reset.soulseals)
        );
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: monday_results_replay_and_next_difficulty");
        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: committed_reset_settles_once");

        // Restore the existing refusal coverage before fixture funding upgrades.
        fixture_track(&harness, task_board::BOUNTY_POINTS, 0).await?;
        // The talisman upgrade is reached through opcode 89's real command stream. With no
        // Bounty Points it refuses atomically and exposes all four durable paths and sourced
        // next costs (rather than manufacturing points from Weekly Task Points).
        let talisman = board(&owner, &mut admitted, 3, 1).await?;
        assert!(talisman.refused);
        assert_eq!(talisman.bounty_points, 0);
        assert_eq!(talisman.talisman_levels, [0; 4]);
        assert_eq!(talisman.talisman_bonuses, [0; 4]);
        assert_eq!(talisman.talisman_next_costs, [5; 4]);
        assert_eq!(talisman.points, settled_points as i64);

        // Fixture funding represents previously earned Bounty Points. All upgrades below
        // still use the production catalogue, writer, fences and real command stream.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,37,2) ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
            .bind(id(41).as_slice()).bind(task_board::BOUNTY_POINTS).bind(task_board::QUEST)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        owner.refresh_quest_session(session, false).await;
        for path in 1..=4 {
            let upgrade_id = admitted.continuity.next_command_id;
            let upgraded = board(&owner, &mut admitted, 3, path).await?;
            assert!(!upgraded.refused);
            assert_eq!(upgraded.bounty_points, 37 - i64::from(path) * 5);
            assert_eq!(upgraded.talisman_levels[usize::from(path - 1)], 1);
            assert_eq!(
                upgraded.talisman_bonuses[usize::from(path - 1)],
                if path == 4 { 600 } else { 300 }
            );
            assert_eq!(upgraded.talisman_next_costs[usize::from(path - 1)], 17);
            let replay = serve_from(&owner, &mut admitted, upgrade_id, &[request(3, path)]).await?;
            assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
        }
        let upgraded = full_board(&owner, &mut admitted, 18, 0, "").await?;
        assert_eq!(upgraded.refusal, 0);
        assert_eq!(upgraded.bounty_points, 0);
        assert_eq!(upgraded.points, settled_points);
        assert_eq!(upgraded.talisman.map(|path| path.level), [2, 1, 1, 1]);
        assert_eq!(upgraded.talisman.map(|path| path.next_cost), [29, 17, 17, 17]);
        assert!(board(&owner, &mut admitted, 3, 1).await?.refused);
        owner.refresh_quest_session(session, false).await;
        let reloaded = board(&owner, &mut admitted, 0, 0).await?;
        assert_eq!(reloaded.talisman_levels, [2, 1, 1, 1]);
        assert_eq!(reloaded.bounty_points, 0);
        assert_eq!(reloaded.points, settled_points as i64);

        // An already capped path refuses rather than silently succeeding as a query.
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_quest_tracks SET value=$1 WHERE character_id=encode($2,'hex')::uuid AND track_key=$3")
            .bind(task_board::TALISMAN_MAX_LEVEL).bind(id(41).as_slice()).bind(task_board::TALISMAN_DAMAGE)
            .execute(&mut *tx).await?;
        tx.commit().await?;
        owner.refresh_quest_session(session, false).await;
        let receipts = quest_receipts(&harness).await?;
        let capped = board(&owner, &mut admitted, 3, 1).await?;
        assert!(capped.refused);
        assert_eq!(capped.talisman_levels[0], task_board::TALISMAN_MAX_LEVEL);
        assert_eq!(capped.talisman_next_costs[0], 0);
        assert_eq!(quest_receipts(&harness).await?, receipts);

        println!("<TASK_BOARD> POSTGRES_CASE_COMPLETED: talisman_upgrade_and_cap");
        currency_case::currency_boundaries(&owner, &harness, &mut admitted).await?;
        token_case::bigint_boundary(&owner, &harness, &mut admitted).await?;
        progression_case::pending_experience_case(&owner, &harness, &admitted).await?;
        progression_case::higher_tier_achievement_cases(&owner, &harness, &admitted).await?;
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        Ok(())
    })
}

/// A distinct UUIDv7-shaped death occurrence, as the kill settle memoizes one.
fn death_occurrence(tag: u16) -> [u8; 16] {
    let mut bytes = [0xA7; 16];
    bytes[..2].copy_from_slice(&tag.to_be_bytes());
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

macro_rules! lost_ack_case {
    ($test:ident, $case:ident) => {
        #[test]
        fn $test() -> super::TestResult {
            if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
                return Ok(());
            }
            std::thread::Builder::new()
                .name(concat!("task-board-lost-ack-", stringify!($case)).into())
                .stack_size(64 << 20)
                .spawn(|| {
                    lost_ack_scenario(LostAckCase::$case).map_err(|error| error.to_string())
                })?
                .join()
                .map_err(|_| "task-board lost-ack scenario panicked")?
                .map_err(Into::into)
        }
    };
}

lost_ack_case!(task_board_legacy_lost_ack_recovers_exactly_once, Legacy);
lost_ack_case!(task_board_full_lost_ack_recovers_exactly_once, Full);
lost_ack_case!(task_board_weekly_results_lost_ack_recovers_exactly_once, WeeklyResults);
lost_ack_case!(task_board_elite_query_lost_ack_recovers_exactly_once, EliteQuery);
lost_ack_case!(task_board_elite_toggle_lost_ack_recovers_exactly_once, EliteToggle);
lost_ack_case!(task_board_daily_token_claim_lost_ack_recovers_exactly_once, DailyTokenClaim);

lost_ack_case!(task_board_weekly_lost_ack_settles_authored_route_on_grace_expiry, WeeklyExpiry);
