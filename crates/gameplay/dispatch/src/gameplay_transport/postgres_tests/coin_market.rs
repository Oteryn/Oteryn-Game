//! T125: real command envelope, PostgreSQL gold, contract-exact Platform test producer.
use super::fixture::{Harness,debug,id,run};
use super::{Dependencies,TestResult,prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1,MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome,FreshAdmissionAuthority};
use crate::map::boot::{BootPins,boot,tests as bundle_fixture};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::coin_market::{self as wire,Request};
use serde_json::Value;
use super::coin_platform_fixtures as peer;
fn uuid(v:&[u8;16])->String{let h=v.iter().map(|b|format!("{b:02x}")).collect::<String>();format!("{}-{}-{}-{}-{}",&h[..8],&h[8..12],&h[12..16],&h[16..20],&h[20..])}
async fn call(owner:&crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,session:&mut crate::gameplay_transport::connection::AdmittedSession,id:u64,r:Request)->TestResult<Value>{
 let bytes=wire::encode(&r).map_err(debug)?;let (status,result)=super::cyclopedia_fixtures::support::exchange(owner,session,id,wire::COMMAND,&bytes).await?;
 assert_eq!(status,oteryn_protocol_oteryn::CommandStatus::Accepted);Ok(serde_json::from_str(&wire::decode_reply(&result).map_err(debug)?)?)
}
#[test]fn coin_market_postgres_real_wire_reserve_partial_fill_replay_restart_and_gold_conservation()->TestResult{
 if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none(){return Ok(());}
 std::thread::Builder::new().stack_size(256<<20).spawn(||scenario(Scenario::Market).map_err(|e|e.to_string()))?.join().map_err(|_|"coin scenario panicked")??;Ok(())
}
#[test]
fn coin_market_postgres_recovers_each_settlement_commit_boundary() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("coin-market-commit-boundaries", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "coin_market_commit", true, false)
                    .await?;
            let result = settlement_commit_boundaries(&harness).await;
            harness.cleanup().await?;
            result
        })
    })
}

async fn settlement_commit_boundaries(h: &Harness) -> TestResult {
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::guild_chat_fixture as chars;
    use crate::gameplay_transport::{coin_market::reconcile_coin_market, item_fence_of};

    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let seed_fence = super::fixture::fence(1)?.item_fence();
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(seed_fence.game_session_id)
        .await?;
    let fence = item_fence_of(current).ok_or("current seller fence")?;
    let world = fence.runtime_scope.world_id();
    let seller_account = id(40);
    let buyer_account = chars::sid(90, 2);
    let buyer_character = chars::sid(90, 1);
    chars::historical_character(
        &h.pool,
        90,
        crate::domain::CharacterId::from_bytes(buyer_character).map_err(debug)?,
        buyer_account,
        id(42),
        "Coin Buyer",
    )
    .await?;
    let buyer_fence = chars::historical_session(&h.pool, 90, seed_fence).await?;
    seed_gold(
        h,
        [
            (seller_account, id(41), 200, 10_000),
            (buyer_account, buyer_character, 220, 10_000),
        ],
    )
    .await?;
    let mut platform = peer::State::default();
    for account in [seller_account, buyer_account] {
        platform.wallets.insert(
            uuid(&account),
            peer::Wallet {
                transferable: 100,
                ..peer::Wallet::default()
            },
        );
    }
    let shared = std::sync::Arc::new(std::sync::Mutex::new(platform));
    let seller = h.root.coin_owner(&authority, &h.node, world, Some(fence))?;
    let worker = || h.root.coin_owner(&authority, &h.node, world, None);
    let offer = id(101);
    assert_eq!(
        seller
            .prepare(Request {
                action: 3,
                amount: 30,
                price: 100,
                operation: offer,
                ..Default::default()
            })
            .await
            .map_err(|error| format!("prepare seller reserve: {error}"))?["pending"],
        true
    );
    assert!(reconcile_coin_market(&worker()?, &mut peer::client(&shared)).await);

    let operation = uuid(&id(102));
    let take = Request {
        action: 5,
        amount: 10,
        offer,
        operation: id(102),
        ..Default::default()
    };
    let buyer = h
        .root
        .coin_owner(&authority, &h.node, world, Some(buyer_fence))?;
    assert_eq!(
        buyer
            .prepare(take.clone())
            .await
            .map_err(|error| format!("prepare buyer settlement: {error}"))?["pending"],
        true
    );
    // Game committed escrow, then stopped before sending the Platform request.
    assert_eq!(
        coin_settlement_cut(h, &operation).await?,
        (0, 1_000, 1_000, 0)
    );
    assert_eq!(bank(h, buyer_account).await?, 9_000);
    assert_eq!(shared.lock().map_err(|_| "coin peer")?.mutations, 1);
    assert_eq!(buyer.prepare(take.clone()).await?["pending"], true);
    let pending = worker()?.pending().await?.ok_or("pending settlement")?;
    assert_eq!(pending.operation, operation);

    // Platform committed and returned proof. Drop it as if Game stopped before finish.
    assert!(
        peer::client(&shared)
            .receipt(&pending.request)
            .await?
            .is_ok()
    );
    assert_eq!(
        coin_settlement_cut(h, &operation).await?,
        (0, 1_000, 1_000, 0)
    );
    assert_eq!(bank(h, seller_account).await?, 9_925);
    assert_eq!(shared.lock().map_err(|_| "coin peer")?.mutations, 2);

    retry_now(h, id(102)).await?;
    assert!(reconcile_coin_market(&worker()?, &mut peer::client(&shared)).await);
    assert_eq!(coin_settlement_cut(h, &operation).await?, (1, 0, 0, 1));
    assert_eq!(bank(h, seller_account).await?, 10_925);

    // Lose the Game finish acknowledgement and retry both the command and the proof.
    assert_eq!(buyer.prepare(take).await?["pending"], false);
    let proof = peer::client(&shared)
        .receipt(&pending.request)
        .await?
        .map_err(|code| format!("Platform refused replay: {code}"))?;
    worker()?.finish(operation.clone(), proof).await?;
    assert!(worker()?.pending().await?.is_none());
    assert_eq!(coin_settlement_cut(h, &operation).await?, (1, 0, 0, 1));
    assert_eq!(
        (
            bank(h, seller_account).await?,
            bank(h, buyer_account).await?
        ),
        (10_925, 9_000)
    );
    assert_eq!(shared.lock().map_err(|_| "coin peer")?.mutations, 2);
    eprintln!(
        "POSTGRES_CASE_COMPLETED coin_market_postgres_recovers_each_settlement_commit_boundary"
    );
    Ok(())
}

async fn coin_settlement_cut(h: &Harness, operation: &str) -> TestResult<(i16, i64, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT phase, held_gold,
            (SELECT coalesce(sum(escrow_delta),0)::bigint FROM game_coin_gold_events e
             WHERE e.operation_id=o.operation_id),
            (SELECT count(*) FROM game_coin_receipts r WHERE r.operation_id=o.operation_id)
         FROM game_coin_operations o WHERE o.operation_id=$1::uuid",
    )
    .bind(operation)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn coin_market_sell_offer_fee_uses_2026_10_cap() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario(Scenario::CappedFee).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "coin fee scenario panicked")??;
    Ok(())
}

#[test]
fn coin_market_refused_take_releases_maker_offer_and_cancel_refunds() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("coin-refused-take", || {
        scenario(Scenario::RefusedTake)
    })
}

#[test]
fn coin_market_five_refused_takes_do_not_starve_valid_operation() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("coin-refused-queue", || {
        scenario(Scenario::RefusedQueue)
    })
}

#[test]
fn coin_market_late_reservation_after_refused_retry_settles_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("LateReserve", || {
        scenario(Scenario::LateReserve)
    })
}

#[test]
fn coin_market_refused_sell_returns_held_fee_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("RefusedSell", || {
        scenario(Scenario::RefusedSell)
    })
}

#[test]
fn coin_market_settlement_progresses_behind_seven_retrying_reservations() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("SettlementQueue", || {
        scenario(Scenario::SettlementQueue)
    })
}

#[test]
fn coin_market_definitive_reservation_refusals_allow_maker_cancel() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("FinalRefusals", || {
        scenario(Scenario::FinalRefusals)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Market,
    Gift,
    CappedFee,
    RefusedTake,
    RefusedQueue,
    FinalRefusals,
    SettlementQueue,
    RefusedSell,
    LateReserve,
}

fn scenario(case: Scenario)->TestResult{run(async |admin|{
 let harness=Harness::create_with_admission_seed(admin,"coin_market",true,false).await?;super::reset();prepare_current_session(&harness).await?;
 let seal=harness.recovery.seal_current().map_err(debug)?;let authority=harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated_pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let backpack_definition = crate::gameplay_transport::item_look::typed_definition(
            index,
            index
                .definition_ref("Item", "oteryn:item.tibia.i2854", "definition-r1")
                .ok_or("backpack ref")?,
        )
        .ok_or("backpack definition")?;
        let coin_definition = crate::gameplay_transport::item_look::typed_definition(
            index,
            index
                .definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1")
                .ok_or("coin ref")?,
        )
        .ok_or("coin definition")?;

        let box_id = index
            .definition_ref(
                "Item",
                &backpack_definition.production_key,
                &backpack_definition.revision_ref,
            )
            .ok_or("box id")?
            .get()
            - 1;
        let coin_id = index
            .definition_ref(
                "Item",
                &coin_definition.production_key,
                &coin_definition.revision_ref,
            )
            .ok_or("coin id")?
            .get()
            - 1;
        let (bytes, mut bundle_pins) = bundle_fixture::bundle_with_item_ids(
            (&backpack_definition.production_key, box_id),
            (&coin_definition.production_key, coin_id),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let locker = bundle
            .sectors
            .iter_mut()
            .flat_map(|s| &mut s.tiles)
            .find(|t| t.x == 6)
            .ok_or("locker tile")?;
        locker.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        bundle_pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &bundle_pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: bundle_pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                Some(ItemDefinition {
                    reference: index.definition_ref("Item", key, "definition-r1")?,
                    solid: Some(key == backpack_definition.production_key),
                    blocks_projectile: false,
                    pickupable: key == coin_definition.production_key,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated_pin.frame_binding().digest(),
            world.map_revision_digest(),
            (7, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        scenario_body(&harness,&authority,&mut owner,&deps,case).await?;
        drop(owner);drop(authority);drop(seal);harness.cleanup().await
    })}
async fn scenario_body(h:&Harness,authority:&crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,owner:&mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,deps:&Dependencies,case:Scenario)->TestResult{
 use crate::durability::guild_chat_fixture as chars;

 use crate::gameplay_transport::coin_market::reconcile_coin_market;
 let buyer_account=chars::sid(90,2);let buyer_character=chars::sid(90,1);
 chars::historical_character(&h.pool,90,crate::domain::CharacterId::from_bytes(buyer_character).map_err(debug)?,buyer_account,id(42),"Coin Buyer").await?;
 let peer_fence=chars::historical_session(&h.pool,90,super::fixture::fence(1)?.item_fence()).await?;
 let seller_gold = if case == Scenario::CappedFee { 3_000_000 } else { 10_000 };
 seed_gold(h,[(id(40),id(41),200,seller_gold),(buyer_account,buyer_character,220,10_000)]).await?;
 let shared=std::sync::Arc::new(std::sync::Mutex::new(peer::State::default()));
 for a in [uuid(&id(40)),uuid(&buyer_account)]{shared.lock().map_err(|_|"coin peer")?.wallets.insert(a,peer::Wallet{transferable:100,non_transferable:5,reserved:0});}
 owner.coins=Some(std::sync::Arc::new(tokio::sync::Mutex::new(peer::client(&shared))));
 deps.initialize(owner).await;
 let mut admitted=deps.admitted;
 // Gifts run under STORE_V1, which is offered only with a Store peer.
 if case == Scenario::Gift { owner.store = Some(super::store_fixtures::platform(admitted.world_id.as_bytes())); }
 let current=crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone()).current_session_at(admitted.game_session_id).await?.0;
 admitted.item_fence=crate::gameplay_transport::item_fence_of(current);admitted.first_entry=FirstEntryOutcome::Positioned;
 admitted.continuity.selected_capabilities=crate::gameplay_transport::capabilities::SelectedCapabilities::select(owner.offered_capabilities(),&[4,6,18,37,63,154]).ok_or("coin capabilities")?;
 assert!(admitted.continuity.selected_capabilities.contains(wire::CAPABILITY));
 assert_eq!(case == Scenario::Gift, admitted.continuity.selected_capabilities.contains(oteryn_protocol_oteryn::coin_transfer::CAPABILITY));
 if case == Scenario::CappedFee {
     return check_capped_fee(h, owner, &mut admitted).await;
 }
 let fence=admitted.item_fence.ok_or("coin fence")?;let world=admitted.world_id;
 let buyer=h.root.coin_owner(authority,&h.node,world,Some(peer_fence))?;
 let worker=h.root.coin_owner(authority,&h.node,world,None)?;
 let mut worker_client=peer::client(&shared);
 if matches!(case, Scenario::RefusedTake | Scenario::RefusedQueue | Scenario::LateReserve | Scenario::RefusedSell | Scenario::SettlementQueue | Scenario::FinalRefusals) {
     let maker = h.root.coin_owner(authority, &h.node, world, Some(fence))?;
     let wallet = uuid(&buyer_account);
     shared.lock().map_err(|_| "coin peer")?.wallets.get_mut(&wallet).ok_or("taker")?.transferable = 0;
     return refused_takes(h, &maker, &buyer, &worker, &shared, &wallet, case).await;
 }
 let b=call(owner,&mut admitted,1,Request{action:9,..Default::default()}).await?;
 assert_eq!((b["transferable"].as_str(),b["non_transferable"].as_str()),(Some("100"),Some("5")));
 let initial_supply=game_gold_supply(h).await?;
 let sell=Request{action:3,amount:30,price:100,operation:id(101),..Default::default()};
 let placed=call(owner,&mut admitted,2,sell.clone()).await?;assert_eq!(placed["pending"],false);assert_eq!(placed["receipt"]["receipt"]["kind"],"reserve");
 assert_eq!(bank(h,id(40)).await?,9925);
 assert_eq!(game_gold_supply(h).await?,initial_supply-75);
 let replay=call(owner,&mut admitted,3,sell).await?;assert_eq!(replay["operation"],uuid(&id(101)));assert_eq!(bank(h,id(40)).await?,9925);
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.mutations,1);
 let book=call(owner,&mut admitted,4,Request::default()).await?;assert_eq!(book["offers"][0]["remaining"],30);
 let history=call(owner,&mut admitted,5,Request{action:7,..Default::default()}).await?;assert_eq!(history["history"][0]["kind"],"reserve");assert!(history.to_string().find("account_id").is_none());
 let detail=call(owner,&mut admitted,6,Request{action:8,offer:id(101),..Default::default()}).await?;assert_eq!(detail["pending"],false);assert!(detail.to_string().find("account_id").is_none());
 let take=Request{action:5,amount:10,offer:id(101),operation:id(102),..Default::default()};
 assert_eq!(buyer.prepare(take.clone()).await?["pending"],true);assert_eq!(bank(h,buyer_account).await?,9000);
 assert_eq!(game_gold_supply(h).await?,initial_supply-75,"pending settlement stays in supply");
 shared.lock().map_err(|_|"coin peer")?.dropped_ack=true;
 assert!(reconcile_coin_market(&worker,&mut worker_client).await);
 assert_eq!(bank(h,id(40)).await?,9925,"lost Platform acknowledgement cannot pay seller yet");
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.wallets.get(&uuid(&buyer_account)).ok_or("buyer")?.transferable,110);
 // Restart the client/worker and retry the same durable intent after its retry deadline.
 sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp()").execute(&h.pool).await?;
 let mut restarted=peer::client(&shared);let restarted_owner=h.root.coin_owner(authority,&h.node,world,None)?;
 assert!(reconcile_coin_market(&restarted_owner,&mut restarted).await);
 assert_eq!((bank(h,id(40)).await?,bank(h,buyer_account).await?),(10925,9000));
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.mutations,2);
 let buyer_detail=buyer.detail(uuid(&id(102))).await?;assert!(buyer_detail["receipt"]["receipt"].get("transferable_after").is_none(),"counterparties cannot inspect the seller wallet");
 assert_eq!(buyer.prepare(take).await?["pending"],false);assert_eq!(bank(h,buyer_account).await?,9000);
 let own_take=call(owner,&mut admitted,7,Request{action:5,amount:1,offer:id(101),operation:id(103),..Default::default()}).await?;assert_eq!(own_take["result"],"rejected");
 let stale=h.root.coin_owner(authority,&h.node,world,Some(crate::durability::item_transfer::CurrentCharacterItemFence{character_lease_generation:fence.character_lease_generation+1,..fence}))?;
 assert!(stale.prepare(Request{action:4,amount:1,price:1,operation:id(104),..Default::default()}).await.is_err());
 let cancel=call(owner,&mut admitted,8,Request{action:6,offer:id(101),operation:id(105),..Default::default()}).await?;assert_eq!(cancel["pending"],false);assert_eq!(cancel["receipt"]["receipt"]["amount"],"20");
 assert_eq!(bank(h,id(40)).await?,10925,"opening fee is not refunded");
 let buy=call(owner,&mut admitted,9,Request{action:4,amount:25,price:90,operation:id(106),..Default::default()}).await?;assert_eq!(buy["pending"],false);assert_eq!(bank(h,id(40)).await?,8619);
 assert_eq!(game_gold_supply(h).await?,initial_supply-75-56,"buy offer escrow stays in supply");
 let accepted=buyer.prepare(Request{action:5,amount:5,offer:id(106),operation:id(107),..Default::default()}).await?;assert_eq!(accepted["pending"],true);
 assert!(reconcile_coin_market(&worker,&mut restarted).await);assert!(reconcile_coin_market(&worker,&mut restarted).await);
 assert_eq!(bank(h,buyer_account).await?,9450);
 let cancel_buy=call(owner,&mut admitted,10,Request{action:6,offer:id(106),operation:id(108),..Default::default()}).await?;assert_eq!(cancel_buy["pending"],false);assert_eq!(bank(h,id(40)).await?,10419);
 let sell=call(owner,&mut admitted,11,Request{action:3,amount:10,price:100,operation:id(109),..Default::default()}).await?;assert_eq!(sell["pending"],false);
 buyer.prepare(Request{action:4,amount:10,price:120,operation:id(110),..Default::default()}).await?;
 assert!(reconcile_coin_market(&worker,&mut restarted).await);
 assert_eq!((bank(h,id(40)).await?,bank(h,buyer_account).await?),(11394,8420),"maker price and buyer price improvement");
 let expired=call(owner,&mut admitted,12,Request{action:4,amount:1,price:1,operation:id(111),..Default::default()}).await?;assert_eq!(expired["pending"],false);
 sqlx::query("UPDATE game_coin_market_offers SET expires_at=clock_timestamp()-interval '1 second' WHERE offer_id=$1::uuid").bind(uuid(&id(111))).execute(&h.pool).await?;
 assert!(reconcile_coin_market(&worker,&mut restarted).await);assert_eq!(bank(h,id(40)).await?,11374);
 {
  let mut state=shared.lock().map_err(|_|"coin peer")?;let wallet=state.wallets.get_mut(&uuid(&id(40))).ok_or("seller wallet")?;wallet.transferable=0;wallet.non_transferable=100;
 }
 let refused=call(owner,&mut admitted,13,Request{action:3,amount:25,price:100,operation:id(112),..Default::default()}).await?;
 assert_eq!(refused["pending"],false);assert_eq!(refused["error"],"insufficient_transferable");assert_eq!(bank(h,id(40)).await?,11374,"terminal refusal returns the opening fee");
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.wallets.get(&uuid(&id(40))).ok_or("wallet")?.non_transferable,100);
 let state:i16=sqlx::query_scalar("SELECT state FROM game_coin_market_offers WHERE offer_id=$1::uuid").bind(uuid(&id(112))).fetch_one(&h.pool).await?;assert_eq!(state,3,"a refused offer never opens");
 assert_eq!(attempts(h,id(112)).await?,(1,1),"the refusal answered the first send");
 // Retry, replay of the same key and a repeated refusal release nothing twice.
 shared.lock().map_err(|_|"coin peer")?.wallets.get_mut(&uuid(&id(40))).ok_or("wallet")?.transferable=25;
 sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp()").execute(&h.pool).await?;
 assert!(reconcile_coin_market(&worker,&mut restarted).await);assert!(reconcile_coin_market(&worker,&mut restarted).await);
 let replayed=call(owner,&mut admitted,14,Request{action:3,amount:25,price:100,operation:id(112),..Default::default()}).await?;
 assert_eq!((replayed["pending"].as_bool(),replayed["error"].as_str()),(Some(false),Some("insufficient_transferable")));
 // A closed refusal is never claimed again: the replayed refusal stays unsent.
 shared.lock().map_err(|_|"coin peer")?.refuse_next=Some("insufficient_transferable");
 retry_now(h,id(112)).await?;assert!(reconcile_coin_market(&worker,&mut restarted).await);
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.refuse_next.take(),Some("insufficient_transferable"),"a closed refusal is never sent again");
 assert_eq!(bank(h,id(40)).await?,11374,"the refused fee is released exactly once");
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.wallets.get(&uuid(&id(40))).ok_or("wallet")?.reserved,0);
 // An ambiguous reply keeps the hold; a delayed reserve cannot open an already expired offer.
 shared.lock().map_err(|_|"coin peer")?.dropped_ack=true;
 let ambiguous=call(owner,&mut admitted,15,Request{action:3,amount:25,price:100,operation:id(113),..Default::default()}).await?;
 assert_eq!((ambiguous["pending"].as_bool(),ambiguous["error"].as_str()),(Some(true),Some("unavailable")));
 for code in ["unavailable","idempotency_conflict"]{
  retry_now(h,id(113)).await?;let p=worker.pending().await?.ok_or("ambiguous reserve")?;assert_eq!(p.operation,uuid(&id(113)));
  worker.failure(p,code.into()).await?;
 }
 assert_eq!(bank(h,id(40)).await?,11312,"an ambiguous reply keeps the fee held");
 assert_eq!(game_gold_supply(h).await?,initial_supply-206,"pending opening fee stays in supply");
 sqlx::query("UPDATE game_coin_market_offers SET expires_at=clock_timestamp()-interval '1 second' WHERE offer_id=$1::uuid").bind(uuid(&id(113))).execute(&h.pool).await?;
 sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp()").execute(&h.pool).await?;
 assert!(reconcile_coin_market(&worker,&mut restarted).await);assert!(reconcile_coin_market(&worker,&mut restarted).await);
 assert_eq!(bank(h,id(40)).await?,11374);
 // An offer that opened and then expired forfeits its fee.
 let opened=call(owner,&mut admitted,16,Request{action:3,amount:25,price:100,operation:id(114),..Default::default()}).await?;assert_eq!(opened["pending"],false);
 sqlx::query("UPDATE game_coin_market_offers SET expires_at=clock_timestamp()-interval '1 second' WHERE offer_id=$1::uuid").bind(uuid(&id(114))).execute(&h.pool).await?;
 assert!(reconcile_coin_market(&worker,&mut restarted).await);assert!(reconcile_coin_market(&worker,&mut restarted).await);
 let state:i16=sqlx::query_scalar("SELECT state FROM game_coin_market_offers WHERE offer_id=$1::uuid").bind(uuid(&id(114))).fetch_one(&h.pool).await?;assert_eq!(state,3);
 assert_eq!(bank(h,id(40)).await?,11312,"an expired open offer forfeits its fee");
 let conflict=call(owner,&mut admitted,17,Request{action:3,amount:31,price:100,operation:id(101),..Default::default()}).await?;assert_eq!(conflict["result"],"idempotency_conflict");
 // Lost ack, then the retry is refused: Platform may hold the first send, so the fee stays held.
 {
  let mut state=shared.lock().map_err(|_|"coin peer")?;state.wallets.get_mut(&uuid(&id(40))).ok_or("seller wallet")?.transferable=100;state.dropped_ack=true;
 }
 let lost=call(owner,&mut admitted,18,Request{action:3,amount:25,price:100,operation:id(115),..Default::default()}).await?;
 assert_eq!((lost["pending"].as_bool(),lost["error"].as_str()),(Some(true),Some("unavailable")));
 shared.lock().map_err(|_|"coin peer")?.refuse_next=Some("insufficient_transferable");
 retry_now(h,id(115)).await?;assert!(reconcile_coin_market(&worker,&mut restarted).await);
 assert_eq!(attempts(h,id(115)).await?,(0,2));assert_eq!(bank(h,id(40)).await?,11250,"a refused retry after a lost ack keeps the fee held");
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.wallets.get(&uuid(&id(40))).ok_or("wallet")?.reserved,25,"the first send reserved the coins");
 settle_expired(h,&worker,&mut restarted,id(115)).await?;assert_eq!(bank(h,id(40)).await?,11312);
 // A crash after the attempt commit and before any reply: the restarted retry is refused and keeps the hold.
 let seller=h.root.coin_owner(authority,&h.node,world,Some(fence))?;
 assert_eq!(seller.prepare(Request{action:3,amount:25,price:100,operation:id(116),..Default::default()}).await?["pending"],true);
 let claimed=worker.pending().await?.ok_or("crashed reserve")?;assert_eq!(claimed.operation,uuid(&id(116)));drop(claimed);drop(seller);
 let mut after_crash=peer::client(&shared);let after_crash_owner=h.root.coin_owner(authority,&h.node,world,None)?;
 shared.lock().map_err(|_|"coin peer")?.refuse_next=Some("insufficient_transferable");
 retry_now(h,id(116)).await?;assert!(reconcile_coin_market(&after_crash_owner,&mut after_crash).await);
 assert_eq!(attempts(h,id(116)).await?,(0,2));assert_eq!(bank(h,id(40)).await?,11250,"a refusal after an unanswered attempt keeps the fee held");
 settle_expired(h,&after_crash_owner,&mut after_crash,id(116)).await?;assert_eq!(bank(h,id(40)).await?,11312);
 assert_eq!(shared.lock().map_err(|_|"coin peer")?.wallets.get(&uuid(&id(40))).ok_or("wallet")?.reserved,0);
 let sum:i64=sqlx::query_scalar("SELECT coalesce(sum(bank_delta+escrow_delta+burn),0)::bigint FROM game_coin_gold_events").fetch_one(&h.pool).await?;assert_eq!(sum,0);
 let fee:i64=sqlx::query_scalar("SELECT sum(burn)::bigint FROM game_coin_gold_events").fetch_one(&h.pool).await?;assert_eq!(fee,268);
 assert_eq!(bank(h,id(40)).await?+bank(h,buyer_account).await?,20000-fee);
 assert_eq!(game_gold_supply(h).await?,initial_supply-fee);
 assert_coin_market_ledger(h, fee).await?;
 if case == Scenario::Gift { gifts::exercise(h,authority,owner,&mut admitted).await?; }
 Ok(())
}
async fn refused_takes(
    h: &Harness,
    maker: &crate::durability::coin_market::CoinOwner,
    taker: &crate::durability::coin_market::CoinOwner,
    worker: &crate::durability::coin_market::CoinOwner,
    shared: &peer::Shared,
    wallet: &str,
    case: Scenario,
) -> TestResult {
    use crate::gameplay_transport::coin_market::reconcile_coin_market;
    use serde_json::json;

    let mut client = peer::client(shared);
    if case == Scenario::FinalRefusals {
        shared.lock().map_err(|_| "coin peer")?.wallets.remove(wallet);
        for (n, code) in [
            "unknown_account",
            "account_inactive",
            "transfer_blocked",
            "idempotency_conflict",
            "invalid",
        ].into_iter().enumerate() {
            let n = u8::try_from(n)?;
            let offer = id(101 + n);
            let take = Request {
                action: 5,
                operation: id(111 + n),
                offer,
                amount: 1,
                ..Default::default()
            };
            let buy = Request {
                action: 4,
                operation: offer,
                amount: 1,
                price: 100,
                ..Default::default()
            };
            assert_eq!(maker.prepare(buy).await?["pending"], false);
            assert_eq!(taker.prepare(take.clone()).await?["pending"], true);
            if code == "unknown_account" {
                // The producer sees no Platform wallet for this session's account.
                assert!(reconcile_coin_market(worker, &mut client).await);
            } else {
                let pending = worker.pending().await?.ok_or("pending reservation")?;
                assert_eq!(pending.operation, uuid(&take.operation));
                worker.failure(pending, code.into()).await?;
            }
            let refused = taker.detail(uuid(&take.operation)).await?;
            assert_eq!(refused["error"], code);
            assert_eq!(refused["pending"], false, "{code}");
            assert_eq!(refused["receipt"], Value::Null);
            assert_eq!(taker.prepare(take).await?["pending"], false);
            let cancel = Request {
                action: 6,
                operation: id(121 + n),
                offer,
                ..Default::default()
            };
            assert_eq!(maker.prepare(cancel).await?["result"], "ok");
            assert_eq!(bank(h, id(40)).await?, 10_000 - 20 * (i64::from(n) + 1));
        }
        assert_eq!(shared.lock().map_err(|_| "coin peer")?.mutations, 0);
        return Ok(());
    }
    if case == Scenario::SettlementQueue {
        let sell = |n| Request {
            action: 3,
            amount: 4,
            price: 100,
            operation: id(n),
            ..Default::default()
        };
        // Open a real SELL first, then queue seven older retryable reservations
        // from the other (empty) wallet ahead of its buyer-funded settlement.
        assert_eq!(maker.prepare(sell(120)).await?["pending"], true);
        assert!(reconcile_coin_market(worker, &mut client).await);
        assert_eq!(maker.detail(uuid(&id(120))).await?["pending"], false);
        for n in 121..128 {
            assert_eq!(taker.prepare(sell(n)).await?["pending"], true);
            shared.lock().map_err(|_| "coin peer")?.unavailable.insert(uuid(&id(n)));
        }
        let take = Request {
            action: 5,
            operation: id(128),
            offer: id(120),
            amount: 1,
            ..Default::default()
        };
        assert_eq!(taker.prepare(take.clone()).await?["pending"], true);
        for _ in 0..8 {
            assert!(reconcile_coin_market(worker, &mut client).await);
            // Advance the worker clock one second relative to every scheduled job.
            sqlx::query("UPDATE game_coin_operations SET next_attempt=next_attempt-interval '1 second' WHERE phase=0")
                .execute(&h.pool).await?;
        }
        let settled = taker.detail(uuid(&id(128))).await?;
        assert_eq!(settled["pending"], false);
        assert_eq!(settled["receipt"]["receipt"]["kind"], "settlement");
        assert_eq!(taker.prepare(take).await?["pending"], false);
        let retries: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_coin_operations WHERE phase=0 AND kind='reserve' AND last_error='unavailable'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(retries, 7);
        assert_eq!(bank(h, id(40)).await?, 10_080);
        assert_eq!(bank(h, crate::durability::guild_chat_fixture::sid(90, 2)).await?, 9_760);
        let state = shared.lock().map_err(|_| "coin peer")?;
        assert_eq!(state.wallets[wallet].transferable, 1);
        assert_eq!(state.wallets[&uuid(&id(40))].reserved, 3);
        assert_eq!(state.mutations, 2);
        return Ok(());
    }
    if case == Scenario::RefusedSell {
        let sell = Request {
            action: 3,
            operation: id(121),
            amount: 25,
            price: 100,
            ..Default::default()
        };
        let account = crate::durability::guild_chat_fixture::sid(90, 2);
        let supply = game_gold_supply(h).await?;
        assert_eq!(taker.prepare(sell.clone()).await?["pending"], true);
        assert_eq!(bank(h, account).await?, 9_938);
        // A decoded 503 answers its attempt; the later final refusal still returns the fee.
        shared.lock().map_err(|_| "coin peer")?.unavailable.insert(uuid(&id(121)));
        let busy = worker.pending().await?.ok_or("sell reservation")?;
        let code = client.receipt(&busy.request).await?.err().ok_or("expected 503")?;
        assert_eq!(code, "unavailable");
        worker.failure(busy, code).await?;
        shared.lock().map_err(|_| "coin peer")?.unavailable.clear();
        sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE operation_id=$1::uuid")
            .bind(uuid(&id(121))).execute(&h.pool).await?;
        // The scheduling COMMIT succeeds without an answer: that attempt never goes to
        // Platform, so it cannot keep the later final refusal from returning the fee. The
        // first COMMIT is the read that asks whether an operation is due.
        let (lost, reached) =
            crate::durability::with_single_stalled_commit_response(1, worker.pending()).await;
        assert!(reached && lost.is_err(), "{lost:?}");
        h.root.await_ready().await?;
        let open: i32 = sqlx::query_scalar(
            "SELECT cardinality(reservation_attempts) FROM game_coin_operations WHERE operation_id=$1::uuid",
        ).bind(uuid(&id(121))).fetch_one(&h.pool).await?;
        assert_eq!(open, 1, "the unanswered schedule was committed");
        retry_now(h, id(121)).await?;
        let pending = worker.pending().await?.ok_or("sell reservation")?;
        let code = client.receipt(&pending.request).await?.err().ok_or("expected refusal")?;
        assert_eq!(code, "insufficient_transferable");
        worker.failure(pending.clone(), code.clone()).await?;
        worker.failure(pending, code).await?;
        assert_eq!(taker.prepare(sell).await?["pending"], false);
        assert_eq!(bank(h, account).await?, 10_000);
        assert_eq!(game_gold_supply(h).await?, supply);
        let closed: (i16, i64, i64, String) = sqlx::query_as(
            "SELECT s.state, s.remaining, o.held_gold, o.last_error
             FROM game_coin_market_offers s JOIN game_coin_operations o ON s.offer_id=o.sell_offer
             WHERE o.operation_id=$1::uuid",
        ).bind(uuid(&id(121))).fetch_one(&h.pool).await?;
        assert_eq!(closed, (3, 0, 0, "insufficient_transferable".into()));
        let ledger: (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*), sum(bank_delta)::bigint, sum(burn)::bigint
             FROM game_coin_gold_events WHERE operation_id=$1::uuid",
        ).bind(uuid(&id(121))).fetch_one(&h.pool).await?;
        assert_eq!(ledger, (2, 0, 0));
        return Ok(());
    }
    let count = if case == Scenario::RefusedQueue { 5 } else { 1 };
    for n in 0..count {
        let offer = id(101 + n);
        let buy = maker
            .prepare(Request {
                action: 4,
                operation: offer,
                amount: 4,
                price: 100,
                ..Default::default()
            })
            .await?;
        assert_eq!(buy["result"], "ok");
        assert_eq!(buy["pending"], false);
        let take = taker
            .prepare(Request {
                action: 5,
                operation: id(111 + n),
                offer,
                amount: 1,
                ..Default::default()
            })
            .await?;
        assert_eq!(take["result"], "ok");
        assert_eq!(take["pending"], true);
    }
    if case == Scenario::LateReserve {
        // A has claimed the operation but has not yet reached Platform.
        let first = worker.pending().await?.ok_or("first claim")?;
        assert_eq!(first.operation, uuid(&id(111)));
        sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE operation_id=$1::uuid")
            .bind(&first.operation).execute(&h.pool).await?;
        // B retries the same reservation against an empty wallet.
        assert!(reconcile_coin_market(worker, &mut client).await);
        let retry = taker.detail(first.operation.clone()).await?;
        assert_eq!(retry["error"], "insufficient_transferable");
        // A reaches Platform after a top-up. The original proof must still settle.
        shared.lock().map_err(|_| "coin peer")?.wallets.get_mut(wallet)
            .ok_or("taker")?.transferable = 1;
        let mut original = peer::client(shared);
        let proof = original.receipt(&first.request).await??;
        worker.finish(first.operation.clone(), proof).await?;
        let replay = original.receipt(&first.request).await??;
        worker.finish(first.operation.clone(), replay).await?;
        assert!(reconcile_coin_market(worker, &mut client).await);
        let settlement: Vec<(String, i16)> = sqlx::query_as(
            "SELECT kind,phase FROM game_coin_operations WHERE parent=$1::uuid",
        ).bind(&first.operation).fetch_all(&h.pool).await?;
        assert_eq!(settlement, vec![("settle".into(), 1)]);
        assert_eq!(retry["pending"], true);
        assert_eq!(taker.detail(first.operation).await?["pending"], false);
        assert_eq!(bank(h, crate::durability::guild_chat_fixture::sid(90, 2)).await?, 10_100);
        let state = shared.lock().map_err(|_| "coin peer")?;
        assert_eq!(state.wallets[wallet].reserved, 0);
        assert_eq!(state.wallets[&uuid(&id(40))].transferable, 101);
        assert_eq!(state.mutations, 2);
        return Ok(());
    }
    if case == Scenario::RefusedQueue {
        let good_id = id(121);
        let sell = maker
            .prepare(Request {
                action: 3,
                operation: good_id,
                amount: 4,
                price: 100,
                ..Default::default()
            })
            .await?;
        assert_eq!(sell["pending"], true);
        for _ in 0..=count {
            assert!(reconcile_coin_market(worker, &mut client).await);
            // Advance failed rows to their next scheduled attempt without wall-clock sleeps.
            sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE phase=0 AND last_error<>''")
                .execute(&h.pool).await?;
        }
        let good = maker.detail(uuid(&good_id)).await?;
        assert_eq!(good["pending"], false, "the valid reserve reaches Platform");
        assert_eq!(good["receipt"]["receipt"]["kind"], "reserve");
        for n in 0..count {
            let refused = taker.detail(uuid(&id(111 + n))).await?;
            assert_eq!(
                (refused["pending"].clone(), refused["error"].clone()),
                (json!(false), json!("insufficient_transferable"))
            );
        }
        assert_eq!(bank(h, id(40)).await?, 7_880);
        assert_eq!(shared.lock().map_err(|_| "coin peer")?.mutations, 1);
        return Ok(());
    }

    // A decoded 503 first: the final refusal must still release the maker offer.
    shared.lock().map_err(|_| "coin peer")?.unavailable.insert(uuid(&id(111)));
    assert!(reconcile_coin_market(worker, &mut client).await);
    assert_eq!(taker.detail(uuid(&id(111))).await?["error"], "unavailable");
    shared.lock().map_err(|_| "coin peer")?.unavailable.clear();
    sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE operation_id=$1::uuid")
        .bind(uuid(&id(111))).execute(&h.pool).await?;
    for _ in 0..2 {
        assert!(reconcile_coin_market(worker, &mut client).await);
    }
    let refused = taker.detail(uuid(&id(111))).await?;
    assert_eq!(refused["pending"], false, "insufficient coins is terminal");
    assert_eq!(refused["error"], "insufficient_transferable");
    assert_eq!(refused["receipt"], Value::Null);
    let replay = taker
        .prepare(Request {
            action: 5,
            operation: id(111),
            offer: id(101),
            amount: 1,
            ..Default::default()
        })
        .await?;
    assert_eq!(replay["pending"], false);
    assert_eq!(taker.detail(uuid(&id(111))).await?, refused);
    let denied = taker
        .prepare(Request {
            action: 6,
            operation: id(112),
            offer: id(101),
            ..Default::default()
        })
        .await?;
    assert_eq!(denied["result"], "rejected");
    shared
        .lock()
        .map_err(|_| "coin peer")?
        .wallets
        .get_mut(wallet)
        .ok_or("taker")?
        .transferable = 1;
    let take = taker
        .prepare(Request {
            action: 5,
            operation: id(113),
            offer: id(101),
            amount: 1,
            ..Default::default()
        })
        .await?;
    assert_eq!(
        take["result"], "ok",
        "the same maker offer is tradable again"
    );
    for _ in 0..2 {
        assert!(reconcile_coin_market(worker, &mut client).await);
    }
    assert_eq!(taker.detail(uuid(&id(113))).await?["pending"], false);
    let cancel = Request {
        action: 6,
        operation: id(114),
        offer: id(101),
        ..Default::default()
    };
    assert_eq!(maker.prepare(cancel.clone()).await?["pending"], false);
    assert_eq!(bank(h, id(40)).await?, 9_880);
    assert_eq!(
        bank(h, crate::durability::guild_chat_fixture::sid(90, 2)).await?,
        10_100
    );
    assert_eq!(maker.prepare(cancel).await?["pending"], false);
    assert_eq!(bank(h, id(40)).await?, 9_880);
    Ok(())
}

async fn check_capped_fee(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    let operation = id(101);
    let before = bank(h, id(40)).await?;
    let placed = call(
        owner,
        admitted,
        1,
        Request {
            action: 3,
            amount: 40,
            price: 2_500_001,
            operation,
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(placed["result"], "ok");
    assert_eq!(placed["pending"], false);

    let fee: i64 =
        sqlx::query_scalar("SELECT fee FROM game_coin_operations WHERE operation_id=$1::uuid")
            .bind(uuid(&operation))
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(fee, 2_500_000);
    assert_eq!(before - bank(h, id(40)).await?, 2_500_000);
    Ok(())
}

async fn attempts(h:&Harness,operation:[u8;16])->TestResult<(i16,i32)>{Ok(sqlx::query_as("SELECT phase,attempts FROM game_coin_operations WHERE operation_id=$1::uuid").bind(uuid(&operation)).fetch_one(&h.pool).await?)}
async fn retry_now(h:&Harness,operation:[u8;16])->TestResult{sqlx::query("UPDATE game_coin_operations SET next_attempt=clock_timestamp() WHERE operation_id=$1::uuid").bind(uuid(&operation)).execute(&h.pool).await?;Ok(())}
/// Expires a held reserve's offer and lets its retry commit: the fee returns before the offer opens.
async fn settle_expired(h:&Harness,worker:&crate::durability::coin_market::CoinOwner,client:&mut crate::native_admission_source::coins::CoinClient,offer:[u8;16])->TestResult{
 sqlx::query("UPDATE game_coin_market_offers SET expires_at=clock_timestamp()-interval '1 second' WHERE offer_id=$1::uuid").bind(uuid(&offer)).execute(&h.pool).await?;
 retry_now(h,offer).await?;
 let reconcile=crate::gameplay_transport::coin_market::reconcile_coin_market;
 assert!(reconcile(worker,client).await);assert!(reconcile(worker,client).await);
 assert_eq!(attempts(h,offer).await?,(1,3),"the delayed reserve commits after its offer expired, then releases");
 Ok(())
}
async fn bank(h:&Harness,account:[u8;16])->TestResult<i64>{Ok(sqlx::query_scalar("SELECT balance FROM game_account_bank_balances WHERE account_id=$1::uuid AND world_id=$2::uuid").bind(uuid(&account)).bind(uuid(&id(42))).fetch_one(&h.pool).await?)}
async fn seed_gold(h:&Harness,accounts:impl IntoIterator<Item=([u8;16],[u8;16],u8,i64)>)->TestResult{
 let mut seed=h.pool.begin().await?;sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *seed).await?;
 for(account,character,tag,amount)in accounts {
 sqlx::query("INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('coin-seed'),encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,1,$11,0,1,sha256('coin-seed'),0,encode($8,'hex')::uuid,encode($9,'hex')::uuid,encode($10,'hex')::uuid)")
 .bind(id(tag).as_slice()).bind(id(tag+1).as_slice()).bind(id(tag+2).as_slice()).bind(character.as_slice()).bind(account.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(id(tag+3).as_slice()).bind(id(tag+4).as_slice()).bind(id(tag+6).as_slice()).bind(amount).execute(&mut *seed).await?;
 sqlx::query("INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,$6,0,$6,encode($5,'hex')::uuid)")
 .bind(id(tag+5).as_slice()).bind(id(tag+1).as_slice()).bind(account.as_slice()).bind(id(42).as_slice()).bind(character.as_slice()).bind(amount).execute(&mut *seed).await?;
 sqlx::query("INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$4,encode($3,'hex')::uuid)").bind(account.as_slice()).bind(id(42).as_slice()).bind(id(tag+5).as_slice()).bind(amount).execute(&mut *seed).await?;
 }
 seed.commit().await?;Ok(())
}

#[path="coin_market/gift.rs"]mod gifts;
#[test]fn coin_transfer_postgres_real_caller_quote_fence_cross_world_lost_ack_and_replay()->TestResult{
 if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none(){return Ok(());}
 std::thread::Builder::new().stack_size(256<<20).spawn(||scenario(Scenario::Gift).map_err(|e|e.to_string()))?.join().map_err(|_|"gift scenario panicked")??;Ok(())
}


async fn game_gold_supply(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(gold),0)::bigint FROM admin_read.analytics_gold_custody WHERE world_id=$1::uuid",
    )
    .bind(uuid(&id(42)))
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_coin_market_ledger(h: &Harness, fee: i64) -> TestResult {
    let totals: (i64,i64,i64,i64) = sqlx::query_as(
        "SELECT coalesce(sum(total_gold_units) FILTER (WHERE direction='SINK'),0)::bigint,
                count(*) FILTER (WHERE direction='TRANSFER_OUT' AND movement_kind='BANK_TO_ESCROW'),
                count(*) FILTER (WHERE direction='TRANSFER_IN' AND movement_kind='ESCROW_TO_BANK'),
                count(*) FILTER (WHERE movement_kind='VALUE' AND direction IN ('TRANSFER_OUT','TRANSFER_IN'))
         FROM game_gold_movements WHERE source='MARKET'",
    ).fetch_one(&h.pool).await?;
    // Three buy placements, seven sell reservations, one take, seven returns (cancel,
    // expiry, price improvement, refused fee, three reserve refunds), and three two-sided fills.
    assert_eq!(totals, (fee, 11, 7, 6));
    Ok(())
}
