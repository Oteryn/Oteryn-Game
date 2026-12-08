use super::{
    Dependencies, FreshAdmissionStore, TestResult,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    e2e_mkt_rows::{
        PRICE, WARE, assert_return, custody, live_stock, offer_for_item, seed_gold, seed_stock,
    },
    e2e_mkt_wire::{LostMarket, read_result, send},
    fixture::{Harness, debug, id, run},
    full_world_support::{BACKPACK, GOLD, LOCKER_CELL},
    house_transfer_fixtures::{RecoverySource, prepare_owned_session},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, NodeId, WorldId};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    item_fence_of,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::{
    boot::{BootPins, boot, tests::bundle_with_item_ids},
    facts::ItemDefinition,
    overlay::TilePos,
};
use oteryn_protocol_oteryn::{
    CommandStatus,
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

#[test]
fn e2e_mkt_cancel_and_expiry_return_escrow_once() -> TestResult {
    run_case("e2e_mkt_cancel_and_expiry_return_escrow_once", false)
}

/// A cancel of an already-closed offer commits refusal code 6. After a lost
/// commit acknowledgement, resume replays that refusal byte for byte and
/// applies no second Market effect.
#[test]
fn e2e_mkt_cancel_refusal_lost_ack_replays_code_6() -> TestResult {
    run_case("e2e_mkt_cancel_refusal_lost_ack_replays_code_6", true)
}

fn run_case(name: &'static str, refusal: bool) -> TestResult {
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
                tokio::time::timeout(Duration::from_secs(120), scenario(admin, name, refusal))
                    .await?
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

async fn scenario(admin: String, name: &str, refusal: bool) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
    let result = exercise(&h, refusal).await;
    h.cleanup().await?;
    result
}

async fn exercise(h: &Harness, refusal: bool) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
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
    seed_stock(h, 2).await?;
    let cancelled = exchange(&owner, &mut seller, sell).await?.offer;
    let expired = exchange(&owner, &mut seller, sell).await?.offer;
    assert_ne!(cancelled, expired);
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
    for _ in 0..2 {
        let history = exchange(&owner, &mut seller, MarketRequest { action: 4, ..EMPTY }).await?;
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
        assert_eq!(custody(h, 200).await?, (0, 1, 0, 0));
    }
    let cancel = MarketRequest {
        action: 7,
        offer: cancelled,
        ..EMPTY
    };
    // Refusal case: close the offer first, so the lost cancel commits code 6.
    let code = if refusal {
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
        lost.assert_restart_refused(&restarted_owner, 81).await?;
    }
    lost.assert_foreign_generation_rejected(&owner, &h.pool, 82)
        .await?;
    lost.assert_unsent_sequence_rejected(&owner, 83).await?;
    let replay = lost.replay_code(&owner, code, cancelled, 84).await;
    eprintln!("Market cancel successor replay={replay:?}");
    assert_eq!(super::market_fixtures::snapshot(h).await?, before);
    assert_eq!(operations().await?, committed);
    lost.assert_receipt_code(&h.pool, code, cancelled).await?;
    assert_return(h, cancelled, 200, 3).await?;
    assert_return(h, expired, 201, 4).await?;
    assert_eq!(live_stock(h).await?, (2, 2));
    replay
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
        assert_eq!((reply.action, reply.code), (request.action, 1), "{reply:?}");
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(reply)
    };
    let (_, reply) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serve, drive)
    })
    .await??;
    Ok(reply)
}
