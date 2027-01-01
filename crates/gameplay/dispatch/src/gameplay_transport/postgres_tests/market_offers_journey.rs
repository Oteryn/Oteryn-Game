//! E05: two accounts trade a production starter item and read the settlement after relog.
use super::fixture::{Harness, debug, id, join_two};
use super::guild_bank_fixtures::transport::exchange as command;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelId, GameSessionId, GameSessionState, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, SessionContinuity, serve_admitted,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::map::boot::{BootPins, BundleWorld, boot, tests as bundle_fixture};
use crate::map::facts::ItemDefinition;
use crate::world_party_runtime_postgres_cases::{
    FreshPlayerOwners, committed_fresh_player_with_operation,
};
use oteryn_gameplay_items::starter_grant::{StarterGrantOutcome, StartingLoadout};
use oteryn_protocol_oteryn::{
    CommandStatus, depot, depot_search, item_view, logout, market, stash, world_map,
    world_spatial_entities,
};

use std::{num::NonZeroU32, time::Duration};
use tokio::io::AsyncWriteExt;

const BUYER_ACCOUNT: u8 = 40;
const SELLER_ACCOUNT: u8 = 63;
mod contract {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/src/qualification/client_phases/e05_market_evidence.rs"
    ));
}
use contract::{AMOUNT, PRICE, ROPE, offer_id};

struct Capture(Option<std::path::PathBuf>);

impl Capture {
    fn save(&self, name: &str, bytes: &[u8]) -> TestResult {
        if let Some(root) = &self.0 {
            std::fs::write(root.join(format!("e05-{name}.bin")), bytes)?;
        }
        Ok(())
    }
}
const LOCKER_SIDE: MovementLocalPosition = MovementLocalPosition {
    x: 7,
    y: 0,
    floor: 7,
};
const SELLER_SIDE: MovementLocalPosition = MovementLocalPosition {
    y: 1,
    ..LOCKER_SIDE
};

#[test]
fn market_offers_and_history_survive_buyer_relog_on_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "market_offers_journey", false, false)
            .await?;
        let version: String = sqlx::query_scalar("SHOW server_version")
            .fetch_one(&h.pool)
            .await?;
        eprintln!("E05 PostgreSQL case started version={version}");
        let result = journey(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn journey(h: &Harness) -> TestResult {
    let buyer_request = prepare_current_session(h).await?;
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let (seller_current, seller_operation) = committed_fresh_player_with_operation(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        SELLER_ACCOUNT,
        70,
        now,
    )
    .await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let world = locker_world(world_id, channel, native)?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
        world_id,
        1,
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (LOCKER_SIDE.x, LOCKER_SIDE.y, LOCKER_SIDE.floor),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
    )?;

    let (consumer, clock, premium, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(
            BUYER_ACCOUNT,
        ));
    h.root
        .latch_premium_activation(
            &premium.activation_id,
            premium.switch_over_us,
            premium.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let coordinator =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(premium),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.premium_coordinator = Some(&coordinator);
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let buyer_session = deps.admitted.game_session_id;
    let mut buyer = attach(&deps, &owner, h, buyer_session, Some(LOCKER_SIDE)).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &buyer.item_fence.ok_or("buyer item fence")?,
            native.source_digest(),
            buyer_request.operation(),
        )
        .await
        .map_err(debug)?;
    let seller_session = seller_current.commit().game_session_id();
    assert_ne!(buyer_session, seller_session);
    let mut seller = attach(&deps, &owner, h, seller_session, Some(SELLER_SIDE)).await?;
    assert_eq!(
        buyer.controller.ok_or("buyer controller")?.account_id,
        id(BUYER_ACCOUNT)
    );
    assert_eq!(
        seller.controller.ok_or("seller controller")?.account_id,
        id(SELLER_ACCOUNT)
    );
    let seller_fence = seller.item_fence.ok_or("seller item fence")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &seller_fence,
            native.source_digest(),
            &seller_operation,
        )
        .await
        .map_err(debug)?;

    // The first-entry starter owner grants the rope from its source loadout.
    let build = h
        .root
        .read_character_build_state(&authority, seller_fence.character_id)
        .await
        .map_err(debug)?;
    let index = native.item_index().ok_or("item index")?;
    let loadout = StartingLoadout::resolve(build.vocation(), |client_id| {
        let key = format!("oteryn:item.tibia.i{client_id}");
        let revision = index.revision(&key)?;
        crate::gameplay_transport::item_look::typed_definition(
            index,
            index.definition_ref("Item", &key, revision)?,
        )
    })
    .ok_or("seller's starter loadout")?;
    assert!(matches!(
        h.root
            .grant_starting_loadout(
                &authority,
                &h.node,
                &seller_fence,
                &NativeItemWeights(native),
                &loadout
            )
            .await
            .map_err(debug)?,
        StarterGrantOutcome::Minted(_)
    ));
    let rope = format!("oteryn:item.tibia.i{ROPE}");
    let revision = index.revision(&rope).ok_or("rope definition revision")?;
    let definition = index
        .definition_ref("Item", &rope, revision)
        .ok_or("rope definition")?;
    let items: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(e.item_instance_id) FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id = encode($1, 'hex')::uuid AND i.definition_production_key = $2 LIMIT 2",
    )
    .bind(seller_fence.character_id.as_bytes().as_slice())
    .bind(&rope)
    .fetch_all(&h.pool)
    .await?;
    let [item] = items.as_slice() else {
        return Err("expected exactly one granted starter rope".into());
    };
    let item: [u8; 16] = item.as_slice().try_into()?;

    let capture = Capture(std::env::var_os("OTERYN_E05_PG_CAPTURE_DIR").map(Into::into));
    let wares: Vec<_> = native
        .market_references()
        .into_iter()
        .take(32)
        .map(std::num::NonZeroU32::get)
        .collect();
    let advertised = *wares.first().ok_or("server Market catalogue is empty")?;
    let reply = market_command(&capture, "wares", &owner, &mut buyer, query(1)).await?;
    assert_eq!(
        reply
            .rows
            .iter()
            .map(|row| row.definition)
            .collect::<Vec<_>>(),
        wares
    );
    let first_book = market_command(
        &capture,
        "empty-book",
        &owner,
        &mut buyer,
        market::MarketRequest {
            definition: advertised,
            ..query(2)
        },
    )
    .await?;
    assert!(
        first_book.rows.is_empty(),
        "the fresh database starts with an empty book"
    );
    eprintln!("E05 wares and advertised book read through dispatch");

    let browse = depot::DepotIntent {
        town: None,
        box_number: 1,
        page: 0,
        action: depot::DepotAction::Browse,
    };
    let opened = depot_page(&owner, &mut seller, browse).await?;
    assert!(opened.entries.is_empty());
    let town = opened.town.ok_or("locker town")?;
    let deposit = deposit_rope(
        &owner,
        &mut seller,
        definition,
        depot::DepotIntent {
            town: Some(town),
            ..browse
        },
    )
    .await?;
    assert_eq!(deposit.outcome, depot::DepotOutcome::Moved);
    let stocked = depot_page(&owner, &mut seller, browse).await?;
    assert_eq!(stocked.entries.len(), 1);
    assert_eq!(
        (stocked.entries[0].definition, stocked.entries[0].count),
        (definition.get(), 1)
    );

    owner.admit_premium(id(BUYER_ACCOUNT), buyer_session);
    owner
        .admit_promotion(buyer_session, buyer.item_fence)
        .await
        .map_err(debug)?;
    super::item_forge_fusion_fixtures::fixture::seed_bank(h).await?;
    let buyer_before = bank(h, BUYER_ACCOUNT).await?;
    let seller_before = bank(h, SELLER_ACCOUNT).await?;
    let fee = i64::try_from(
        oteryn_gameplay_economy::market::placement_fee(AMOUNT, PRICE).map_err(debug)?,
    )?;
    let price = i64::try_from(PRICE)?;
    let create = market::MarketRequest {
        definition: definition.get(),
        amount: AMOUNT,
        price: PRICE,
        ..query(5)
    };

    let cancel_command = buyer.continuity.next_command_id;
    let cancelled = offer_id(buyer_session.as_bytes(), cancel_command);
    assert_eq!(
        market_command(&capture, "create", &owner, &mut buyer, create)
            .await?
            .offer,
        cancelled
    );
    assert_ne!(cancelled, [0; 16]);
    assert_eq!(
        market_command(&capture, "own", &owner, &mut buyer, query(3))
            .await?
            .rows,
        [offer_row(cancelled, definition.get(), 1)]
    );
    let cancellation = market_command(
        &capture,
        "cancel",
        &owner,
        &mut buyer,
        market::MarketRequest {
            offer: cancelled,
            ..query(7)
        },
    )
    .await?;
    assert_eq!(cancellation.offer, cancelled);
    assert!(
        market_command(&capture, "own-after", &owner, &mut buyer, query(3))
            .await?
            .rows
            .is_empty()
    );
    assert_eq!(
        market_command(&capture, "history", &owner, &mut buyer, query(4))
            .await?
            .rows,
        [offer_row(cancelled, definition.get(), 2)]
    );
    assert_eq!(bank(h, BUYER_ACCOUNT).await?, buyer_before - fee);

    assert_inbox(&capture, "inbox-before", &owner, &mut buyer, 0).await?;
    let settle_command = buyer.continuity.next_command_id;
    let offer = offer_id(buyer_session.as_bytes(), settle_command);
    assert_eq!(
        market_command(&capture, "create-settle", &owner, &mut buyer, create)
            .await?
            .offer,
        offer
    );
    assert_ne!(offer, [0; 16]);
    assert_ne!(offer, cancelled);
    let book = market::MarketRequest {
        definition: definition.get(),
        ..query(2)
    };
    assert_eq!(
        market_command(&capture, "book-live", &owner, &mut seller, book)
            .await?
            .rows,
        [offer_row(offer, definition.get(), 1)]
    );
    use oteryn_protocol_oteryn::market_details as details;
    let public = exchange(
        &owner,
        &mut seller,
        market::COMMAND_TYPE_MARKET,
        market::encode_presented_request(book).map_err(debug)?,
    )
    .await?;
    let public = market::decode_reply(&public).map_err(debug)?;
    let listing = public.rows.first().ok_or("missing live offer")?;
    assert_eq!(listing.offer, offer);
    assert!(listing.expires_at_us.is_some());
    assert!(listing.holder_name.is_some());
    assert_eq!(listing.occurred_at_us, None);
    let stock_query = details::encode_query(&details::Query::Catalogue {
        filter: details::Filter {
            depot_only: true,
            ..Default::default()
        },
        page: 0,
    })
    .map_err(|error| format!("seller stock query: {error:?}"))?;
    let stock = exchange(
        &owner,
        &mut seller,
        details::COMMAND_TYPE_MARKET_DETAILS,
        stock_query,
    )
    .await?;
    capture.save("seller-stock", &stock)?;
    let accepted = market_command(
        &capture,
        "accept",
        &owner,
        &mut seller,
        market::MarketRequest {
            offer,
            amount: AMOUNT,
            ..query(8)
        },
    )
    .await?;
    assert_eq!(accepted.offer, offer);
    assert!(
        market_command(&capture, "book-after", &owner, &mut seller, book)
            .await?
            .rows
            .is_empty()
    );
    assert!(
        market_command(&capture, "own-after-settle", &owner, &mut buyer, query(3))
            .await?
            .rows
            .is_empty()
    );
    let dated = exchange(
        &owner,
        &mut buyer,
        market::COMMAND_TYPE_MARKET,
        market::encode_presented_request(query(4)).map_err(debug)?,
    )
    .await?;
    let dated = market::decode_reply(&dated).map_err(debug)?;
    assert_eq!(dated.rows.len(), 2);
    assert!(dated.rows.iter().all(|row| row.occurred_at_us.is_some()
        && row.expires_at_us.is_none()
        && row.holder_name.is_none()));
    let settled = offer_row(offer, definition.get(), 2);
    let buyer_history = [settled.clone(), offer_row(cancelled, definition.get(), 2)];
    assert_eq!(
        market_command(&capture, "history-settled", &owner, &mut buyer, query(4))
            .await?
            .rows,
        buyer_history
    );
    assert_eq!(
        market_command(&capture, "seller-history", &owner, &mut seller, query(4))
            .await?
            .rows,
        [market::MarketRow { side: 2, ..settled }]
    );
    assert!(
        depot_page(&owner, &mut seller, browse)
            .await?
            .entries
            .is_empty()
    );
    assert_inbox(&capture, "inbox-settled", &owner, &mut buyer, AMOUNT).await?;
    eprintln!(
        "E05 cancellation, cross-account settlement and both histories read through dispatch"
    );

    let reply = exchange(
        &owner,
        &mut buyer,
        logout::COMMAND_TYPE_LOGOUT_INTENT,
        logout::encode_logout_intent(),
    )
    .await?;
    assert_eq!(
        logout::decode_logout_result(&reply).map_err(debug)?,
        logout::LogoutResult::Accepted
    );
    capture.save("logout", &reply)?;
    assert_eq!(
        store.current_session(buyer_session).await?.session_state(),
        GameSessionState::Terminal
    );

    let successor = super::full_world_support::relogin(h).await?;
    assert_ne!(buyer_session, successor);
    let mut buyer = attach(&deps, &owner, h, successor, None).await?;
    assert_eq!(
        market_command(&capture, "history-relog", &owner, &mut buyer, query(4))
            .await?
            .rows,
        buyer_history
    );
    assert_inbox(&capture, "inbox-relog", &owner, &mut buyer, AMOUNT).await?;
    let received: Vec<(Vec<u8>, i64)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.quantity
         FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id)
         WHERE l.character_id = encode($1, 'hex')::uuid AND i.definition_production_key = $2 AND i.lifecycle = 1 LIMIT 2",
    )
    .bind(buyer.item_fence.ok_or("successor item fence")?.character_id.as_bytes().as_slice())
    .bind(&rope)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        received,
        [(item.to_vec(), 1)],
        "the same starter rope remains in the buyer's Inbox"
    );
    assert_eq!(
        bank(h, BUYER_ACCOUNT).await?,
        buyer_before - 2 * fee - price
    );
    assert_eq!(bank(h, SELLER_ACCOUNT).await?, seller_before + price);
    if let Some(root) = &capture.0 {
        std::fs::write(
            root.join("e05-oracle.json"),
            serde_json::to_vec(&serde_json::json!({
                "wares": wares, "definition": definition.get(), "buyer_session": buyer_session.as_bytes(),
                "successor_session": successor.as_bytes(), "cancel_command": cancel_command, "settle_command": settle_command,
            }))?,
        )?;
    }
    eprintln!(
        "E05 PostgreSQL case completed: fresh buyer session sees history, exact Inbox custody and gold deltas"
    );
    Ok(())
}

fn locker_world(
    world: WorldId,
    channel: ChannelId,
    native: &NativeGameplayState,
) -> TestResult<BundleWorld> {
    let index = native.item_index().ok_or("item index")?;
    let backpack = "oteryn:item.tibia.i2854";
    let gold = "oteryn:item.tibia.i3031";
    let oid = |key| -> TestResult<u32> {
        Ok(index
            .definition_ref("Item", key, index.revision(key).ok_or("revision")?)
            .ok_or("map item")?
            .get()
            - 1)
    };
    let (bytes, mut pins) =
        bundle_fixture::bundle_with_item_ids((backpack, oid(backpack)?), (gold, oid(gold)?));
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let sector = bundle.sectors.first_mut().ok_or("map sector")?;
    sector
        .tiles
        .iter_mut()
        .find(|tile| tile.x == 6)
        .ok_or("locker tile")?
        .items
        .get_mut(1)
        .ok_or("locker placement")?
        .attrs
        .depot = Some(0);
    let mut beside = sector
        .tiles
        .iter()
        .find(|tile| tile.x == 7)
        .ok_or("buyer tile")?
        .clone();
    beside.items.truncate(1);
    beside.y = u16::try_from(SELLER_SIDE.y)?;
    sector.tiles.push(beside);
    sector.tiles.sort_by_key(|tile| (tile.y, tile.x));
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    boot(
        &bytes,
        &BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            Some(ItemDefinition {
                reference: index.definition_ref("Item", key, index.revision(key)?)?,
                solid: Some(key == backpack),
                blocks_projectile: false,
                pickupable: key == gold,
                door: false,
            })
        },
    )
    .map_err(debug)
}

async fn attach(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    session: GameSessionId,
    placement: Option<MovementLocalPosition>,
) -> TestResult<AdmittedSession> {
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await?;
    assert_eq!(current.session_state(), GameSessionState::Active);
    let account: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(account_id) FROM game_durability_reconnect_sessions
         WHERE game_session_id = encode($1, 'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let item_fence = item_fence_of(current).ok_or("current item fence")?;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    let position = if placement.is_some() {
        AdmissionPosition::FirstLogin
    } else {
        let saved = owner
            .read_admission_position(fence)
            .await
            .map_err(|()| "admission position")?;
        assert!(matches!(saved, AdmissionPosition::Stored(_)), "{saved:?}");
        saved
    };
    let actor = {
        let mut runtime = deps.runtime.lock().await;
        let actor = if session == deps.admitted.game_session_id {
            deps.actor
        } else {
            let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
            runtime.commit_fresh_session(reserved).map_err(debug)?
        };
        if let Some(at) = placement {
            runtime
                .initialize_pinned_test_position(actor, at)
                .map_err(debug)?;
        } else {
            owner
                .initialize_admitted_position(&mut runtime, actor, session, &position)
                .await
                .map_err(debug)?;
        }
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        actor
    };
    let supported = [
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        logout::CAPABILITY_LOGOUT_V1,
        depot::CAPABILITY_DEPOT_V1,
        stash::CAPABILITY_STASH_V1,
        market::CAPABILITY_MARKET_V1,
        depot_search::CAPABILITY_DEPOT_SEARCH_V1,
    ];
    let selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &supported)
            .ok_or("market/depot/logout capability selection")?;
    assert_eq!(selected_capabilities.as_slice(), supported.as_slice());
    let mut admitted = AdmittedSession {
        game_session_id: session,
        first_entry: FirstEntryOutcome::Positioned,
        runtime_actor: Some(actor),
        item_fence: Some(item_fence),
        controller: Some(ControllerBinding {
            account_id: account.as_slice().try_into()?,
            transport: current.current_transport().ok_or("current transport")?,
        }),
        continuity: SessionContinuity {
            selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..deps.admitted
    };
    owner.admit_progression_session(&mut admitted).await;
    assert!(
        owner.progression_binding(session).is_some(),
        "admitted progression"
    );
    assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
    let facts =
        match load_character_cast_facts(owner.root, owner.character, item_fence.character_id).await
        {
            CastFactsLoad::Ready { facts, .. } | CastFactsLoad::NoVocation { facts, .. } => facts,
            CastFactsLoad::Unavailable => return Err("character's admitted cast facts".into()),
        };
    let monk = owner
        .load_monk_state(item_fence.character_id)
        .await
        .ok_or("durable monk state")?;
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(&runtime, actor, session, facts, monk, owner.owner_now())
                .is_some()
        );
    }
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, session).await?;
    assert!(owner.track_restored(session, actor, &position, fence));
    Ok(admitted)
}

fn query(action: u8) -> market::MarketRequest {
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

fn offer_row(offer: [u8; 16], definition: u32, state: u8) -> market::MarketRow {
    market::MarketRow {
        offer,
        definition,
        side: 1,
        amount: AMOUNT,
        price: PRICE,
        state,
        expires_at_us: None,
        occurred_at_us: None,
        holder_name: None,
        anonymous: false,
    }
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    kind: u32,
    payload: Vec<u8>,
) -> TestResult<Vec<u8>> {
    let id = session.continuity.next_command_id;
    let (status, reply) = command(owner, session, id, kind, &payload).await?;
    assert_eq!(
        status,
        CommandStatus::Accepted,
        "command {id}/{kind}: {reply:?}"
    );
    Ok(reply)
}

async fn market_command(
    capture: &Capture,
    step: &str,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    request: market::MarketRequest,
) -> TestResult<market::MarketReply> {
    let bytes = exchange(
        owner,
        session,
        market::COMMAND_TYPE_MARKET,
        market::encode_request(request).map_err(debug)?,
    )
    .await?;
    let reply = market::decode_reply(&bytes).map_err(debug)?;
    assert_eq!(
        (reply.code, reply.action),
        (1, request.action),
        "{request:?}: {reply:?}"
    );
    capture.save(step, &bytes)?;
    Ok(reply)
}

// Item handles belong to the current wire snapshot. Read the seller's rope
// handle and deposit it on that same connection.
async fn deposit_rope(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    seller: &mut AdmittedSession,
    definition: NonZeroU32,
    browse: depot::DepotIntent,
) -> TestResult<depot::DepotReply> {
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_command_result, decode_snapshot_chunk,
        decode_wire_envelope, encode_client_command,
    };

    let admitted = *seller;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let mut handle = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                    for domain in domains {
                        if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let inventory = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            handle = inventory
                                .entries
                                .iter()
                                .find(|item| item.item_definition_ref == definition)
                                .map(|item| item.handle);
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let payload = depot::encode_depot_intent(depot::DepotIntent {
            action: depot::DepotAction::Deposit(
                handle.ok_or("starter rope in seller's wire inventory")?,
            ),
            ..browse
        })
        .map_err(debug)?;
        let id = admitted.continuity.next_command_id;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: id,
                command_type: depot::COMMAND_TYPE_DEPOT_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(
                    (reply.command_id, reply.status),
                    (id, CommandStatus::Accepted)
                );
                let reply = depot::decode_depot_reply(reply.payload).map_err(debug)?;
                client.shutdown().await?;
                return Ok(reply);
            }
        }
    };
    let (end, reply): (_, TestResult<_>) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serving, driving)).await?;
    let reply = reply?;
    let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
        return Err(format!("seller deposit connection ended: {end:?}").into());
    };
    *seller = current;
    Ok(reply)
}

async fn depot_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    request: depot::DepotIntent,
) -> TestResult<depot::DepotReply> {
    let bytes = exchange(
        owner,
        session,
        depot::COMMAND_TYPE_DEPOT_INTENT,
        depot::encode_depot_intent(request).map_err(debug)?,
    )
    .await?;
    let reply = depot::decode_depot_reply(&bytes).map_err(debug)?;
    assert_eq!(reply.outcome, depot::DepotOutcome::Opened, "{request:?}");
    Ok(reply)
}

async fn assert_inbox(
    capture: &Capture,
    step: &str,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    buyer: &mut AdmittedSession,
    amount: u32,
) -> TestResult {
    let bytes = exchange(
        owner,
        buyer,
        depot_search::COMMAND_TYPE_DEPOT_SEARCH,
        depot_search::encode_request(depot_search::Request::Search { client_id: ROPE })
            .map_err(debug)?,
    )
    .await?;
    let reply = depot_search::decode_reply(&bytes).map_err(debug)?;
    assert_eq!(reply.retrieved, 0);
    if amount == 0 {
        assert_eq!(reply.outcome, depot_search::Outcome::NotFound);
        assert!(reply.results.is_empty());
    } else {
        assert_eq!(reply.outcome, depot_search::Outcome::Found);
        assert_eq!(
            reply.results,
            [depot_search::SearchResult {
                client_id: ROPE,
                depot: 0,
                stash: 0,
                inbox: amount,
                locations: Vec::new(),
                locations_truncated: false,
                tiers: vec![depot_search::TierCount {
                    tier: 0,
                    count: amount
                }],
            }]
        );
    }
    capture.save(step, &bytes)
}

async fn bank(h: &Harness, account: u8) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT balance FROM game_account_bank_balances
         WHERE account_id = encode($1, 'hex')::uuid AND world_id = encode($2, 'hex')::uuid",
    )
    .bind(id(account).as_slice())
    .bind(id(42).as_slice())
    .fetch_optional(&h.pool)
    .await?
    .unwrap_or(0))
}
