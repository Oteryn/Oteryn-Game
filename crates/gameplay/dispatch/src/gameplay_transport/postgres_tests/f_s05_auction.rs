//! S05 house auctions, guildhall leadership and rent.
#[path = "f_s05_cases/f_s05_guildhall.rs"]
mod guildhall;
#[path = "f_s05_cases/f_s05_rent.rs"]
mod rent;

use super::fixture::{Harness, debug, id, run};
use super::guild_bank_fixtures::bank_seed;
use super::guild_wire_fixtures::exchange;
use super::house_transfer_fixtures::{RecoverySource, bytes, prepare_owned_session, scalar};
use super::item_mutation_receipt::resume_replay_command;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::house_ownership::{
    HouseBidRequest, HouseOwnershipError, HouseOwnershipOutcome, HouseSettlementRequest,
};
use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as seed};
use crate::foundation::{CharacterId, CharacterLease, CommandId, CommandRef, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
    split_command_refusal_detail,
};
use oteryn_protocol_oteryn::{CommandStatus, house as wire, house_sale as sale};

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const AUCTION: u8 = 76;
const INTENT: u32 = 56;

fn intent(action: u8, body: &[u8]) -> Vec<u8> {
    let mut request = Vec::new();
    bytes(&mut request, action, body);
    let mut target = Vec::new();
    bytes(&mut target, 1, &id(42));
    bytes(&mut target, 2, HOUSE.as_bytes());
    bytes(&mut request, 8, &target);
    request
}

fn bid(maximum: u64) -> Vec<u8> {
    let mut amount = Vec::new();
    scalar(&mut amount, 1, maximum);
    intent(1, &amount)
}

async fn wait_for_lock(h: &Harness, blocker: i32) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                 AND $1=ANY(pg_blocking_pids(pid)) AND wait_event_type='Lock')",
            )
            .bind(blocker)
            .fetch_one(&h.pool)
            .await?;
            if blocked {
                return Ok::<_, sqlx::Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn committed_bid_without_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    payload: &[u8],
) -> TestResult<(AdmittedSession, CommandRef)> {
    let command = admitted.continuity.next_command_id;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command).map_err(debug)?,
    );
    let mut lock = h.pool.begin().await?;
    // Stop the targeted receipt INSERT so the COMMIT fault cannot land on an earlier transaction.
    sqlx::query("LOCK TABLE game_house_operations IN SHARE MODE")
        .execute(&mut *lock)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    {
        let mut route = std::pin::pin!(exchange(owner, &mut admitted, command, INTENT, payload));
        tokio::select! {
            result = &mut route => return Err(format!("bid ended before receipt write: {result:?}").into()),
            blocked = wait_for_lock(h, blocker) => blocked?,
        }
        lock.rollback().await?;
        let (reply, committed) = crate::durability::with_stalled_commit_response(route).await;
        assert!(committed);
        assert!(
            reply.is_err(),
            "old connection acknowledged the bid: {reply:?}"
        );
    }
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    Ok((admitted, reference))
}

async fn money(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
            (SELECT balance FROM game_account_bank_balances WHERE account_id=encode($1,'hex')::uuid),
            COALESCE((SELECT escrow_gold FROM game_house_bids WHERE auction_id=encode($2,'hex')::uuid AND account_id=encode($1,'hex')::uuid),0),
            (SELECT count(*) FROM game_account_bank_entries WHERE house_operation_id IS NOT NULL)",
    )
    .bind(id(40).as_slice())
    .bind(id(AUCTION).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn title(h: &Harness) -> TestResult<(i16, Option<Vec<u8>>, Option<Vec<u8>>)> {
    Ok(sqlx::query_as(
        "SELECT p.state, uuid_send(p.owner_character_id), uuid_send(o.owner_character_id)
         FROM game_house_properties p JOIN game_house_ownership o USING(world_id,house_key)
         WHERE house_key=$1",
    )
    .bind(HOUSE)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn f_s05_funded_bid_lost_ack_and_settlement_debit_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::Funded))
}

#[test]
fn f_s05_refused_house_intents_leave_title_and_escrow_unchanged() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::Refusals))
}

#[test]
fn f_s05_equal_maximum_awards_title_to_earlier_bid_and_refunds_loser() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::Tie))
}

#[test]
fn f_s05_near_hard_cap_winner_settles_and_loser_is_refunded() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::HighBalances))
}

#[test]
fn f_s05_offline_premium_bidder_wins_against_online_bidder() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::OfflinePremium))
}

#[test]
fn f_s05_expired_bidder_snapshot_cannot_stall_settlement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::ExpiredPremium))
}

#[test]
fn house_auction_defers_without_activation_and_clock_proof() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::ActivationProof))
}

#[test]
fn house_auction_full_census_preserves_foreground_bid_budget() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| scenario(Case::FullCensus))
}

enum Case {
    ActivationProof,
    FullCensus,
    Funded,
    Refusals,
    Tie,
    HighBalances,
    OfflinePremium,
    ExpiredPremium,
}

struct AuctionClock(crate::premium::TrustedNow);
impl crate::gameplay_transport::spell_premium_coordinator::clock_registration::Registered
    for AuctionClock
{
}
impl crate::gameplay_transport::spell_premium_coordinator::RegisteredPremiumClock for AuctionClock {
    fn read_current_window(&self) -> Option<crate::premium::TrustedNow> {
        Some(self.0)
    }
}

async fn activated_settlement_gate(
    h: &Harness,
    expire_offline: bool,
) -> TestResult<SpellPremiumCoordinator> {
    use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
    use crate::gameplay_transport::spell_premium_coordinator::PremiumActivation;
    use std::sync::Arc;

    let now = 1_790_812_800_000_000;
    let consumer = Arc::new(crate::premium::PremiumConsumer::default());
    for account in [id(40), seed::sid(90, 2)] {
        let issued = if expire_offline && account != id(40) {
            now - 3_600_000_000
        } else {
            now
        };
        let evidence = PremiumEvidence {
            account_id: account,
            producer_revision: "1".repeat(40),
            producer_profile: crate::premium::PRODUCER_PROFILE.into(),
            product_id: crate::premium::PRODUCT_ID.into(),
            product_version: crate::premium::PRODUCT_VERSION,
            entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".into()),
            state: EntitlementState::Active,
            lifecycle_revision: 1,
            authority_revision: 7,
            effective_from_us: issued - 60_000_000,
            effective_until_us: now + 3_600_000_000,
            authority_issued_at_us: issued,
            authority_valid_until_us: issued + 3_600_000_000,
            refresh_after_us: issued + 1_800_000_000,
        };
        h.root.accept_premium_evidence(&evidence).await?;
        if account == id(40) {
            consumer.prove_for_test(evidence);
        }
    }
    Ok(SpellPremiumCoordinator::new(
        consumer,
        Some(Arc::new(AuctionClock(
            crate::premium::TrustedNow::new(now, 0).ok_or("clock")?,
        ))),
        Some(PremiumActivation {
            activation_id: "auction-offline-premium".into(),
            switch_over_us: now - 60_000_000,
        }),
        Some(h.root.clone()),
    ))
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "f_s05_auction", true, false).await?;
        h.run_case(async |h| {
            let recovery_source = if matches!(case, Case::Funded) {
                let source = RecoverySource::start(h).await?;
                prepare_owned_session(h).await?;
                Some(source)
            } else {
                prepare_current_session(h).await?;
                None
            };
            let competing = matches!(case, Case::Tie | Case::HighBalances | Case::OfflinePremium | Case::ExpiredPremium);
            let balance = if matches!(case, Case::HighBalances) {
                i64::try_from(oteryn_gameplay_economy::guild_bank::ACCOUNT_HARD_MAX)?
            } else { 100 };
            let maximum = if matches!(case, Case::OfflinePremium) { 60 } else { 70 };
            let held = i64::try_from(maximum)? + 20;
            if competing {
                seed::historical_character(
                    &h.pool,
                    90,
                    crate::domain::CharacterId::from_bytes(seed::sid(90, 1)).map_err(debug)?,
                    seed::sid(90, 2),
                    id(42),
                    "Earlier Bidder",
                )
                .await?;
                bank_seed::balance(h, seed::sid(90, 2), seed::sid(90, 1), balance - 90, 120).await?;
            }
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let gate = SpellPremiumCoordinator::new(
                std::sync::Arc::default(),
                None,
                None,
                Some(h.root.clone()),
            );
            let mut owner = deps.owner(h, &authority);
            owner.premium_coordinator = Some(&gate);
            if let Some(source) = &recovery_source {
                owner.evidence = &source.evidence;
            }
            deps.initialize(&owner).await;
            let digest = {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        deps.admitted.game_session_id,
                        CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                            .map_err(debug)?,
                    )
                    .map_err(debug)?;
                runtime.content_pin().server_artifact_digest()
            };
            let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = item_fence_of(current);
            let offered = if matches!(case, Case::Refusals) {
                BUNDLE_WORLD_OFFERED_CAPABILITIES
            } else {
                owner.offered_capabilities()
            };
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                offered,
                &[
                    6,
                    49,
                    CAPABILITY_REFUSAL_DETAIL_V1,
                    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
                ],
            )
            .ok_or("House selection")?;

            bank_seed::balance(h, id(40), id(41), balance, 100).await?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES(encode($1,'hex')::uuid,$2,'private_house',2,20,$3)")
                .bind(id(42).as_slice()).bind(HOUSE).bind(digest.as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_house_ownership VALUES(encode($1,'hex')::uuid,$2,NULL,1,encode($3,'hex')::uuid)")
                .bind(id(42).as_slice()).bind(HOUSE).bind(id(75).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,20,clock_timestamp()+interval '2 days')")
                .bind(id(AUCTION).as_slice()).bind(id(42).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
            if competing {
                // A retained first bid holds 90 of its original 100 gold.
                sqlx::query("SET LOCAL session_replication_role=replica")
                    .execute(&mut *tx)
                    .await?;
                sqlx::query(
                    "INSERT INTO game_character_progression_state
                     SELECT encode($1,'hex')::uuid,character_revision,50,1000,profile_revision,ruleset_revision,
                         content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision
                     FROM game_character_progression_state WHERE character_id=encode($2,'hex')::uuid
                     ON CONFLICT(character_id) DO UPDATE SET level=50,total_experience=1000",
                ).bind(seed::sid(90, 1).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
                sqlx::query(
                    "INSERT INTO game_house_bids(auction_id,account_id,world_id,character_id,maximum,first_rent,reached_order,escrow_gold)
                     VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,70,20,1,90)",
                ).bind(id(AUCTION).as_slice()).bind(seed::sid(90, 2).as_slice())
                 .bind(id(42).as_slice()).bind(seed::sid(90, 1).as_slice()).execute(&mut *tx).await?;
                sqlx::query("UPDATE game_house_auctions SET next_order=2 WHERE house_key=$1")
                    .bind(HOUSE)
                    .execute(&mut *tx)
                    .await?;
            }
            tx.commit().await?;

            let settlement = HouseSettlementRequest {
                world: WorldId::decode(&id(42)).map_err(debug)?,
                house_key: HOUSE.into(),
                auction: id(AUCTION),
                step: 0,
            };
            if matches!(case, Case::FullCensus) {
                let election = seed_full_census(h, settlement.world, &digest).await?;
                let command = admitted.continuity.next_command_id;
                let bid_wire = bid(70);
                let started = tokio::time::Instant::now();
                let deadline = started + std::time::Duration::from_millis(500);
                let (award, raise) = tokio::join!(biased;
                    crate::durability::DurabilityRoot::with_background_holder(
                        crate::durability::with_holder_deadline(deadline,
                            h.root.house_settlement(&authority, &h.node, &gate, election.clone()))
                    ),
                    exchange(&owner, &mut admitted, command, INTENT, &bid_wire)
                );
                assert_eq!(raise?, (CommandStatus::Accepted,
                    wire::encode_house_result(wire::HouseDisposition::Ok, 0)));
                let award = match award {
                    // A gate read that loses the holder leaves the election unresolved, never Free.
                    Err(HouseOwnershipError::Unavailable(crate::durability::DurabilityError::HolderBusy(_)
                        | crate::durability::DurabilityError::Unavailable)) => {
                        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(500);
                        crate::durability::with_holder_deadline(deadline,
                            h.root.house_settlement(&authority, &h.node, &gate, election)).await
                    }
                    other => other,
                };
                assert_eq!(award.map_err(debug)?, HouseOwnershipOutcome::Applied);
                assert!(started.elapsed() < std::time::Duration::from_secs(1));
                return Ok(());
            }
            if matches!(case, Case::ActivationProof) {
                use crate::gameplay_transport::spell_premium_coordinator::PremiumActivation;
                use std::sync::Arc;

                let command = admitted.continuity.next_command_id;
                assert_eq!(exchange(&owner, &mut admitted, command, INTENT, &bid(70)).await?,
                    (CommandStatus::Accepted, wire::encode_house_result(wire::HouseDisposition::Ok, 0)));
                sqlx::query("UPDATE game_house_auctions SET ends_at=clock_timestamp()-interval '1 second' WHERE house_key=$1")
                    .bind(HOUSE).execute(&h.pool).await?;
                let now = 1_790_812_800_000_000;
                let switch_over_us = now - 60_000_000;
                h.root.latch_premium_activation("auction-offline-premium", switch_over_us, now).await?;
                let matching = PremiumActivation { activation_id: "auction-offline-premium".into(), switch_over_us };
                let mismatch = PremiumActivation { activation_id: "another-auction-activation".into(), switch_over_us };
                let clock = Arc::new(AuctionClock(crate::premium::TrustedNow::new(now, 0).ok_or("clock")?));
                let no_clock = SpellPremiumCoordinator::new(Arc::default(), None, Some(matching), Some(h.root.clone()));
                let wrong_activation = SpellPremiumCoordinator::new(Arc::default(), Some(clock), Some(mismatch), Some(h.root.clone()));
                for coordinator in [&gate, &no_clock, &wrong_activation] {
                    assert!(matches!(
                        h.root.house_settlement(&authority, &h.node, coordinator, settlement.clone()).await,
                        Err(HouseOwnershipError::Unavailable(crate::durability::DurabilityError::Unavailable))
                    ));
                }
                let counts: (i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_house_settlement_steps),
                            (SELECT count(*) FROM game_account_housing_slots)"
                ).fetch_one(&h.pool).await?;
                assert_eq!(counts, (0, 0));
                assert_eq!(title(h).await?, (2, None, None));
                assert_eq!(money(h).await?, (10, 90, 1));
                let verified = activated_settlement_gate(h, false).await?;
                assert_eq!(h.root.house_settlement(&authority, &h.node, &verified, settlement).await.map_err(debug)?,
                    HouseOwnershipOutcome::Applied);
                return Ok(());
            }
            if matches!(case, Case::Funded) {
                let original = bid(70);
                let (lost, reference) =
                    committed_bid_without_reply(&owner, h, admitted, &original).await?;
                assert_eq!(money(h).await?, (10, 90, 1));
                h.root.await_ready().await?;
                assert_eq!(
                    owner
                        .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                // Pause the settlement worker's bid census before it can take the
                // Premium or admission locks. Use a different durable holder for resume.
                let worker = h.independent_root()?;
                worker.await_ready().await?;
                let worker_authority = worker
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut lock = h.pool.begin().await?;
                sqlx::query("LOCK TABLE game_house_bids IN ACCESS EXCLUSIVE MODE")
                    .execute(&mut *lock)
                    .await?;
                let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *lock)
                    .await?;
                let mut settling = std::pin::pin!(worker.house_settlement(
                    &worker_authority,
                    &h.node,
                    &gate,
                    settlement.clone()
                ));
                tokio::select! {
                    result = &mut settling => return Err(format!("settlement ended before the census barrier: {result:?}").into()),
                    blocked = wait_for_lock(h, blocker) => blocked?,
                }
                let (replacement, payload) = resume_replay_command(
                    &owner,
                    lost,
                    reference,
                    INTENT,
                    &original,
                    lost.continuity.server_sequence,
                )
                .await?;
                assert_eq!(
                    replacement.continuity.connection_generation,
                    admitted.continuity.connection_generation + 1
                );
                assert_eq!(
                    payload,
                    wire::encode_house_result(wire::HouseDisposition::Ok, 0)
                );
                let stale = admitted
                    .item_fence
                    .ok_or("missing original controller fence")?;
                // An old controller's fresh ordinal must be fenced even with
                // settlement in flight and a deadline that still admits bids.
                let stale_bid = HouseBidRequest {
                    operation_id: id(77),
                    command: CommandRef::new(stale.game_session_id, CommandId::new(20).map_err(debug)?),
                    house_key: HOUSE.into(),
                    maximum: 60,
                    content_digest: digest,
                    kind: "private_house",
                    catalogue_rent: 20,
                };
                assert!(matches!(
                    h.root
                        .house_bid(&authority, &h.node, &gate, stale, stale_bid)
                        .await,
                    Err(HouseOwnershipError::AuthorityRejected)
                ));
                lock.rollback().await?;
                assert_eq!(
                    settling.await.map_err(debug)?,
                    HouseOwnershipOutcome::NotDue
                );
                assert_eq!(money(h).await?, (10, 90, 1));
                assert_eq!(title(h).await?, (2, None, None));
                admitted = replacement;
            } else if competing {
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut admitted, command, INTENT, &bid(maximum)).await?,
                    (
                        CommandStatus::Accepted,
                        wire::encode_house_result(wire::HouseDisposition::Ok, 0)
                    )
                );
                assert_eq!(money(h).await?, (balance - held, held, 1));
                assert_eq!(title(h).await?, (2, None, None));
            } else {
                let command = admitted.continuity.next_command_id;
                let acl = intent(4, &[8, 1, 16, 1]);
                let (status, payload) = exchange(&owner, &mut admitted, command, INTENT, &acl).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let (body, reason) = split_command_refusal_detail(&payload).map_err(debug)?;
                assert_eq!(
                    body,
                    wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
                );
                assert_eq!(reason, Some(RefusalDetail::AccessDenied));
                assert_eq!(money(h).await?, (100, 0, 0));
                assert_eq!(title(h).await?, (2, None, None));
                let command = admitted.continuity.next_command_id;
                // The 90-gold maximum plus 20 gold of rent exceeds the 100-gold balance.
                let (status, payload) =
                    exchange(&owner, &mut admitted, command, INTENT, &bid(90)).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let (body, reason) = split_command_refusal_detail(&payload).map_err(debug)?;
                assert_eq!(
                    body,
                    wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
                );
                assert_eq!(reason, Some(RefusalDetail::InsufficientFunds));
                assert_eq!(money(h).await?, (100, 0, 0));
                assert_eq!(title(h).await?, (2, None, None));
            }

            sqlx::query("UPDATE game_house_auctions SET ends_at=clock_timestamp()-interval '1 second' WHERE house_key=$1")
                .bind(HOUSE).execute(&h.pool).await?;
            if matches!(case, Case::Funded) {
                assert_eq!(
                    h.root
                        .house_settlement(&authority, &h.node, &gate, settlement.clone())
                        .await
                        .map_err(debug)?,
                    HouseOwnershipOutcome::Applied
                );
                let expected = (3, Some(id(41).to_vec()), Some(id(41).to_vec()));
                assert_eq!(title(h).await?, expected);
                assert_eq!(money(h).await?, (80, 0, 3));
                assert_eq!(
                    h.root
                        .house_settlement(&authority, &h.node, &gate, settlement)
                        .await
                        .map_err(debug)?,
                    HouseOwnershipOutcome::Replayed
                );
                assert_eq!(title(h).await?, expected);
                assert_eq!(money(h).await?, (80, 0, 3));
                // https://tibia.fandom.com/wiki/House#Auction specifies winning price plus first rent.
                let entries: Vec<(i16, i64)> = sqlx::query_as(
                    "SELECT kind,amount FROM game_account_bank_entries WHERE house_operation_id IS NOT NULL ORDER BY kind",
                ).fetch_all(&h.pool).await?;
                assert_eq!(entries, [(7, 90), (8, 70), (10, 20)]);
                let command = admitted.continuity.next_command_id;
                let page = sale::encode_request(&sale::HouseSaleRequest::catalogue(String::new()))
                    .map_err(debug)?;
                let (status, reply) =
                    exchange(&owner, &mut admitted, command, sale::COMMAND, &page).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let page = sale::decode_reply(&reply).map_err(debug)?;
                let row = page
                    .rows
                    .iter()
                    .find(|row| row.house == HOUSE)
                    .ok_or("title missing in ownership catalogue")?;
                assert_eq!(row.owner, "Fixture Hero");
                assert_eq!(row.revision, 2);
                let stale_notice = sale::encode_request(&sale::HouseSaleRequest {
                    house: HOUSE.into(),
                    action: 1,
                    expected_revision: 1,
                    due_at_unix_ms: page.now_unix_ms + 2 * 86_400_000,
                    recipient: String::new(),
                    price: 0,
                    after_house: String::new(),
                })
                .map_err(debug)?;
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut admitted, command, sale::COMMAND, &stale_notice).await?,
                    (CommandStatus::Rejected, Vec::new())
                );
                let dispositions: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_house_dispositions WHERE house_key=$1",
                )
                .bind(HOUSE)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(dispositions, 0);
                assert_eq!(title(h).await?, expected);
                assert_eq!(money(h).await?, (80, 0, 3));
            } else if competing {
                let activated_gate = if matches!(case, Case::OfflinePremium | Case::ExpiredPremium) {
                    Some(activated_settlement_gate(h, matches!(case, Case::ExpiredPremium)).await?)
                } else {
                    None
                };
                let gate = activated_gate.as_ref().unwrap_or(&gate);
                // Crystal 201189f8 src/game/game.cpp:12489-12502 keeps the earlier
                // bidder on an equal maximum. The earlier Account sorts later by UUID.
                // https://tibia.fandom.com/wiki/House#Auction
                assert_eq!(
                    h.root
                        .house_settlement(&authority, &h.node, gate, settlement.clone())
                        .await
                        .map_err(debug)?,
                    HouseOwnershipOutcome::Applied
                );
                if matches!(case, Case::ExpiredPremium) {
                    assert_eq!(title(h).await?, (3, Some(id(41).to_vec()), Some(id(41).to_vec())));
                    assert_eq!(money(h).await?, (balance - 20, 0, 3));
                    return Ok(());
                }
                let earlier = Some(seed::sid(90, 1).to_vec());
                assert_eq!(title(h).await?, (3, earlier.clone(), earlier));
                let price = if maximum == 60 { 61 } else { 70 };
                // The online bid's hold, price and rent; a winner below its maximum also gets
                // the unspent part of its hold back in one release entry.
                let entries = if price < 70 { 4 } else { 3 };
                assert_eq!(money(h).await?, (balance - held, held, entries));
                let winner: (i64, i64, i64) = sqlx::query_as(
                    "SELECT price,first_rent,balance_after FROM game_house_operations WHERE kind=2",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(winner, (price, 20, balance - price - 20));
                assert_eq!(
                    h.root
                        .house_settlement(
                            &authority,
                            &h.node,
                            gate,
                            HouseSettlementRequest {
                                step: 1,
                                ..settlement
                            }
                        )
                        .await
                        .map_err(debug)?,
                    HouseOwnershipOutcome::Applied
                );
                assert_eq!(money(h).await?, (balance, 0, entries + 1));
            } else {
                let command = admitted.continuity.next_command_id;
                // This bid is affordable and would have succeeded before the deadline.
                assert_eq!(
                    exchange(&owner, &mut admitted, command, INTENT, &bid(70)).await?,
                    (
                        CommandStatus::Accepted,
                        wire::encode_house_result(wire::HouseDisposition::Rejected, 0)
                    )
                );
                // The wire contract has no closed-auction disposition. Assert
                // the precise reason at the durable owner as well as the wire reply.
                let fence = admitted.item_fence.ok_or("missing controller fence")?;
                let request = HouseBidRequest {
                    operation_id: id(77),
                    command: CommandRef::new(fence.game_session_id, CommandId::new(20).map_err(debug)?),
                    house_key: HOUSE.into(),
                    maximum: 70,
                    content_digest: digest,
                    kind: "private_house",
                    catalogue_rent: 20,
                };
                let result = h
                    .root
                    .house_bid(&authority, &h.node, &gate, fence, request)
                    .await;
                assert!(
                    matches!(result, Err(HouseOwnershipError::AuctionClosed)),
                    "{result:?}"
                );
                assert_eq!(money(h).await?, (100, 0, 0));
                assert_eq!(title(h).await?, (2, None, None));
            }

            drop(owner);
            drop(authority);
            drop(seal);
            Ok(())
        }).await?;
        let name = match case {
            Case::ActivationProof => "house_auction_defers_without_activation_and_clock_proof",
            Case::FullCensus => "house_auction_full_census_preserves_foreground_bid_budget",
            Case::Funded => "f_s05_funded_bid_lost_ack_and_settlement_debit_once",
            Case::Refusals => "f_s05_refused_house_intents_leave_title_and_escrow_unchanged",
            Case::Tie => "f_s05_equal_maximum_awards_title_to_earlier_bid_and_refunds_loser",
            Case::HighBalances => "f_s05_near_hard_cap_winner_settles_and_loser_is_refunded",
            Case::OfflinePremium => "f_s05_offline_premium_bidder_wins_against_online_bidder",
            Case::ExpiredPremium => "f_s05_expired_bidder_snapshot_cannot_stall_settlement",
        };
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn seed_full_census(
    h: &Harness,
    world: WorldId,
    digest: &[u8; 32],
) -> TestResult<crate::durability::house_ownership::HouseSettlementRequest> {
    let house_key = "oteryn:content.house.full_census";
    let auction = id(217);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest)
        VALUES(encode($1,'hex')::uuid,$2,'private_house',2,0,$3)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(house_key)
    .bind(digest.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref)
        VALUES(encode($1,'hex')::uuid,$2,1,game_character_uuid_v7())")
        .bind(world.as_bytes().as_slice()).bind(house_key).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,0,clock_timestamp()-interval '1 second')")
        .bind(auction.as_slice()).bind(world.as_bytes().as_slice()).bind(house_key).execute(&mut *tx).await?;
    sqlx::query("CREATE TEMP TABLE auction_fixture_accounts ON COMMIT DROP AS
        SELECT i,game_character_uuid_v7() AS account,game_character_uuid_v7() AS actor FROM generate_series(1,256) g(i)")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_account_guards(account_id) SELECT account FROM auction_fixture_accounts")
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,
        profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
        SELECT actor,account,encode($1,'hex')::uuid,1,1,'profile-1','ruleset-1','content-1',
            'starter-1','Bidder '||chr(65+i/26)||chr(65+i%26)
        FROM auction_fixture_accounts")
        .bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
    let inserted = sqlx::query("INSERT INTO game_house_bids(auction_id,account_id,world_id,character_id,
        maximum,first_rent,reached_order,state,escrow_gold)
        SELECT encode($1,'hex')::uuid,account,encode($2,'hex')::uuid,actor,0,0,i,1,0 FROM auction_fixture_accounts")
        .bind(auction.as_slice()).bind(world.as_bytes().as_slice()).execute(&mut *tx).await?;
    assert_eq!(inserted.rows_affected(), 256);
    tx.commit().await?;
    // The pass carries the ordinary pass deadline, so its `transaction_timeout` says nothing
    // about the budget. Measure the whole settlement transaction at COMMIT instead.
    sqlx::query(
        "CREATE FUNCTION assert_auction_pass_budget() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN
            IF current_setting('transaction_timeout') = '0' THEN
                RAISE EXCEPTION 'auction settlement runs without a transaction deadline';
            END IF;
            IF TG_WHEN = 'AFTER'
                AND clock_timestamp() - transaction_timestamp() > interval '500 milliseconds' THEN
                RAISE EXCEPTION 'auction settlement held the holder for %',
                    clock_timestamp() - transaction_timestamp();
            END IF;
            RETURN NEW;
        END $$",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "CREATE TRIGGER assert_auction_pass_deadline BEFORE INSERT ON game_house_settlement_steps
        FOR EACH ROW EXECUTE FUNCTION assert_auction_pass_budget()",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "CREATE CONSTRAINT TRIGGER assert_auction_pass_budget AFTER INSERT ON game_house_settlement_steps
        DEFERRABLE INITIALLY DEFERRED
        FOR EACH ROW EXECUTE FUNCTION assert_auction_pass_budget()",
    )
    .execute(&h.pool)
    .await?;
    Ok(HouseSettlementRequest {
        world,
        house_key: house_key.into(),
        auction,
        step: 0,
    })
}
