//! E06 prefix: retain a real, uncancelled buy offer and its escrow across relog.
//! Advance the disposable market clock to exercise the native expiry writer.

use super::full_world_support::*;
use crate::durability::bank::{
    BankCoinFacts, BankDepositRequest, BankOperationIdentity, BankOperationOccurrence,
    BankOperationOutcome, BankResult,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, IDLE_LIVENESS, SessionContinuity,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_economy::market::{LIFETIME_US, placement_fee};
use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType, logout, market};
use sqlx::PgPool;

#[test]
fn market_uncancelled_buy_escrow_survives_fresh_login_and_expires_on_schedule() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("market-uncancelled-offer", journey)
}

fn journey() -> TestResult {
    world_scenario!(
        "market_uncancelled",
        |h,
         request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            while position(&owner, actor).await?.x > LOCKER_CELL.x {
                step_west(&mut owner, actor, session).await?;
            }
            assert_eq!(position(&owner, actor).await?, LOCKER_CELL);
            let initial = fund_bank(&h, &owner, admitted).await?;
            let (consumer, clock, activation, _) =
                crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(
                    id(40),
                );
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await?;
            let premium =
                crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                    consumer,
                    Some(clock),
                    Some(activation),
                    Some(h.root.clone()),
                );
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[
                    4,
                    6,
                    logout::CAPABILITY_LOGOUT_V1,
                    CAPABILITY_DEPOT_V1,
                    market::CAPABILITY_MARKET_V1,
                ],
            )
            .ok_or("market and logout capabilities")?;

            let wares = market_command(&owner, &mut admitted, request_for(1)).await?;
            let definition = wares.rows.first().ok_or("marketable ware")?.definition;
            let buy = market::MarketRequest {
                definition,
                amount: 2,
                price: 7,
                ..request_for(5)
            };
            let escrow = u64::from(buy.amount) * buy.price;
            let fee = placement_fee(buy.amount, buy.price).map_err(debug)?;
            let created = market_command(&owner, &mut admitted, buy).await?;
            assert_ne!(created.offer, [0; 16]);
            let expected_balance = initial - i64::try_from(fee + escrow)?;
            let reserved = offer_state(&h.pool, &created.offer).await?;
            assert_eq!(
                (reserved.0, reserved.1, reserved.3),
                (1, i64::try_from(escrow)?, expected_balance)
            );
            assert_eq!(reserved.2, LIFETIME_US);
            let own = market_command(&owner, &mut admitted, request_for(3)).await?;
            assert_eq!(own.rows.len(), 1);
            let row = &own.rows[0];
            assert_eq!(
                (
                    row.offer,
                    row.definition,
                    row.side,
                    row.amount,
                    row.price,
                    row.state
                ),
                (created.offer, definition, 1, buy.amount, buy.price, 1)
            );

            let response = exchange(
                &owner,
                &mut admitted,
                logout::COMMAND_TYPE_LOGOUT_INTENT,
                &logout::encode_logout_intent(),
            )
            .await?;
            assert_eq!(
                logout::decode_logout_result(&response).map_err(debug)?,
                LogoutResult::Accepted
            );
            // Exercise the same World job the node scheduler calls, while the buyer is offline.
            assert!(!h.root.advance_market(&authority, &h.node, world_id).await?);
            assert_eq!(offer_state(&h.pool, &created.offer).await?, reserved);

            let mut successor = relog(&h, &owner, admitted).await?;
            assert_eq!(
                position(&owner, successor.runtime_actor.ok_or("relogged actor")?).await?,
                LOCKER_CELL
            );
            let visible = market_command(&owner, &mut successor, request_for(3)).await?;
            assert_eq!(visible.rows, own.rows);
            let history = market_command(&owner, &mut successor, request_for(4)).await?;
            assert!(
                history.rows.is_empty(),
                "uncancelled offer already in history: {history:?}"
            );
            assert_eq!(offer_state(&h.pool, &created.offer).await?, reserved);
            let response = exchange(
                &owner,
                &mut successor,
                logout::COMMAND_TYPE_LOGOUT_INTENT,
                &logout::encode_logout_intent(),
            )
            .await?;
            assert_eq!(
                logout::decode_logout_result(&response).map_err(debug)?,
                LogoutResult::Accepted
            );

            // The deployed clock is real wall time. Only the private harness
            // installs a different implementation, with read-only runtime access.
            let clock_is_wall_time: bool = sqlx::query_scalar(
                "SELECT abs(public.game_market_now_us()-floor(extract(epoch FROM clock_timestamp())*1000000)::bigint)<1000000",
            ).fetch_one(&h.pool).await?;
            assert!(clock_is_wall_time);
            sqlx::raw_sql(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/qualification/node_boot/market_clock.sql"
            )))
            .execute(&h.pool)
            .await?;
            let runtime_can_advance: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('oteryn_game_runtime','qualification_market_clock.offset','UPDATE')",
            ).fetch_one(&h.pool).await?;
            assert!(!runtime_can_advance);

            let minute_us = i64::try_from(Duration::from_secs(60).as_micros())?;
            sqlx::query(
                "UPDATE qualification_market_clock.offset SET offset_us=$1 WHERE singleton",
            )
            .bind(LIFETIME_US - minute_us)
            .execute(&h.pool)
            .await?;
            assert!(!h.root.advance_market(&authority, &h.node, world_id).await?);
            assert_eq!(offer_state(&h.pool, &created.offer).await?, reserved);

            sqlx::query(
                "UPDATE qualification_market_clock.offset SET offset_us=$1 WHERE singleton",
            )
            .bind(LIFETIME_US)
            .execute(&h.pool)
            .await?;
            assert!(h.root.advance_market(&authority, &h.node, world_id).await?);
            let refunded = initial - i64::try_from(fee)?;
            assert_eq!(
                offer_state(&h.pool, &created.offer).await?,
                (4, 0, LIFETIME_US, refunded)
            );
            let receipt: (i64, i64, i64) = sqlx::query_as(
                "SELECT s.escrow_delta, b.amount, s.occurred_at_us-o.expires_at_us
                   FROM game_market_settlements s JOIN game_market_offers o USING (offer_id, world_id)
                   JOIN game_account_bank_entries b ON b.market_transaction_id=s.transaction_id
                  WHERE o.offer_id=encode($1,'hex')::uuid AND s.kind=4 AND b.market_kind='MARKET_ESCROW_RETURN'",
            ).bind(created.offer.as_slice()).fetch_one(&h.pool).await?;
            let escrow = i64::try_from(escrow)?;
            assert_eq!((receipt.0, receipt.1), (-escrow, escrow));
            assert!((0..=minute_us).contains(&receipt.2));
            assert!(!h.root.advance_market(&authority, &h.node, world_id).await?);
            assert_eq!(
                offer_state(&h.pool, &created.offer).await?,
                (4, 0, LIFETIME_US, refunded)
            );
            eprintln!(
                "E06_POSTGRES_CASE PASS offer retained after relog, expired on schedule, and refunded once"
            );

            drop(owner);
            drop(authority);
            drop(seal);
            drop(request);
            h.cleanup().await
        }
    )
}

async fn fund_bank(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<i64> {
    let purse = u64::try_from(gold(&ledger(h).await?))?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let typed = |key| -> TestResult<TypedDefinitionRef> {
        let reference = index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("coin reference")?;
        crate::gameplay_transport::item_look::typed_definition(index, reference)
            .ok_or_else(|| "coin definition".into())
    };
    let deposit = BankDepositRequest {
        identity: BankOperationIdentity {
            occurrence: BankOperationOccurrence::from_bytes(id(141)).map_err(debug)?,
            transaction_id: id(142),
            event_id: id(143),
            occurred_at_unix_ms: i64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_millis(),
            )?,
            server_build_id: "test/1".into(),
        },
        amount: purse,
        coins: BankCoinFacts {
            gold: typed(GOLD)?,
            platinum: typed("oteryn:item.tibia.i3035")?,
            crystal: typed("oteryn:item.tibia.i3043")?,
            backpack: generation_item_facts(native, &typed(BACKPACK)?).map_err(debug)?,
        },
        change_item_instance_ids: [id(144), id(145)],
    };
    let outcome = h
        .root
        .bank_deposit(
            owner.character,
            owner.holder,
            admitted.item_fence.ok_or("deposit fence")?,
            deposit,
        )
        .await?;
    let BankOperationOutcome::Committed(deposit) = outcome else {
        return Err(format!("bank deposit outcome: {outcome:?}").into());
    };
    assert_eq!(deposit.result, BankResult::Ok);
    let entry = deposit.entries.first().ok_or("bank deposit ledger entry")?;
    assert_eq!(entry.balance_after, purse);
    Ok(i64::try_from(entry.balance_after)?)
}

fn request_for(action: u8) -> market::MarketRequest {
    market::MarketRequest {
        action,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    }
}

async fn market_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: market::MarketRequest,
) -> TestResult<market::MarketReply> {
    let payload = market::encode_request(request).map_err(debug)?;
    let response = exchange(owner, admitted, market::COMMAND_TYPE_MARKET, &payload).await?;
    let reply = market::decode_reply(&response).map_err(debug)?;
    assert_eq!((reply.action, reply.code), (request.action, 1), "{reply:?}");
    Ok(reply)
}

async fn offer_state(pool: &PgPool, offer: &[u8; 16]) -> TestResult<(i16, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT o.state, o.escrow_gold::bigint, o.expires_at_us-o.created_at_us, b.balance
         FROM game_market_offers o JOIN game_account_bank_balances b USING (account_id, world_id)
         WHERE o.offer_id=encode($1,'hex')::uuid",
    )
    .bind(offer.as_slice())
    .fetch_one(pool)
    .await?)
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_type: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let before = *admitted;
    let command_id = before.continuity.next_command_id;
    let bytes = wire::encode_client_command(
        before.continuity.connection_generation,
        &wire::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await };
    let driving = async move {
        write_frame(&mut client, &bytes).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = wire::decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = wire::decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(
                    result.status,
                    CommandStatus::Accepted,
                    "command {command_type}: {result:?}"
                );
                return Ok::<_, Box<dyn std::error::Error>>(result.payload.to_vec());
            }
        }
    };
    let (end, reply) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    let reply = reply?;
    match end {
        ConnectionEnd::AdmittedThenLoggedOut(_)
            if command_type == logout::COMMAND_TYPE_LOGOUT_INTENT => {}
        ConnectionEnd::AdmittedThenDisconnected(next)
            if command_type != logout::COMMAND_TYPE_LOGOUT_INTENT =>
        {
            *admitted = next
        }
        other => return Err(format!("command {command_type} ended {other:?}").into()),
    }
    Ok(reply)
}

async fn relog(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    previous: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let session = relogin(h).await?;
    assert_ne!(session, previous.game_session_id);
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    let restored = owner
        .read_admission_position(fence)
        .await
        .map_err(|()| "successor position")?;
    assert!(matches!(restored, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, session, &restored)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(session, actor, &restored, fence));
    let mut successor = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        item_fence: Some(fence.item_fence()),
        controller: Some(ControllerBinding {
            account_id: id(40),
            transport: current.current_transport().ok_or("successor transport")?,
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: previous.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..previous
    };
    owner.admit_progression_session(&mut successor).await;
    Ok(successor)
}
