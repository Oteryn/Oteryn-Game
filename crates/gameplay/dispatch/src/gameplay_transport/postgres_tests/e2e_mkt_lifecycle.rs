use super::{
    Dependencies, FreshAdmissionStore, TestResult,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    e2e_mkt_rows::{
        PLACEMENT_FEE, PRICE, START_GOLD, WARE, assert_return, assert_sale, buy_gold, custody,
        durable_effects, gold, item_audit, live_stock, market_events, market_reserved,
        offer_for_item, offer_state, seed_gold, seed_stock,
    },
    e2e_mkt_wire::{LostMarket, Transport, assert_fresh_view, read_result, send},
    fixture::{Harness, debug, id, run},
    full_world_support::{BACKPACK, GOLD, LOCKER_CELL},
    house_transfer_fixtures::{RecoverySource, prepare_owned_session},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::guild_chat_fixture::sid;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, NodeId, RuntimeScopeRefV1, WorldId};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, admit_frame, serve_admitted,
    },
    item_fence_of,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
    tcp_tls::read_frame,
};
use crate::map::{
    boot::{BootPins, boot, tests::bundle_with_item_ids},
    facts::ItemDefinition,
    overlay::TilePos,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, CommandStatus, MessageType,
    atelier::resources::CAPABILITY_ATELIER_RESOURCES_V1,
    decode_wire_envelope,
    depot_search::CAPABILITY_DEPOT_SEARCH_V1,
    encode_client_bootstrap,
    market::{MarketReply, MarketRequest, decode_reply},
};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

const EMPTY: MarketRequest = MarketRequest {
    action: 0,
    definition: 0,
    offer: [0; 16],
    amount: 0,
    price: 0,
    anonymous: false,
    page: 0,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Restart,
    Expiry,
    CancelLostAck,
    CancelRefusalLostAck,
}

#[test]
fn e2e_mkt_sell_accept_restart_fails_closed() -> TestResult {
    timed("e2e_mkt_sell_accept_restart_fails_closed", Case::Restart)
}

#[test]
fn e2e_mkt_expiry_returns_escrow_once() -> TestResult {
    timed("e2e_mkt_expiry_returns_escrow_once", Case::Expiry)
}

#[test]
fn e2e_mkt_cancel_and_expiry_return_escrow_once() -> TestResult {
    timed(
        "e2e_mkt_cancel_and_expiry_return_escrow_once",
        Case::CancelLostAck,
    )
}

#[test]
fn e2e_mkt_cancel_lost_ack_signed_replay() -> TestResult {
    timed(
        "e2e_mkt_cancel_lost_ack_signed_replay",
        Case::CancelLostAck,
    )
}

#[test]
fn e2e_mkt_reconcile_path_replays_pending_ordinal_without_double_settlement() -> TestResult {
    timed(
        "e2e_mkt_reconcile_path_replays_pending_ordinal_without_double_settlement",
        Case::CancelLostAck,
    )
}

/// A cancel of an already-closed offer commits refusal code 6. After a lost
/// commit acknowledgement, signed resume preserves the refusal and the original loss.
#[test]
fn e2e_mkt_cancel_refusal_lost_ack_refuses_resume() -> TestResult {
    timed(
        "e2e_mkt_cancel_refusal_lost_ack_refuses_resume",
        Case::CancelRefusalLostAck,
    )
}

fn timed(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = Instant::now();
    eprintln!("{name} start elapsed_ms=0");
    let (done, finished) = std::sync::mpsc::sync_channel(1);
    let worker = std::thread::Builder::new()
        .name(name.into())
        .stack_size(64 << 20)
        .spawn(move || {
            let result = run(async |admin| {
                tokio::time::timeout(Duration::from_secs(120), scenario(admin, case)).await?
            });
            done.send(result.map_err(|error| error.to_string()))
        })?;
    let result = finished.recv_timeout(Duration::from_secs(125));
    eprintln!("{name} end elapsed_ms={}", started.elapsed().as_millis());
    let result = result?;
    worker
        .join()
        .map_err(|_| "Market scenario panicked")?
        .map_err(|_| "Market result receiver dropped")?;
    result.map_err(Into::into)
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let h = Harness::create_with_admission_seed(
        admin,
        "e2e_mkt_lifecycle",
        case == Case::Restart,
        false,
    )
    .await?;
    let result = exercise(&h, case).await;
    h.cleanup().await?;
    result
}

async fn exercise(h: &Harness, case: Case) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    if case == Case::Restart {
        // The bank resource snapshot needs a durable base vocation.
        super::atelier_fixtures::fixture::eligible(&h.pool).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, activated) = production_generation_with_pin(world_id, "content-1")?;
    let generation = controller.active().ok_or("Market content generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    assert!(native.marketable_definition(WARE, "definition-r1"));
    let (bytes, mut pins) = bundle_with_item_ids(
        (
            BACKPACK,
            definition(BACKPACK).ok_or("backpack reference")?.get() - 1,
        ),
        (GOLD, definition(GOLD).ok_or("gold reference")?.get() - 1),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let locker = bundle
        .sectors
        .iter_mut()
        .flat_map(|sector| &mut sector.tiles)
        .find(|tile| tile.x == 6)
        .and_then(|tile| tile.items.get_mut(1))
        .ok_or("depot locker")?;
    locker.attrs.depot = Some(0);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let start = TilePos {
        x: 7,
        y: 0,
        floor: -7,
    };
    let world = boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
        world_id,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: definition(key)?,
                solid: Some(key == BACKPACK),
                blocks_projectile: false,
                pickupable: key == GOLD,
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 7,
                y: 0,
                floor: 7,
            },
        )
        .ok_or("Market entry room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        world.map_revision_digest(),
        (7, 0, 7),
    );
    super::e2e_mkt_rows::record_activation(h, &pin).await?;
    if case == Case::Restart {
        // Playable entry initializes Prey against the World's reset calendar.
        super::e2e_mkt_rows::initialize_reset(h, &room).await?;
    }
    let make_runtime = || {
        ChannelRuntimeV1::from_committed_assignment(
            world_id,
            channel,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin.clone(),
        )
        .map_err(debug)
    };
    let mut deps =
        Dependencies::with_content(pin.clone(), room.clone(), native.spell_book().clone())?;
    deps.runtime = tokio::sync::Mutex::new(make_runtime()?);
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.premium_coordinator = Some(&premium);

    let mut seller = attach(h, &deps, &owner, deps.admitted.game_session_id, id(40)).await?;
    owner.admit_premium(id(40), seller.game_session_id);
    assert!(
        owner
            .session_premium_gate(seller.game_session_id)
            .await
            .premium_current()
    );
    let sell = MarketRequest {
        action: 6,
        definition: definition(WARE).ok_or("ware reference")?.get(),
        amount: 1,
        price: u64::try_from(PRICE)?,
        ..EMPTY
    };
    seed_gold(h, id(40), id(41), 210).await?;
    if case == Case::Restart {
        let buyer_character = crate::domain::CharacterId::from_bytes(sid(90, 1)).map_err(debug)?;
        crate::durability::guild_chat_fixture::historical_character(
            &h.pool,
            90,
            buyer_character,
            sid(90, 2),
            id(42),
            "Market Buyer",
        )
        .await?;
        // Use the native admission producer for the buyer's original session too.
        // The account and character guard provenance then also permits a fresh login.
        native
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
        let (buyer, _, _) = admit_fresh(&owner, sid(90, 2), buyer_character, 71).await?;
        seed_gold(h, sid(90, 2), sid(90, 1), 220).await?;
        seed_stock(h, 1).await?;
        assert_eq!(gold(h).await?, (START_GOLD, START_GOLD, 0, 0));
        assert_eq!(custody(h, 200).await?, (1, 0, 0, 0));
        let balances = [
            market_reserved(h, id(41)).await?,
            market_reserved(h, sid(90, 1)).await?,
        ];
        let audit = item_audit(&h.pool).await?;
        let created = LostMarket::execute(&owner, &h.pool, seller, sell, 72).await?;
        let offer = offer_for_item(h, 200).await?;
        created.assert_receipt_code(&h.pool, 1, offer).await?;
        assert_eq!(market_events(h).await?, [1]);
        assert_eq!(item_audit(&h.pool).await?, audit);
        assert_eq!(custody(h, 200).await?, (0, 1, 0, 0));
        assert_eq!(offer_state(h, offer).await?, (1, 1, 1));
        assert_eq!(
            market_reserved(h, id(41)).await?,
            balances[0] + 1,
            "sell placement reservation"
        );
        let placed_gold = gold(h).await?;
        assert_eq!(
            placed_gold,
            (START_GOLD - PLACEMENT_FEE, START_GOLD, 0, PLACEMENT_FEE)
        );

        let accept = MarketRequest {
            action: 8,
            offer,
            amount: 1,
            ..EMPTY
        };
        let accepted = LostMarket::execute(&owner, &h.pool, buyer, accept, 73).await?;
        accepted.assert_receipt_code(&h.pool, 1, offer).await?;
        assert_eq!(market_events(h).await?, [1, 2]);
        assert_eq!(item_audit(&h.pool).await?, audit);
        assert_sale(h, offer, placed_gold).await?;
        assert_eq!(
            [
                market_reserved(h, id(41)).await?,
                market_reserved(h, sid(90, 1)).await?
            ],
            balances,
            "acceptance releases the reservation"
        );
        let committed = durable_effects(h).await?;
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let sessions = [seller.game_session_id, buyer.game_session_id];
        let original_losses = [
            loss_window(&store, sessions[0]).await?,
            loss_window(&store, sessions[1]).await?,
        ];
        for session in [seller, buyer] {
            assert!(
                store
                    .recovery_runtime_publication(session.game_session_id)
                    .await?
                    .is_some()
            );
        }
        use super::{fixture::registered_node, planned_world_reset_fixtures::reset_fixture};
        use crate::gameplay_transport::world_required_capabilities::{
            BoundRequiredCapabilities, offered_for_scope,
        };
        let reset = super::e2e_mkt_rows::publish_reset(h, &room).await?;
        let scope = RuntimeScopeRefV1::channel(world_id, channel);
        let successor = registered_node(&h.root, 2).await?;
        reset_fixture::replace(h, world_id, channel, &successor).await?;
        let assignment = h
            .root
            .read_runtime_scope_assignment(scope)
            .await
            .map_err(debug)?
            .ok_or("replacement assignment")?;
        assert_ne!(successor.fact(), h.node.fact());
        assert_eq!(assignment.holder, Some(successor.fact()));
        assert_eq!(assignment.ownership_generation, 2);
        let mut restarted =
            Dependencies::with_content(pin.clone(), room.clone(), native.spell_book().clone())?;
        let replacement_runtime = |content_pin| -> TestResult<_> {
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world_id,
                channel,
                successor.fact().node_id(),
                successor.fact().registration_revision(),
                assignment.ownership_generation,
                assignment.source_revision,
                &assignment.decision_identity,
                2,
                content_pin,
            )
            .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            Ok(runtime)
        };
        restarted.runtime = tokio::sync::Mutex::new(replacement_runtime(pin.clone())?);
        let scope_generation =
            crate::foundation::ScopeOwnershipGeneration::new(assignment.ownership_generation)
                .map_err(debug)?;
        let door_content =
            crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
                .map_err(debug)?;
        let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
            scope,
            scope_generation,
            door_content,
        );
        *restarted.door.get_mut() = crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            scope,
            scope_generation,
        )
        .map_err(debug)?;
        let mut replacement = restarted.owner_from(&h.root, &successor, &authority);
        replacement.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[],
            scope,
            assignment.ownership_generation,
            "policy-1",
            offered_for_scope(false, None),
        )
        .map_err(debug)?;
        replacement.active_generation = Some(generation);
        replacement.movement_cells = (&cells).into();
        replacement.evidence = &evidence.evidence;
        assert_sale(h, offer, placed_gold).await?;
        assert_eq!(durable_effects(h).await?, committed, "scope reassignment");
        assert_eq!(
            [
                loss_window(&store, sessions[0]).await?,
                loss_window(&store, sessions[1]).await?
            ],
            original_losses,
            "scope reassignment or refused resume changed the original loss window"
        );
        created
            .assert_restart_refused(&replacement, &h.pool, 82, assignment.ownership_generation)
            .await?;
        assert_eq!(durable_effects(h).await?, committed, "seller signed resume");
        assert_eq!(
            [
                loss_window(&store, sessions[0]).await?,
                loss_window(&store, sessions[1]).await?
            ],
            original_losses,
            "scope reassignment or refused resume changed the original loss window"
        );
        accepted
            .assert_restart_refused(&replacement, &h.pool, 83, assignment.ownership_generation)
            .await?;
        assert_eq!(durable_effects(h).await?, committed, "buyer signed resume");
        assert_eq!(
            [
                loss_window(&store, sessions[0]).await?,
                loss_window(&store, sessions[1]).await?
            ],
            original_losses,
            "scope reassignment or refused resume changed the original loss window"
        );

        drop(owner);
        drop(deps);
        h.root
            .revoke_node_registration(h.node.fact())
            .await
            .map_err(debug)?;
        let mut grace = tokio::time::interval(Duration::from_millis(250));
        loop {
            grace.tick().await;
            let now: i64 = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            )
            .fetch_one(&h.pool)
            .await?;
            if now >= original_losses[0].1.max(original_losses[1].1) {
                break;
            }
        }
        assert_eq!(
            h.root
                .finish_world_reset(&authority, &successor, &reset, &room, &room)
                .await
                .map_err(debug)?,
            Some(1)
        );
        for session in [seller, buyer] {
            assert_eq!(
                store
                    .current_session(session.game_session_id)
                    .await?
                    .session_state(),
                crate::foundation::GameSessionState::Terminal
            );
        }
        assert_eq!(
            durable_effects(h).await?,
            committed,
            "retired-holder grace drain"
        );
        h.root
            .claim_native_admission_source_custody(&successor)
            .await?;
        super::e2e_mkt_rows::publish_scope_ready(
            h,
            &successor,
            scope,
            assignment.ownership_generation,
        )
        .await?;
        let reset_pin = ChannelContentPin::from_activation(
            world_id,
            pin.activation_sequence() + 1,
            pin.server_artifact_digest(),
            pin.client_artifact_digest(),
            pin.frame_binding_digest(),
            pin.map_revision_digest(),
            (7, 0, 7),
        );
        *replacement.runtime.lock().await = replacement_runtime(reset_pin)?;
        eprintln!(
            "Market replacement generation {} drained both retired sessions after their original grace",
            assignment.ownership_generation
        );
        login_after_grace(
            &replacement,
            seller,
            91,
            sell.definition,
            0,
            placed_gold.0 + PRICE,
        )
        .await?;
        login_after_grace(
            &replacement,
            buyer,
            92,
            sell.definition,
            1,
            placed_gold.1 - PRICE,
        )
        .await?;
        // A fresh login may deliver the character's starter kit. The Market
        // ware, its custody, the receipts and the gold ledger stay exact.
        assert_eq!(
            durable_effects(h).await?.market_and_gold,
            committed.market_and_gold,
            "both fresh logins"
        );
        assert_eq!(item_audit(&h.pool).await?, committed.item_audit);
        assert_sale(h, offer, placed_gold).await
    } else {
        seed_stock(h, 2).await?;
        let audit = item_audit(&h.pool).await?;
        let baseline = market_reserved(h, id(41)).await?;
        let cancelled = exchange(&owner, &mut seller, sell).await?.offer;
        assert_eq!(
            market_reserved(h, id(41)).await?,
            baseline + 1,
            "first sell placement reservation"
        );
        let expired = exchange(&owner, &mut seller, sell).await?.offer;
        assert_ne!(cancelled, expired);
        assert_eq!(
            market_reserved(h, id(41)).await?,
            baseline + 2,
            "second sell placement reservation"
        );
        assert_eq!(market_events(h).await?, [1, 1]);
        assert_eq!(item_audit(&h.pool).await?, audit);
        assert_eq!(offer_for_item(h, 200).await?, cancelled);
        assert_eq!(offer_for_item(h, 201).await?, expired);
        for item in [200, 201] {
            assert_eq!(custody(h, item).await?, (0, 1, 0, 0));
        }
        // Age the SQL fixture to the deadline while preserving the original 30-day term.
        let mut clock_fixture = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *clock_fixture)
            .await?;
        let aged = sqlx::query(
            "UPDATE game_market_offers SET created_at_us=1,expires_at_us=1+$2
             WHERE offer_id=encode($1,'hex')::uuid",
        )
        .bind(expired.as_slice())
        .bind(crate::durability::market::LIFETIME_US)
        .execute(&mut *clock_fixture)
        .await?;
        clock_fixture.commit().await?;
        assert_eq!(aged.rows_affected(), 1);
        // A look ends no offer. The jobs of the World do, whether somebody looks or not.
        owner.run_market_jobs().await;
        let mut first_expiry = None;
        for _ in 0..2 {
            let history =
                exchange(&owner, &mut seller, MarketRequest { action: 4, ..EMPTY }).await?;
            assert_eq!(history.rows.len(), 1);
            assert_eq!(
                (
                    history.rows[0].offer,
                    history.rows[0].state,
                    history.rows[0].amount
                ),
                (expired, 2, 1)
            );
            assert_return(h, expired, 201, 4).await?;
            assert_eq!(
                market_reserved(h, id(41)).await?,
                baseline + 1,
                "expiry releases exactly one reservation"
            );
            assert_eq!(custody(h, 200).await?, (0, 1, 0, 0));
            assert_eq!(market_events(h).await?, [1, 1, 4]);
            assert_eq!(item_audit(&h.pool).await?, audit);
            let effects = durable_effects(h).await?;
            if let Some(first) = &first_expiry {
                assert_eq!(&effects, first, "repeated history after expiry");
            } else {
                first_expiry = Some(effects);
            }
        }
        let cancel = MarketRequest {
            action: 7,
            offer: cancelled,
            ..EMPTY
        };
        if case != Case::Expiry {
            // Refusal case: close the offer first, so the lost cancel commits code 6.
            let code = if case == Case::CancelRefusalLostAck {
                assert_eq!(
                    exchange(&owner, &mut seller, cancel).await?.offer,
                    cancelled
                );
                6
            } else {
                1
            };
            let lost = LostMarket::execute(&owner, &h.pool, seller, cancel, 74).await?;
            lost.assert_receipt_code(&h.pool, code, cancelled).await?;
            assert_return(h, cancelled, 200, 3).await?;
            let before = super::market_fixtures::snapshot(h).await?;
            let operations = || {
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT (SELECT count(*) FROM game_market_operations),
                    (SELECT count(*) FROM game_market_settlements)",
                )
                .fetch_one(&h.pool)
            };
            let committed = operations().await?;
            // Recreate the node-local owners using the same durable store and content.
            // The committed receipt alone cannot recover a FND-02 boundary after restart.
            {
                let mut restarted =
                    Dependencies::with_content(pin.clone(), room, native.spell_book().clone())?;
                restarted.runtime = tokio::sync::Mutex::new(make_runtime()?);
                let mut restarted_owner = restarted.owner(h, &authority);
                restarted_owner.active_generation = Some(generation);
                restarted_owner.movement_cells = (&cells).into();
                restarted_owner.evidence = &evidence.evidence;
                lost.assert_node_local_restart_refused(&restarted_owner, 81)
                    .await?;
            }
            lost.assert_foreign_generation_rejected(&owner, &h.pool, 82)
                .await?;
            lost.assert_unsent_sequence_rejected(&owner, 83).await?;
            let result = if case == Case::CancelRefusalLostAck {
                let effects = durable_effects(h).await?;
                let refusal = lost.assert_refusal_does_not_resume(&owner, &h.pool, 84).await;
                assert_eq!(durable_effects(h).await?, effects);
                refusal
            } else {
                let replay = lost.replay_code(&owner, code, cancelled, 84).await;
                eprintln!("Market cancel successor replay={replay:?}");
                replay
            };
            assert_eq!(super::market_fixtures::snapshot(h).await?, before);
            assert_eq!(operations().await?, committed);
            lost.assert_receipt_code(&h.pool, code, cancelled).await?;
            assert_return(h, cancelled, 200, 3).await?;
            assert_return(h, expired, 201, 4).await?;
            assert_eq!(live_stock(h).await?, (2, 2));
            return result;
        }
        assert_buy_cancel(h, &owner, &mut seller, sell).await?;
        assert_eq!(market_reserved(h, id(41)).await?, baseline + 1);
        let lost = LostMarket::execute(&owner, &h.pool, seller, cancel, 74).await?;
        lost.assert_receipt_code(&h.pool, 1, cancelled).await?;
        assert_eq!(market_events(h).await?, [1, 1, 1, 3, 3, 4]);
        assert_eq!(
            market_reserved(h, id(41)).await?,
            baseline,
            "sell cancel returns to the reservation baseline"
        );
        assert_eq!(item_audit(&h.pool).await?, audit);
        eprintln!(
            "Market expiry and cancel: one event per settlement, repeated expiry and refused resume leave item audit unchanged"
        );
        assert_return(h, cancelled, 200, 3).await?;
        assert_return(h, cancelled, 200, 3).await?;
        assert_return(h, expired, 201, 4).await?;
        assert_eq!(live_stock(h).await?, (2, 2));
        Ok(())
    }
}

async fn loss_window(
    store: &FreshAdmissionStore,
    session: GameSessionId,
) -> TestResult<(u64, i64)> {
    let loss = store.current_session(session).await?;
    Ok((
        loss.current_control_loss_epoch()
            .ok_or("Market loss epoch")?
            .get(),
        loss.current_original_grace_deadline()
            .ok_or("Market original grace deadline")?,
    ))
}

async fn assert_buy_cancel(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    seller: &mut AdmittedSession,
    sell: MarketRequest,
) -> TestResult {
    const UNITS: u32 = 2;
    let refund = PRICE * i64::from(UNITS);
    let reserved = market_reserved(h, id(41)).await?;
    let (bank, escrow, mut ledger) = buy_gold(h).await?;
    let buy = exchange(
        owner,
        seller,
        MarketRequest {
            action: 5,
            amount: UNITS,
            ..sell
        },
    )
    .await?
    .offer;
    let funded_bank = bank - PLACEMENT_FEE - refund;
    ledger.push((
        "FEE_DEBIT".into(),
        PLACEMENT_FEE,
        bank,
        bank - PLACEMENT_FEE,
    ));
    ledger.push((
        "MARKET_ESCROW".into(),
        refund,
        bank - PLACEMENT_FEE,
        funded_bank,
    ));
    assert_eq!(
        buy_gold(h).await?,
        (funded_bank, escrow + refund, ledger.clone()),
        "buy placement funds escrow"
    );
    assert_eq!(
        market_reserved(h, id(41)).await?,
        reserved + i64::from(UNITS),
        "buy placement reserves both units"
    );
    let cancel = MarketRequest {
        action: 7,
        offer: buy,
        ..EMPTY
    };
    let cancelled = exchange(owner, seller, cancel).await;
    assert!(
        cancelled.is_ok(),
        "funded buy cancel must commit: {cancelled:?}"
    );
    assert_eq!(cancelled?.offer, buy);
    ledger.push((
        "MARKET_ESCROW_RETURN".into(),
        refund,
        funded_bank,
        bank - PLACEMENT_FEE,
    ));
    let refunded = (bank - PLACEMENT_FEE, escrow, ledger);
    assert_eq!(
        buy_gold(h).await?,
        refunded,
        "buy cancel refunds escrow exactly once"
    );
    assert_eq!(
        market_reserved(h, id(41)).await?,
        reserved,
        "buy cancel restores the reservation baseline"
    );
    assert_eq!(
        exchange_with_code(owner, seller, cancel, 6).await?.offer,
        buy
    );
    assert_eq!(
        buy_gold(h).await?,
        refunded,
        "repeated buy cancel cannot refund twice"
    );
    assert_eq!(market_reserved(h, id(41)).await?, reserved);
    Ok(())
}

async fn attach(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    account_id: [u8; 16],
) -> TestResult<AdmittedSession> {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let seat = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(seat).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, LOCKER_CELL)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, actor, session).await;
    owner.states.command_ingress.admit(session);
    Ok(AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        item_fence: Some(item_fence_of(current).ok_or("current item fence")?),
        controller: Some(ControllerBinding {
            account_id,
            transport: current.current_transport().ok_or("current transport")?,
        }),
        continuity: SessionContinuity {
            selected_capabilities: SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 18, 37, 63],
            )
            .ok_or("Market and depot capabilities")?,
            ..SessionContinuity::FRESH
        },
        ..deps.admitted
    })
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    request: MarketRequest,
) -> TestResult<MarketReply> {
    exchange_with_code(owner, session, request, 1).await
}

async fn exchange_with_code(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    request: MarketRequest,
    expected_code: u8,
) -> TestResult<MarketReply> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let (ordinal, generation) = (
        session.continuity.next_command_id,
        session.continuity.connection_generation,
    );
    let serve = async {
        let end = serve_admitted(&mut server, *session, owner, IDLE_LIVENESS).await;
        let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
            return Err(format!("Market request {request:?} ended with {end:?}").into());
        };
        *session = current;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let drive = async {
        send(&mut client, generation, ordinal, request).await?;
        let (status, payload) = read_result(&mut client, ordinal, generation).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let reply = decode_reply(&payload).map_err(debug)?;
        assert_eq!(
            (reply.action, reply.code),
            (request.action, expected_code),
            "{reply:?}"
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(reply)
    };
    let (_, reply) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serve, drive)
    })
    .await??;
    Ok(reply)
}

async fn login_after_grace(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    predecessor: AdmittedSession,
    nonce: u8,
    ware: u32,
    inbox_quantity: u32,
    bank_gold: i64,
) -> TestResult {
    let account_id = predecessor
        .controller
        .ok_or("predecessor controller")?
        .account_id;
    let character = predecessor
        .item_fence
        .ok_or("predecessor item fence")?
        .character_id;
    let (fresh, mut server, mut client) = admit_fresh(owner, account_id, character, nonce).await?;
    assert_ne!(fresh.game_session_id, predecessor.game_session_id);
    let serve = async {
        let end = serve_admitted(&mut server, fresh, owner, IDLE_LIVENESS).await;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(
            serve,
            assert_fresh_view(
                &mut client,
                fresh,
                ware,
                inbox_quantity,
                u64::try_from(bank_gold)?
            ),
        )
    })
    .await??;
    eprintln!(
        "Market fresh login after grace: character={character:?} inbox_quantity={inbox_quantity} bank_gold={bank_gold}"
    );
    Ok(())
}

async fn admit_fresh(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    account_id: [u8; 16],
    character: crate::domain::CharacterId,
    nonce: u8,
) -> TestResult<(
    AdmittedSession,
    tokio::io::DuplexStream,
    tokio::io::DuplexStream,
)> {
    let scope_generation = owner
        .runtime
        .lock()
        .await
        .binding()
        .scope_generation()
        .get();
    let token = RecoverySource::fresh_token_for_generation(
        nonce,
        account_id,
        *character.as_bytes(),
        scope_generation,
    )?;
    let capabilities = [
        4,
        6,
        12,
        18,
        37,
        62,
        63,
        148,
        CAPABILITY_DEPOT_SEARCH_V1,
        CAPABILITY_ATELIER_RESOURCES_V1,
    ];
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(character.as_bytes())
            .map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "e2e-market",
        supported_capabilities: &capabilities,
    })
    .map_err(debug)?;
    let successor = GameSessionId::decode(&id(nonce)).map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let fresh = admit_frame(
        &mut server,
        &frame,
        owner,
        &Transport {
            session: Some(successor),
            nonce,
        },
    )
    .await
    .map_err(|end| format!("fresh login for {character:?}: {end:?}"))?;
    for required in [CAPABILITY_ATELIER_RESOURCES_V1, CAPABILITY_DEPOT_SEARCH_V1] {
        assert!(
            fresh.continuity.selected_capabilities.contains(required),
            "fresh admission omitted capability {required}: {:?}",
            fresh.continuity.selected_capabilities.as_slice(),
        );
    }
    assert!(
        matches!(
            fresh.first_entry,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ),
        "fresh entry for {character:?}: {:?}",
        fresh.first_entry,
    );
    assert_eq!(fresh.game_session_id, successor);
    assert_eq!(
        fresh
            .item_fence
            .ok_or("fresh fence")?
            .character_id
            .as_bytes(),
        character.as_bytes()
    );
    assert_eq!(
        decode_wire_envelope(&read_frame(&mut client).await?)
            .map_err(debug)?
            .message_type(),
        MessageType::ServerAccepted
    );
    Ok((fresh, server, client))
}
