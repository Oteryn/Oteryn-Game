use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::{CommandStatus, coin_transfer as wire};
use serde_json::{Value, json};
use std::sync::Arc;

#[path = "coin_market/peer.rs"]
mod peer;

#[test]
fn malformed_and_unavailable_coin_gifts_leave_no_quotes_or_operations() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| "gift refusal scenario panicked")??;
    println!(
        "POSTGRES_CASE_COMPLETED malformed_and_unavailable_coin_gifts_leave_no_quotes_or_operations"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "gift_refusal", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut owner = deps.owner(&harness, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let current = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let wallet = Arc::new(std::sync::Mutex::new(peer::State::default()));
        let store = |coins| {
            Some(Arc::new(tokio::sync::Mutex::new(
                StoreClient::new(Box::new(peer::NoStore), "platform-test".into()).with_coins(coins),
            )))
        };
        owner.store = store(Some(peer::client(&wallet)));
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 18, 37, 63, wire::CAPABILITY],
        )
        .ok_or("coin capabilities")?;
        let review = wire::encode(&wire::Request {
            action: 1,
            recipient: "Gift Recipient".into(),
            amount: 25,
            ..Default::default()
        })
        .map_err(debug)?;
        for (service, payload, expected) in [
            (owner.store.clone(), &[8][..], "invalid"),
            (None, review.as_slice(), "unavailable"),
            (store(None), review.as_slice(), "unavailable"),
            (
                store(Some(peer::client(&wallet).with_transfers_enabled(false))),
                review.as_slice(),
                "unavailable",
            ),
        ] {
            owner.store = service;
            let command_id = admitted.continuity.next_command_id;
            let (status, bytes) =
                exchange(&owner, &mut admitted, command_id, wire::COMMAND, payload).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let reply: Value = serde_json::from_str(&wire::decode_reply(&bytes).map_err(debug)?)?;
            assert_eq!(reply, json!({"result": expected}));
            let counts: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_coin_gift_quotes), (SELECT count(*) FROM game_coin_operations)",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(counts, (0, 0));
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

mod reconnect {
    use super::super::cyclopedia_fixtures::support::exchange;
    use super::super::fixture::{Harness, debug, id, run};
    use super::super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    use super::super::{Dependencies, TestResult};
    use crate::content::channel_content_pin::ChannelContentPin;
    use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as chars};
    use crate::foundation::AuthenticatedTransportRefV1;
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{
        AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
        ResumeAttempt,
    };
    use crate::gameplay_transport::{ComposedFreshAdmission, canonical_uuid};
    use crate::native_admission_source::store::StoreClient;
    use oteryn_protocol_oteryn::{CommandStatus, coin_transfer as wire};
    use serde_json::Value;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::peer;

    const CAPABILITIES: &[u32] = &[4, 6, 18, 37, 63, wire::CAPABILITY];

    #[derive(Clone, Copy)]
    enum Case {
        Reconnect,
        MixedBalance,
    }

    #[test]
    fn successor_generation_polls_original_gift_after_lost_ack_without_second_debit() -> TestResult
    {
        run_case(
            "successor_generation_polls_original_gift_after_lost_ack_without_second_debit",
            Case::Reconnect,
        )
    }

    #[test]
    fn mixed_legacy_gift_balance_excludes_reservations_and_preserves_the_restricted_bucket()
    -> TestResult {
        run_case(
            "mixed_legacy_gift_balance_excludes_reservations_and_preserves_the_restricted_bucket",
            Case::MixedBalance,
        )
    }

    fn run_case(name: &'static str, case: Case) -> TestResult {
        if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
            return Ok(());
        }
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || scenario(case).map_err(|err| err.to_string()))?
            .join()
            .map_err(|_| format!("{name} panicked"))??;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    }

    async fn call(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        request: &wire::Request,
    ) -> TestResult<Value> {
        let command_id = admitted.continuity.next_command_id;
        let payload = wire::encode(request).map_err(debug)?;
        let (status, bytes) =
            exchange(owner, admitted, command_id, wire::COMMAND, &payload).await?;
        assert_eq!(status, CommandStatus::Accepted);
        Ok(serde_json::from_str(
            &wire::decode_reply(&bytes).map_err(debug)?,
        )?)
    }

    fn confirmation(quote: &Value, review: wire::Request) -> TestResult<wire::Request> {
        let hex = quote["quote"]
            .as_str()
            .ok_or("gift quote")?
            .replace('-', "");
        assert_eq!(hex.len(), 32);
        let mut quote_id = [0; 16];
        for (byte, pair) in quote_id.iter_mut().zip(hex.as_bytes().chunks_exact(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair)?, 16)?;
        }
        Ok(wire::Request {
            action: 2,
            operation: id(120),
            quote: quote_id,
            ..review
        })
    }

    async fn mixed_balance(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        review: &wire::Request,
    ) -> TestResult {
        // Tibia manual §6.1 and §6.2, capture 2026-09-28
        // (docs/reference/tibia-manual/store.md:15-19,38-43): restricted coins
        // cannot fund a gift, and gifts use 25-coin increments.
        // Game's v1 compatibility rule sums the legacy available fields on review
        // (docs/contracts/COIN_TRANSFER_GAME_V1.md:9-15). The Platform peer
        // confirms the debit from the transferable bucket.
        let available = call(
            owner,
            admitted,
            &wire::Request {
                amount: 150,
                ..review.clone()
            },
        )
        .await?;
        assert_eq!(available["result"], "ok");
        assert_eq!(available["amount"], "150");
        assert_eq!(available["transferable"], "100");
        assert_eq!(available["non_transferable"], "50");
        let including_reserved = call(
            owner,
            admitted,
            &wire::Request {
                amount: 175,
                ..review.clone()
            },
        )
        .await?;
        assert_eq!(
            including_reserved,
            serde_json::json!({"result":"insufficient_transferable"})
        );

        let eligible = wire::Request {
            amount: 100,
            ..review.clone()
        };
        let quote = call(owner, admitted, &eligible).await?;
        assert_eq!(quote["result"], "ok");
        let confirm = confirmation(&quote, eligible)?;
        let settled = call(owner, admitted, &confirm).await?;
        assert_eq!(settled["operation"], canonical_uuid(&confirm.operation));
        assert_eq!(settled["pending"], false);
        let receipt = &settled["receipt"]["receipt"];
        assert_eq!(receipt["amount"], "100");
        assert_eq!(receipt["transferable_after"], "0");
        assert_eq!(receipt["non_transferable_after"], "50");
        assert_eq!(receipt["reserved_after"], "25");
        Ok(())
    }

    fn scenario(case: Case) -> TestResult {
        run(async |admin| {
            let h =
                Harness::create_with_admission_seed(admin, "gift_reconnect", false, false).await?;
            let recovery = RecoverySource::start(&h).await?;
            prepare_owned_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = super::super::fixture::fence(1)?.runtime_scope.world_id();
            let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
            let start = room.entry_start();
            let pin = ChannelContentPin::from_activation(
                world,
                1,
                room.compiled().server_digest(),
                room.compiled().client_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            );
            let deps = Dependencies::with_content(
                pin,
                room,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &recovery.evidence;
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let store = FreshAdmissionStore::from_root(h.root.clone());
            admitted.item_fence = crate::gameplay_transport::item_fence_of(
                store.current_session(admitted.game_session_id).await?,
            );
            owner.states.command_ingress.admit(admitted.game_session_id);

            let recipient_account = chars::sid(91, 2);
            chars::historical_character(
                &h.pool,
                91,
                crate::domain::CharacterId::from_bytes(chars::sid(91, 1)).map_err(debug)?,
                recipient_account,
                id(99),
                "Gift Recipient",
            )
            .await?;
            let sender = canonical_uuid(&id(40));
            let recipient = canonical_uuid(&recipient_account);
            let mut state = peer::State::default();
            state.wallets.insert(
                sender.clone(),
                peer::Wallet {
                    transferable: 100,
                    non_transferable: 50,
                    reserved: 25,
                },
            );
            state
                .wallets
                .insert(recipient.clone(), peer::Wallet::default());
            let wallet = Arc::new(Mutex::new(state));
            owner.store = Some(Arc::new(tokio::sync::Mutex::new(
                StoreClient::new(Box::new(peer::NoStore), "platform-test".into())
                    .with_coins(Some(peer::client(&wallet))),
            )));
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), CAPABILITIES)
                    .ok_or("gift capabilities")?;

            let review = wire::Request {
                action: 1,
                recipient: "Gift Recipient".into(),
                amount: 25,
                ..Default::default()
            };
            if matches!(case, Case::MixedBalance) {
                mixed_balance(&owner, &mut admitted, &review).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let quote = call(&owner, &mut admitted, &review).await?;
            assert_eq!(quote["result"], "ok");
            let confirm = confirmation(&quote, review)?;
            let operation = confirm.operation;
            let operation_key = canonical_uuid(&operation);
            wallet.lock().map_err(|_| "wallet")?.dropped_ack = true;
            let pending = call(&owner, &mut admitted, &confirm).await?;
            assert_eq!(pending["operation"], operation_key);
            assert_eq!(pending["pending"], true);
            assert!(pending["receipt"].is_null());
            assert_eq!(wallet.lock().map_err(|_| "wallet")?.mutations, 1);

            let old_fence = admitted.item_fence.ok_or("predecessor fence")?;
            assert_eq!(
                owner.lose_control(admitted, Duration::ZERO, None).await,
                ControlLossResult::Recorded
            );
            let token = RecoverySource::token(2)?;
            let mut successor = owner
                .resume(ResumeAttempt {
                    game_session_id: admitted.game_session_id,
                    recovery_material: token.as_bytes(),
                    transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                    last_applied_server_sequence: admitted.continuity.server_sequence,
                    supported_capabilities: CAPABILITIES,
                })
                .await
                .map_err(debug)?;
            assert_eq!(successor.game_session_id, admitted.game_session_id);
            assert_eq!(
                successor.continuity.connection_generation,
                admitted.continuity.connection_generation + 1
            );
            let stale = h
                .root
                .coin_owner(&authority, &h.node, world, Some(old_fence))?;
            assert!(stale.detail(operation_key.clone()).await.is_err());

            let poll = wire::Request {
                action: 3,
                operation,
                ..Default::default()
            };
            assert_eq!(call(&owner, &mut successor, &poll).await?, pending);
            let updated = sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE operation_id=$1::uuid AND phase=0")
            .bind(&operation_key)
            .execute(&h.pool).await?;
            assert_eq!(updated.rows_affected(), 1);
            let worker = h.root.coin_owner(&authority, &h.node, world, None)?;
            assert!(
                crate::gameplay_transport::coin_market::reconcile_coin_market(
                    &worker,
                    &mut peer::client(&wallet)
                )
                .await
            );
            let settled = call(&owner, &mut successor, &poll).await?;
            assert_eq!(settled["operation"], operation_key);
            assert_eq!(settled["pending"], false);
            assert_eq!(settled["receipt"]["receipt"]["amount"], "25");
            assert_eq!(settled["receipt"]["receipt"]["transferable_after"], "75");
            assert_eq!(call(&owner, &mut successor, &poll).await?, settled);
            assert_eq!(call(&owner, &mut successor, &confirm).await?, settled);
            let counts: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_coin_operations), (SELECT count(*) FROM game_coin_receipts)",
        ).fetch_one(&h.pool).await?;
            assert_eq!(counts, (1, 1));
            {
                let wallet = wallet.lock().map_err(|_| "wallet")?;
                assert_eq!(wallet.mutations, 1);
                let source = wallet.wallets.get(&sender).ok_or("sender balance")?;
                assert_eq!(
                    (
                        source.transferable,
                        source.non_transferable,
                        source.reserved
                    ),
                    (75, 50, 25)
                );
                assert_eq!(
                    wallet
                        .wallets
                        .get(&recipient)
                        .ok_or("recipient balance")?
                        .transferable,
                    25
                );
                for (account, delta) in [(sender, "-25"), (recipient, "25")] {
                    let entries = wallet.entries.get(&account).ok_or("wallet entries")?;
                    assert_eq!(entries.len(), 1);
                    assert_eq!(entries[0].operation_id, operation_key);
                    assert_eq!(entries[0].available_delta, delta);
                    assert_eq!(entries[0].reserved_delta, "0");
                }
            }
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    }
}
