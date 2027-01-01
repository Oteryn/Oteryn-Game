use super::fixture::{Harness, debug, id, run};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::content::channel_content_pin::ChannelContentPin;

use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition};

use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};

use crate::map::boot::{BootPins, boot, tests as bundle_fixture};

use crate::map::facts::ItemDefinition;

use oteryn_protocol_oteryn::market::*;

// Only decode projection rows; production replies have a fixed code prefix.
fn projected_rows(bytes: &[u8]) -> TestResult<Vec<([u8; 16], u64)>> {
    fn varint(bytes: &[u8], at: &mut usize) -> TestResult<u64> {
        let mut value = 0;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at).ok_or("reply varint")?;
            *at += 1;
            value |= u64::from(byte & 127) << shift;
            if byte < 128 {
                return Ok(value);
            }
        }
        Err("reply varint overflow".into())
    }
    let mut at = 0;
    let mut rows = Vec::new();
    while at < bytes.len() {
        let tag = varint(bytes, &mut at)?;
        match tag & 7 {
            0 => {
                varint(bytes, &mut at)?;
            }
            2 => {
                let length = usize::try_from(varint(bytes, &mut at)?)?;
                let field = bytes.get(at..at + length).ok_or("reply field")?;
                at += length;
                if tag >> 3 == 3 {
                    let mut cursor = 0;
                    assert_eq!(varint(field, &mut cursor)?, 10);
                    assert_eq!(varint(field, &mut cursor)?, 16);
                    let offer = field
                        .get(cursor..cursor + 16)
                        .ok_or("row offer")?
                        .try_into()?;
                    cursor += 16;
                    assert_eq!(varint(field, &mut cursor)?, 16);
                    varint(field, &mut cursor)?; // definition
                    assert_eq!(varint(field, &mut cursor)?, 24);
                    rows.push((offer, varint(field, &mut cursor)?));
                }
            }
            _ => return Err("reply wire type".into()),
        }
    }
    Ok(rows)
}

async fn routed_market(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    requests: impl IntoIterator<Item = (u64, MarketRequest)>,
) -> TestResult<Vec<Vec<u8>>> {
    let requests = requests
        .into_iter()
        .map(|(id, request)| Ok((id, encode_request(request).map_err(debug)?)))
        .collect::<TestResult<Vec<_>>>()?;
    routed_market_payloads(owner, admitted, requests).await
}

async fn market_transport(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    input: &[u8],
) -> TestResult<(String, Vec<u8>)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(input).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    let label = format!("{end:?}");
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("market connection ended: {end:?}").into());
    };
    *admitted = next;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    Ok((label, output))
}

async fn routed_market_payloads(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    requests: impl IntoIterator<Item = (u64, Vec<u8>)>,
) -> TestResult<Vec<Vec<u8>>> {
    let mut input = Vec::new();
    for (command_id, payload) in requests {
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: if oteryn_protocol_oteryn::market_details::is_query(&payload) {
                    oteryn_protocol_oteryn::market_details::COMMAND_TYPE_MARKET_DETAILS
                } else {
                    COMMAND_TYPE_MARKET
                },
                payload: &payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(frame.len())?.to_be_bytes());
        input.extend(frame);
    }
    let (_, output) = market_transport(owner, admitted, &input).await?;
    let mut cursor = output.as_slice();
    let mut replies = Vec::new();
    while !cursor.is_empty() {
        let length =
            u32::from_be_bytes(cursor.get(..4).ok_or("frame length")?.try_into()?) as usize;
        let frame = cursor.get(4..4 + length).ok_or("frame")?;
        cursor = &cursor[4 + length..];
        let env = oteryn_protocol_oteryn::decode_wire_envelope(frame).map_err(debug)?;
        if env.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(env.payload()).map_err(debug)?;
            assert_eq!(
                result.status,
                oteryn_protocol_oteryn::CommandStatus::Accepted
            );
            replies.push(result.payload.to_vec());
        }
    }
    Ok(replies)
}

#[derive(Clone, Copy)]
pub(super) enum CatalogueExtension {
    Tier,
    Artwork,
}

#[derive(Clone, Copy)]
enum MarketScenario {
    Standard {
        bounds: bool,
        population: bool,
    },
    Catalogue(CatalogueExtension),
    PersonalExpiry {
        replay: bool,
        three_offers: bool,
    },
    PriceLookup,
    Contention,
    Reproof,
    PersonalExpiries {
        locked: bool,
        count: usize,
        sell_items: usize,
    },
    Memory,
}

pub(super) fn scenario(bounds: bool, population: bool) -> TestResult {
    run_scenario(MarketScenario::Standard { bounds, population })
}

pub(super) fn scenario_with_catalogue_extension(extension: CatalogueExtension) -> TestResult {
    run_scenario(MarketScenario::Catalogue(extension))
}

pub(super) fn scenario_with_personal_expiry(replay: bool, three_offers: bool) -> TestResult {
    run_scenario(MarketScenario::PersonalExpiry {
        replay,
        three_offers,
    })
}

pub(super) fn scenario_with_market_contention() -> TestResult {
    run_scenario(MarketScenario::Contention)
}

pub(super) fn scenario_with_market_reproof() -> TestResult {
    run_scenario(MarketScenario::Reproof)
}

pub(super) fn scenario_with_market_memory() -> TestResult {
    run_scenario(MarketScenario::Memory)
}

pub(super) fn scenario_with_price_lookup() -> TestResult {
    run_scenario(MarketScenario::PriceLookup)
}

pub(super) fn scenario_with_personal_expiries(
    locked: bool,
    count: usize,
    sell_items: usize,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run_scenario(MarketScenario::PersonalExpiries {
                locked,
                count,
                sell_items,
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "market personal expiry scenario panicked")??;
    Ok(())
}

fn run_scenario(scenario: MarketScenario) -> TestResult {
    let (bounds, population) = match scenario {
        MarketScenario::Standard { bounds, population } => (bounds, population),
        _ => (false, false),
    };
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "market_settlement", true, false).await?;
        super::reset();
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        assert_eq!(harness.root.active_world_reset_epoch(world_id).await?, None);

        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;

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
        let reads = matches!(scenario, MarketScenario::Memory)
            .then(|| harness.root.clone().with_test_read_connections(2));
        let mut owner = deps.owner(&harness, &authority);
        if let Some(reads) = &reads {
            owner.root = reads;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        let session = deps.admitted.game_session_id;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let coordinator =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(harness.root.clone()),
            );
        owner.premium_coordinator = Some(&coordinator);
        deps.initialize(&owner).await;
        owner.admit_premium(id(40), session);
        owner.admit_promotion(session, None).await.map_err(debug)?;
        assert!(owner.session_premium_gate(session).await.premium_current());
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(session)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 18, 37, 63],
            )
            .ok_or("selected Market capability")?;
        assert!(admitted.continuity.selected_capabilities.contains(63));
        if matches!(scenario, MarketScenario::Contention) {
            use std::future::{Future, poll_fn};
            use std::task::Poll;

            let holder =
                crate::gameplay_transport::fixture_checkout(harness.root.checkout_ready())?;
            let request = encode_request(MarketRequest {
                action: 3,
                definition: 0,
                offer: [0; 16],
                amount: 0,
                price: 0,
                anonymous: false,
                page: 0,
            })
            .map_err(debug)?;
            {
                let mut pending = std::pin::pin!(owner.market_command(admitted, 1, &request));
                let first = poll_fn(|cx| Poll::Ready(pending.as_mut().poll(cx))).await;
                assert!(
                    first.is_pending(),
                    "initial holder checkout returned prematurely: {first:?}"
                );
                drop(holder);
                let reply = pending.await.ok_or("market command after holder return")?;
                let reply = decode_reply(&reply).map_err(debug)?;
                assert_eq!((reply.action, reply.code), (3, 1));
            }
            eprintln!("market holder contention reached command assertions");
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let MarketScenario::PersonalExpiry {
            replay,
            three_offers,
        } = scenario
        {
            personal_expiry(&harness, &owner, &mut admitted, replay, three_offers).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        // Retained native custody/balance prefixes are fixture setup only. Every
        // mutation under test below executes with all production guards enabled.
        let index = native.item_index().ok_or("item index")?;
        // The orc tooth: a stackable ware by its own Item profile.
        let ware_key = "oteryn:item.tibia.i10196";
        let ware_revision = "definition-r1";
        let policy = native
            .item_policy(ware_key, ware_revision)
            .ok_or("fixture ware policy")?;
        assert!(
            matches!(&policy.record().semantics.trade_restrictions,crate::content::ReferenceItemField::Known(trade) if trade.marketable==crate::content::ReferenceItemField::Known(true))
        );
        assert_eq!(
            policy.record().admission.stack_class,
            crate::content::native_gameplay::NativeItemStackClass::StackCapable
        );
        let reference = index
            .definition_ref("Item", ware_key, ware_revision)
            .ok_or("fixture ware Item reference")?;
        let mut ware = (
            ware_key.to_owned(),
            ware_revision.to_owned(),
            reference.get(),
        );
        if population {
            // The tail of the Keeper belongs to the Crystal Market catalogue and has its own profile.
            let key = "oteryn:item.tibia.i11367";
            let revision = "definition-r1";
            assert!(native.item_policy(key, revision).is_some());
            assert!(native.marketable_definition(key, revision));
            let reference = index
                .definition_ref("Item", key, revision)
                .ok_or("the tail of the Keeper Item reference")?;
            ware = (key.into(), revision.into(), reference.get());
        }
        let (key, revision, reference) = ware;
        let buyer_character = crate::durability::guild_chat_fixture::sid(90, 1);
        let buyer_account = crate::durability::guild_chat_fixture::sid(90, 2);
        crate::durability::guild_chat_fixture::historical_character(
            &harness.pool,
            90,
            crate::domain::CharacterId::from_bytes(buyer_character).map_err(debug)?,
            buyer_account,
            id(42),
            "Buyer",
        )
        .await?;
        let buyer_fence = crate::durability::guild_chat_fixture::historical_session(
            &harness.pool,
            90,
            crate::durability::item_transfer::CurrentCharacterItemFence {
                character_lease_generation: 1,
                ..fence
            },
        )
        .await?;

        let mut seed = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        for (account, character, tag) in [
            (id(40), id(41), 210_u8),
            (buyer_account, buyer_character, 220),
        ] {
            sqlx::query("INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,sha256('seed'),encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,encode($7,'hex')::uuid,1,1,0,1,sha256('seed'),0,encode($8,'hex')::uuid,encode($9,'hex')::uuid,encode($10,'hex')::uuid)")
                .bind(id(tag).as_slice()).bind(id(tag+1).as_slice()).bind(id(tag+2).as_slice()).bind(character.as_slice()).bind(account.as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(id(tag+3).as_slice()).bind(id(tag+4).as_slice()).bind(id(tag+6).as_slice()).execute(&mut *seed).await?;
            sqlx::query("INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,1,9999,10000,encode($5,'hex')::uuid)")
                .bind(id(tag+5).as_slice()).bind(id(tag+1).as_slice()).bind(account.as_slice()).bind(id(42).as_slice()).bind(character.as_slice()).execute(&mut *seed).await?;
            sqlx::query("INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,10000,encode($3,'hex')::uuid)")
                .bind(account.as_slice()).bind(id(42).as_slice()).bind(id(tag+5).as_slice()).execute(&mut *seed).await?;
        }
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,10,1,encode($5,'hex')::uuid)")
            .bind(id(200).as_slice()).bind(id(42).as_slice()).bind(&key).bind(&revision).bind(id(201).as_slice()).execute(&mut *seed).await?;
        sqlx::query(
            "INSERT INTO game_character_depot_box_counters VALUES(encode($1,'hex')::uuid,0,1,2,1)",
        )
        .bind(id(41).as_slice())
        .execute(&mut *seed)
        .await?;
        sqlx::query("INSERT INTO game_item_character_depot_locations(item_instance_id,world_id,character_id,town_id,box_number,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,1,1)")
            .bind(id(200).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).execute(&mut *seed).await?;
        seed.commit().await?;

        let sell = MarketRequest {
            action: 6,
            definition: reference,
            offer: [0; 16],
            amount: 10,
            price: 100,
            anonymous: true,
            page: 0,
        };
        let empty = MarketRequest {
            action: 1,
            definition: 0,
            offer: [0; 16],
            amount: 0,
            price: 0,
            anonymous: false,
            page: 0,
        };
        if matches!(scenario, MarketScenario::Reproof) {
            Box::pin(market_reproof(&harness, &owner, &mut admitted, sell, empty)).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, MarketScenario::Memory) {
            let ware = crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.clone(),
                revision_ref: revision.clone(),
            };
            Box::pin(market_memory(
                &harness,
                &owner,
                admitted,
                buyer_fence,
                sell,
                ware,
            ))
            .await?;
            drop(owner);
            drop(reads);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let MarketScenario::PersonalExpiries {
            locked,
            count,
            sell_items,
        } = scenario
        {
            let count = i32::try_from(count)?;
            let sell_items = i32::try_from(sell_items)?;
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query("INSERT INTO game_market_books VALUES(encode($1,'hex')::uuid,$2)")
                .bind(id(42).as_slice())
                .bind(&key)
                .execute(&mut *retained)
                .await?;
            // Own offers are due at 30 days, with an older competing offer for My History.
            sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
                SELECT game_market_identity(r.character_id,'expiry-'||n),r.world_id,$1,$2,
                       CASE WHEN age=30 AND $7>0 THEN 2 ELSE 1 END,r.account_id,r.character_id,1,
                       CASE WHEN age=30 THEN greatest(1,$7) ELSE 1 END,
                       CASE WHEN age=30 THEN greatest(1,$7) ELSE 1 END,
                       t-age*86400000000,t+(30-age)*86400000000,1,
                       CASE WHEN age=30 AND $7>0 THEN 0 ELSE 1 END,0,
                       CASE WHEN age=30 THEN greatest(1,$7) ELSE 1 END
                FROM (SELECT encode($3,'hex')::uuid AS owner,n,30 AS age FROM generate_series(1,$4) n
                      UNION ALL SELECT encode($5,'hex')::uuid,1,31 WHERE NOT $6) offers
                JOIN game_character_roots r ON r.character_id=offers.owner
                CROSS JOIN (SELECT floor(extract(epoch FROM statement_timestamp())*1000000)::bigint t) clock")
                .bind(&key).bind(&revision).bind(id(41).as_slice()).bind(count)
                .bind(buyer_character.as_slice()).bind(locked).bind(sell_items).execute(&mut *retained).await?;
            if sell_items > 0 {
                sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                    SELECT game_market_identity(offer_id,'item-'||n),world_id,'Item',definition_key,definition_revision,1,1,game_market_identity(offer_id,'mint-'||n)
                    FROM game_market_offers CROSS JOIN generate_series(1,$1) n WHERE side=2")
                    .bind(sell_items).execute(&mut *retained).await?;
                sqlx::query("INSERT INTO game_item_market_escrow_locations(item_instance_id,world_id,offer_id,ordinal)
                    SELECT game_market_identity(offer_id,'item-'||n),world_id,offer_id,n
                    FROM game_market_offers CROSS JOIN generate_series(1,$1) n WHERE side=2")
                    .bind(sell_items).execute(&mut *retained).await?;
            }
            sqlx::query("INSERT INTO game_character_inbox_counters(character_id,market_reserved)
                SELECT character_id,sum(inbox_reservation) FROM game_market_offers GROUP BY character_id
                ON CONFLICT(character_id) DO UPDATE SET market_reserved=EXCLUDED.market_reserved")
                .execute(&mut *retained).await?;
            retained.commit().await?;

            let place = if locked {
                let other_reference = native
                    .market_references()
                    .into_iter()
                    .find(|&candidate| {
                        index
                            .definition_at(candidate)
                            .is_some_and(|(other, _)| other != key)
                    })
                    .ok_or("second market book")?;
                let place = MarketRequest {
                    action: 5,
                    definition: other_reference.get(),
                    amount: 1,
                    price: 1,
                    ..empty
                };
                let mut blocker = harness.pool.begin().await?;
                sqlx::query("SELECT 1 FROM game_market_books FOR UPDATE")
                    .execute(&mut *blocker)
                    .await?;
                let replies = routed_market(&owner, &mut admitted, [(1, place)]).await?;
                assert_eq!(replies.len(), 1);
                assert_eq!(decode_reply(&replies[0]).map_err(debug)?.code, 5);
                let replies = routed_market(
                    &owner,
                    &mut admitted,
                    (0..4).map(|page| {
                        (
                            2 + u64::from(page),
                            MarketRequest {
                                action: 3,
                                page,
                                ..empty
                            },
                        )
                    }),
                )
                .await?;
                blocker.rollback().await?;
                assert_eq!(replies.len(), 4);
                let mut visible = std::collections::BTreeSet::new();
                for reply in replies {
                    let reply = decode_reply(&reply).map_err(debug)?;
                    assert_eq!(
                        (reply.action, reply.code),
                        (3, 15),
                        "locked escrow stays visible as pending"
                    );
                    for row in reply.rows {
                        assert_eq!(row.state, 1);
                        assert!(visible.insert(row.offer));
                    }
                }
                assert_eq!(
                    visible.len(),
                    usize::try_from(count)?,
                    "My Offers must show every offer still occupying a placement slot"
                );
                Some(place)
            } else {
                None
            };
            let action = if locked { 3 } else { 4 };
            let mut saw_pending = false;
            if count <= 3 {
                end_due_offers(&harness, &owner).await?;
            }
            let all_settled = tokio::time::timeout(std::time::Duration::from_secs(90), async {
                loop {
                    // A look ends no offer. The jobs of the World do, whether somebody looks or
                    // not, and a look between two of them shows the part that is done.
                    owner.run_market_jobs().await;
                    let next = admitted.continuity.next_command_id;
                    let started = std::time::Instant::now();
                    let replies = routed_market(
                        &owner,
                        &mut admitted,
                        [(next, MarketRequest { action, ..empty })],
                    )
                    .await?;
                    let elapsed = started.elapsed();
                    assert!(
                        elapsed < std::time::Duration::from_secs(10),
                        "native client frame deadline exceeded: {elapsed:?}"
                    );
                    assert_eq!(replies.len(), 1);
                    let reply = decode_reply(&replies[0]).map_err(debug)?;
                    assert_eq!(reply.action, action);
                    if !saw_pending {
                        eprintln!(
                            "market action {action}: first reply in {elapsed:?} (code {})",
                            reply.code
                        );
                    }
                    let completed: i64 = sqlx::query_scalar(
                        "SELECT count(*) FROM game_market_offers
                        WHERE character_id=encode($1,'hex')::uuid AND state=4",
                    )
                    .bind(id(41).as_slice())
                    .fetch_one(&harness.pool)
                    .await?;
                    let expected = if locked {
                        i64::from(count) - completed
                    } else {
                        completed
                    };
                    assert_eq!(reply.rows.len(), usize::try_from(expected.min(32))?);
                    let amount = u32::try_from(sell_items.max(1))?;
                    assert!(
                        reply
                            .rows
                            .iter()
                            .all(|row| row.state == if locked { 1 } else { 2 }
                                && row.amount == amount)
                    );
                    if reply.code == 1 {
                        assert_eq!(completed, i64::from(count));
                        break;
                    }
                    assert_eq!(reply.code, 15, "partial Market page: {reply:?}");
                    assert!(completed < i64::from(count));
                    saw_pending = true;
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            })
            .await;
            all_settled??;
            if count <= 3 {
                assert!(!saw_pending, "small batches are done before the first read");
            }
            if let Some(place) = place {
                let next = admitted.continuity.next_command_id;
                let replies = routed_market(&owner, &mut admitted, [(next, place)]).await?;
                assert_eq!(replies.len(), 1);
                assert_eq!(decode_reply(&replies[0]).map_err(debug)?.code, 1);
            }
            let settled: i64 = sqlx::query_scalar("SELECT count(*) FROM game_market_offers
                WHERE character_id=encode($1,'hex')::uuid AND state=4 AND escrow_gold=0 AND inbox_reservation=0")
                .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(settled, i64::from(count));
            if sell_items > 0 {
                let custody: (i64, i64, i64) = sqlx::query_as("SELECT
                    (SELECT count(*) FROM game_item_character_inbox_locations WHERE character_id=encode($1,'hex')::uuid),
                    (SELECT count(*) FROM game_item_market_escrow_locations),
                    (SELECT market_reserved FROM game_character_inbox_counters WHERE character_id=encode($1,'hex')::uuid)")
                    .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(
                    custody,
                    (
                        i64::from(count) * i64::from(sell_items),
                        0,
                        i64::from(locked)
                    )
                );
                let transactions: i64 = sqlx::query_scalar(
                    "SELECT count(DISTINCT s.created_xact_id)
                    FROM game_market_settlements s JOIN game_market_offers o USING(offer_id)
                    WHERE o.character_id=encode($1,'hex')::uuid AND s.kind=4",
                )
                .bind(id(41).as_slice())
                .fetch_one(&harness.pool)
                .await?;
                if count > 1 {
                    assert!(
                        transactions > 1,
                        "item-heavy expiry must commit across multiple transactions"
                    );
                }
            }
            eprintln!(
                "market personal expiry command assertions reached for {count} offers, {sell_items} sell items per offer"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if population {
            // Exercise catalogue pagination through the production route as well as browse/list.
            let mut found = false;
            for page in 0..8 {
                let payload = encode_request(MarketRequest { page, ..empty }).map_err(debug)?;
                let reply = owner
                    .market_command(admitted, 900 + u64::from(page), &payload)
                    .await
                    .ok_or("catalogue reply")?;
                let reply = decode_reply(&reply).map_err(debug)?;
                assert_eq!(reply.code, 1);
                found |= reply.rows.iter().any(|row| row.definition == reference);
            }
            assert!(found, "{key} omitted from market catalogue");
            // The Crystal catalogue alone admits the Tibia Coin: it is the last ware no Item profile states.
            let unprofiled = ("oteryn:item.tibia.i22118", "definition-r1");
            assert!(native.item_policy(unprofiled.0, unprofiled.1).is_none());
            assert!(native.marketable_definition(unprofiled.0, unprofiled.1));
            let unprofiled = index
                .definition_ref("Item", unprofiled.0, unprofiled.1)
                .ok_or("unprofiled ware Item reference")?
                .get();
            let earlier = (1..unprofiled)
                .filter_map(|number| index.definition_at(std::num::NonZeroU32::new(number)?))
                .filter(|(key, revision)| native.marketable_definition(key, revision))
                .count();
            let payload = encode_request(MarketRequest {
                page: u32::try_from(earlier / 32)?,
                ..empty
            })
            .map_err(debug)?;
            let reply = owner
                .market_command(admitted, 908, &payload)
                .await
                .ok_or("unprofiled catalogue reply")?;
            let reply = decode_reply(&reply).map_err(debug)?;
            assert!(
                reply.rows.iter().any(|row| row.definition == unprofiled),
                "ware without a profile omitted from market catalogue"
            );
            // Crystal item.cpp:3504 rejects imbuements even on a marketable type.
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,0,'oteryn:imbuement.vampirism.basic','definition-r1',1,1000,encode($2,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(id(200).as_slice()).bind(id(202).as_slice()).bind(id(203).as_slice()).execute(&mut *retained).await?;
            retained.commit().await?;
            let before = snapshot(&harness).await?;
            let reply = owner
                .market_command(admitted, 910, &encode_request(sell).map_err(debug)?)
                .await
                .ok_or("imbued ware refusal")?;
            assert_eq!(decode_reply(&reply).map_err(debug)?.code, 3);
            assert_eq!(before, snapshot(&harness).await?);
            assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(200).as_slice()).fetch_one(&harness.pool).await?, 1);
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query(
                "DELETE FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(200).as_slice())
            .execute(&mut *retained)
            .await?;
            retained.commit().await?;
        }
        if bounds {
            // Crystal config.lua.dist:490,494: 30 days and 100 placements total.
            // Keep each connection burst within the production 100-command ingress window.
            let mut replies = Vec::new();
            for batch in [1..=100, 101..=101] {
                replies.extend(
                    routed_market(
                        &owner,
                        &mut admitted,
                        batch.map(|number| {
                            (
                                number,
                                MarketRequest {
                                    action: 5,
                                    definition: reference,
                                    amount: 1,
                                    price: 1,
                                    ..empty
                                },
                            )
                        }),
                    )
                    .await?,
                );
            }
            assert_eq!(replies.len(), 101);
            for (index, reply) in replies.iter().enumerate() {
                assert_eq!(reply.get(1), Some(&if index < 100 { 1 } else { 5 }));
            }
            let lifetimes: Vec<i64> = sqlx::query_scalar("SELECT expires_at_us-created_at_us FROM game_market_offers ORDER BY offer_id LIMIT 101")
                .fetch_all(&harness.pool).await?;
            assert_eq!(lifetimes, vec![2_592_000_000_000; 100]);
            // Retained books can exceed today's placement cap. Fixture terms retain
            // the production 30-day lifetime; all reads use the composed command.
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold) SELECT game_market_identity(encode($1,'hex')::uuid,'bounds-'||n),encode($2,'hex')::uuid,$3,$4,s,encode($5,'hex')::uuid,encode($6,'hex')::uuid,1,1,1,t,t+2592000000000,1,CASE WHEN s=1 THEN 1 ELSE 0 END,0 FROM generate_series(1,1902) n CROSS JOIN LATERAL (SELECT CASE WHEN n<=901 THEN 1 ELSE 2 END::smallint s) side CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint t) clock")
                .bind(id(191).as_slice()).bind(id(42).as_slice()).bind(&key).bind(&revision).bind(id(40).as_slice()).bind(id(41).as_slice()).execute(&mut *retained).await?;
            retained.commit().await?;
            // Crystal iomarket.hpp:33-34: independent per-side projection limits.
            for (action, expected, last_page) in [(2, 700, 64), (3, 1000, 62)] {
                let mut counts = [0_usize; 2];
                let mut seen = std::collections::BTreeSet::new();
                let replies = routed_market(
                    &owner,
                    &mut admitted,
                    (0..=last_page).map(|page| {
                        (
                            (if action == 2 { 102 } else { 167 }) + u64::from(page),
                            MarketRequest {
                                action,
                                definition: if action == 2 { reference } else { 0 },
                                page,
                                ..empty
                            },
                        )
                    }),
                )
                .await?;
                assert_eq!(replies.len(), usize::try_from(last_page)? + 1);
                for reply in replies {
                    assert_eq!(reply.get(1), Some(&1));
                    for (offer, side) in projected_rows(&reply)? {
                        assert!(seen.insert(offer), "duplicate projected offer");
                        counts[usize::try_from(side)? - 1] += 1;
                    }
                }
                assert_eq!(counts, [expected, expected]);
            }
            // Crystal iomarket.cpp:254-258 expires created <= now - duration.
            // A retained buy at 30 days is released, a 29-day offer stays open.
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold) SELECT game_market_identity(encode($1,'hex')::uuid,'expiry-'||age),encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid,encode($6,'hex')::uuid,1,1,1,t-age*86400000000,t+(30-age)*86400000000,1,1,0 FROM generate_series(29,30) age CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint t) clock")
                .bind(id(192).as_slice()).bind(id(42).as_slice()).bind(&key).bind(&revision).bind(id(40).as_slice()).bind(id(41).as_slice()).execute(&mut *retained).await?;
            retained.commit().await?;
            end_due_offers(&harness, &owner).await?;
            let replies = routed_market(
                &owner,
                &mut admitted,
                [(230, MarketRequest { action: 3, ..empty })],
            )
            .await?;
            assert_eq!(replies.len(), 1);
            assert_eq!(replies[0].get(1), Some(&1));
            let states: Vec<i16> = sqlx::query_scalar("SELECT state FROM game_market_offers WHERE offer_id IN (game_market_identity(encode($1,'hex')::uuid,'expiry-29'),game_market_identity(encode($1,'hex')::uuid,'expiry-30')) ORDER BY created_at_us")
                .bind(id(192).as_slice()).fetch_all(&harness.pool).await?;
            assert_eq!(states, [4, 1]);
            use oteryn_protocol_oteryn::market_details::{self as details, Query, Reply};
            let before_book = snapshot(&harness).await?;
            let next_query = admitted.continuity.next_command_id;
            let replies = routed_market_payloads(
                &owner,
                &mut admitted,
                (0..22)
                    .map(|page| {
                        Ok((
                            next_query + u64::from(page),
                            details::encode_query(&Query::Book {
                                definition: reference,
                                page,
                            })
                            .map_err(debug)?,
                        ))
                    })
                    .collect::<TestResult<Vec<_>>>()?,
            )
            .await?;
            let mut counts = [0usize; 2];
            let mut seen = std::collections::BTreeSet::new();
            for (page, bytes) in replies.iter().enumerate() {
                let Reply::Book { rows, has_next, .. } =
                    details::decode_reply(bytes).map_err(debug)?
                else {
                    return Err("dual book reply".into());
                };
                assert_eq!(has_next, page < 21);
                assert_eq!(
                    rows.iter().filter(|r| r.side == 1).count(),
                    if page < 21 { 32 } else { 28 }
                );
                assert_eq!(
                    rows.iter().filter(|r| r.side == 2).count(),
                    if page < 21 { 32 } else { 28 }
                );
                for row in rows {
                    assert!(seen.insert(row.offer));
                    counts[usize::from(row.side - 1)] += 1;
                }
            }
            assert_eq!(counts, [700, 700]);
            assert_eq!(before_book, snapshot(&harness).await?);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        harness
            .root
            .advance_market(&authority, &harness.node, deps.admitted.world_id)
            .await
            .map_err(|e| format!("Market World step before wire: {e:?}"))?;
        let mut input = Vec::new();
        for (offset, request) in [
            sell,
            empty,
            MarketRequest {
                action: 2,
                definition: reference,
                ..empty
            },
            MarketRequest { action: 3, ..empty },
            MarketRequest { action: 4, ..empty },
        ]
        .into_iter()
        .enumerate()
        {
            let payload = encode_request(request).map_err(debug)?;
            let frame = oteryn_protocol_oteryn::encode_client_command(
                1,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: u64::try_from(offset)? + 1,
                    command_type: 80,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            input.extend(u32::try_from(frame.len())?.to_be_bytes());
            input.extend(frame);
        }

        let mut unsupported = admitted;
        unsupported.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 18, 37],
            )
            .ok_or("selected depot without Market")?;
        let before_unsupported = snapshot(&harness).await?;
        // Observe the unselected client's snapshot without consuming this
        // fixture session's command ingress before the selected-client scenario.
        let (_, unsupported_output) =
            super::weather_wire_fixtures::fixture_access::serve_input(&owner, unsupported, &[])
                .await?;
        assert!(!unsupported_output.is_empty());
        let rejected = owner
            .market_command(unsupported, 1, &encode_request(sell).map_err(debug)?)
            .await
            .ok_or("unselected Market refusal")?;
        assert_eq!(rejected.get(1), Some(&9));
        let mut cursor = unsupported_output.as_slice();
        while !cursor.is_empty() {
            let length =
                u32::from_be_bytes(cursor.get(..4).ok_or("frame length")?.try_into()?) as usize;
            let frame = cursor.get(4..4 + length).ok_or("frame")?;
            cursor = &cursor[4 + length..];
            let env = oteryn_protocol_oteryn::decode_wire_envelope(frame).map_err(debug)?;
            match env.message_type() {
                oteryn_protocol_oteryn::MessageType::SnapshotChunk => {
                    let (_, domains) = oteryn_protocol_oteryn::decode_snapshot_chunk(env.payload())
                        .map_err(debug)?;
                    assert!(
                        domains
                            .iter()
                            .all(|domain| domain.domain_id != STATE_DOMAIN_MARKET)
                    );
                }
                oteryn_protocol_oteryn::MessageType::StateDelta => {
                    let delta =
                        oteryn_protocol_oteryn::decode_state_delta(env.payload()).map_err(debug)?;
                    assert_ne!(delta.domain_id, STATE_DOMAIN_MARKET);
                }
                oteryn_protocol_oteryn::MessageType::CommandResult => {
                    let result = oteryn_protocol_oteryn::decode_command_result(env.payload())
                        .map_err(debug)?;
                    assert_ne!(
                        result.status,
                        oteryn_protocol_oteryn::CommandStatus::Accepted
                    );
                }
                _ => {}
            }
        }
        assert_eq!(before_unsupported, snapshot(&harness).await?);

        let (end, output) = market_transport(&owner, &mut admitted, &input).await?;
        let mut replies = Vec::new();
        let mut deltas = Vec::new();
        let mut cursor = output.as_slice();
        while !cursor.is_empty() {
            let length =
                u32::from_be_bytes(cursor.get(..4).ok_or("frame length")?.try_into()?) as usize;
            let frame = cursor.get(4..4 + length).ok_or("frame")?;
            cursor = &cursor[4 + length..];
            let env = oteryn_protocol_oteryn::decode_wire_envelope(frame).map_err(debug)?;
            if env.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
                let result =
                    oteryn_protocol_oteryn::decode_command_result(env.payload()).map_err(debug)?;
                replies.push(result.payload.to_vec());
            } else if env.message_type() == oteryn_protocol_oteryn::MessageType::StateDelta {
                let delta =
                    oteryn_protocol_oteryn::decode_state_delta(env.payload()).map_err(debug)?;
                if delta.domain_id == STATE_DOMAIN_MARKET {
                    deltas.push(delta.payload.to_vec());
                }
            }
        }
        assert_eq!(
            deltas, replies,
            "Market result fields survive the domain relay"
        );
        if replies.is_empty() {
            let diagnostic = harness
                .root
                .commit_market(
                    &authority,
                    &harness.node,
                    fence,
                    CommandRef::new(session, CommandId::new(1).map_err(debug)?),
                    sell,
                    Some(crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.clone(),
                        revision_ref: revision.clone(),
                    }),
                    0,
                )
                .await;
            return Err(format!("market wire stopped; writer diagnostic: {diagnostic:?}").into());
        }
        assert_eq!(replies.len(), 5, "{end}");
        assert!(
            replies.iter().all(|reply| reply.get(1) == Some(&1)),
            "{replies:?}"
        );
        let reply = &replies[0];
        assert_eq!(reply.get(1), Some(&1), "sell reply {reply:?}");
        let offer_text: String =
            sqlx::query_scalar("SELECT offer_id::text FROM game_market_offers LIMIT 1")
                .fetch_one(&harness.pool)
                .await?;
        let offer = uuid(&offer_text)?;
        let accept = MarketRequest {
            action: 8,
            definition: 0,
            offer,
            amount: 4,
            price: 0,
            anonymous: false,
            page: 0,
        };
        let command = CommandRef::new(
            buyer_fence.game_session_id,
            CommandId::new(1).map_err(debug)?,
        );
        let first = harness
            .root
            .commit_market(
                &authority,
                &harness.node,
                buyer_fence,
                command,
                accept,
                Some(crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.clone(),
                    revision_ref: revision.clone(),
                }),
                0,
            )
            .await?;
        assert_eq!(first.code, 1);
        let committed_snapshot = snapshot(&harness).await?;
        // Unknown acknowledgement: discard the first result and retry the exact request.
        let replay = harness
            .root
            .commit_market(
                &authority,
                &harness.node,
                buyer_fence,
                command,
                accept,
                Some(crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.clone(),
                    revision_ref: revision.clone(),
                }),
                0,
            )
            .await?;
        assert_eq!(first, replay);
        let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
            connection_generation: crate::foundation::ConnectionGeneration::new(2)
                .map_err(debug)?,
            ..buyer_fence
        };
        assert!(
            harness
                .root
                .commit_market(
                    &authority,
                    &harness.node,
                    stale,
                    command,
                    accept,
                    Some(crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.clone(),
                        revision_ref: revision.clone()
                    }),
                    0
                )
                .await
                .is_err()
        );
        for table in [
            "game_market_offers",
            "game_market_books",
            "game_market_settlements",
            "game_market_item_lines",
            "game_market_value_lines",
            "game_market_operations",
        ] {
            let can_write: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('oteryn_game_runtime',$1,'INSERT,UPDATE,DELETE')",
            )
            .bind(table)
            .fetch_one(&harness.pool)
            .await?;
            assert!(!can_write, "runtime has a broad write grant on {table}");
        }

        assert_eq!(committed_snapshot, snapshot(&harness).await?);
        // Counterfactual in this disposable database only: returning a freshly
        // computed refusal instead of the immutable outcome must break replay equality.
        let original:String=sqlx::query_scalar("SELECT pg_get_functiondef(p.oid) FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace WHERE n.nspname=current_schema() AND p.proname='game_market_write'").fetch_one(&harness.pool).await?;
        let mutant = original.replace(
            "RETURN previous.outcome;",
            "RETURN decode('06','hex')||uuid_send(o);",
        );
        assert_ne!(mutant, original);
        sqlx::raw_sql(sqlx::AssertSqlSafe(mutant))
            .execute(&harness.pool)
            .await?;
        let counterfactual = harness
            .root
            .commit_market(
                &authority,
                &harness.node,
                buyer_fence,
                command,
                accept,
                Some(crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.clone(),
                    revision_ref: revision.clone(),
                }),
                0,
            )
            .await;
        sqlx::raw_sql(sqlx::AssertSqlSafe(original))
            .execute(&harness.pool)
            .await?;
        assert_ne!(first, counterfactual?);
        assert_eq!(committed_snapshot, snapshot(&harness).await?);

        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT sum(i.quantity)::bigint FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id)").fetch_one(&harness.pool).await?,4);
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT sum(balance)::bigint FROM game_account_bank_balances"
            )
            .fetch_one(&harness.pool)
            .await?,
            19975
        );
        if population {
            // Crystal iomarket.cpp:174-237,253-258 returns the unsold six units on expiry.
            let mut retained = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *retained)
                .await?;
            sqlx::query("UPDATE game_market_offers SET created_at_us=1,expires_at_us=2592000000001 WHERE offer_id=encode($1,'hex')::uuid")
                .bind(offer.as_slice()).execute(&mut *retained).await?;
            retained.commit().await?;
            harness
                .root
                .advance_market(&authority, &harness.node, admitted.world_id)
                .await
                .map_err(debug)?;
            assert_eq!(
                sqlx::query_scalar::<_, i16>(
                    "SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid"
                )
                .bind(offer.as_slice())
                .fetch_one(&harness.pool)
                .await?,
                4
            );
            for (character, expected) in [(id(41), 6), (buyer_character, 4)] {
                assert_eq!(sqlx::query_scalar::<_,i64>("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id) WHERE l.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2 AND i.definition_revision_ref=$3")
                    .bind(character.as_slice()).bind(&key).bind(&revision).fetch_one(&harness.pool).await?, expected);
            }
            let expired = snapshot(&harness).await?;
            harness
                .root
                .advance_market(&authority, &harness.node, admitted.world_id)
                .await
                .map_err(debug)?;
            assert_eq!(
                expired,
                snapshot(&harness).await?,
                "expiry returns each item once"
            );
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let cancel = MarketRequest {
            action: 7,
            definition: 0,
            offer,
            amount: 0,
            price: 0,
            anonymous: false,
            page: 0,
        };
        let cancel = harness
            .root
            .commit_market(
                &authority,
                &harness.node,
                fence,
                CommandRef::new(session, CommandId::new(6).map_err(debug)?),
                cancel,
                None,
                0,
            )
            .await?;
        assert_eq!(cancel.code, 1);
        assert_eq!(sqlx::query_scalar::<_,i64>("SELECT sum(i.quantity)::bigint FROM game_item_character_inbox_locations l JOIN game_item_instances i USING(item_instance_id)").fetch_one(&harness.pool).await?,10);
        let before = snapshot(&harness).await?;
        for (number, request, expected) in [
            (
                7,
                MarketRequest {
                    action: 5,
                    amount: 1,
                    price: 100_000,
                    ..sell
                },
                2,
            ),
            (8, sell, 3),
        ] {
            let refused = harness
                .root
                .commit_market(
                    &authority,
                    &harness.node,
                    fence,
                    CommandRef::new(session, CommandId::new(number).map_err(debug)?),
                    request,
                    Some(crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: key.clone(),
                        revision_ref: revision.clone(),
                    }),
                    0,
                )
                .await?;
            assert_eq!(refused.code, expected);
            assert_eq!(before, snapshot(&harness).await?);
        }
        let history = harness
            .root
            .query_market(
                &authority,
                &harness.node,
                fence,
                MarketRequest {
                    action: 4,
                    definition: 0,
                    offer: [0; 16],
                    amount: 0,
                    price: 0,
                    anonymous: false,
                    page: 0,
                },
                String::new(),
            )
            .await?;
        assert_eq!(history.len(), 2);
        // T124: real transport + current authority, not a client-side page calculation.
        use oteryn_protocol_oteryn::market_details::{self as details, Filter, Query, Reply};
        let before_queries = snapshot(&harness).await?;
        let next_query = admitted.continuity.next_command_id;
        let replies = routed_market_payloads(
            &owner,
            &mut admitted,
            [(
                next_query,
                details::encode_query(&Query::Statistics {
                    definition: reference,
                })
                .map_err(debug)?,
            )],
        )
        .await?;
        let Reply::Statistics(stats) =
            details::decode_reply(replies.first().ok_or("statistics reply")?).map_err(debug)?
        else {
            return Err("statistics refused".into());
        };
        assert_eq!(
            (
                stats.trades,
                stats.units,
                stats.minimum,
                stats.maximum,
                stats.average
            ),
            (1, 4, Some(100), Some(100), Some(100))
        );
        assert_eq!(stats.buy.trades, 0);
        assert_eq!((stats.sell.trades, stats.sell.average), (1, Some(100)));
        assert_eq!(stats.as_of_us - stats.since_us, 2592000000000);
        let next_query = admitted.continuity.next_command_id;
        let replies = routed_market_payloads(
            &owner,
            &mut admitted,
            [(
                next_query,
                details::encode_query(&Query::Catalogue {
                    filter: Filter {
                        search: "no-such-item-unique-t124".into(),
                        ..Default::default()
                    },
                    page: 0,
                })
                .map_err(debug)?,
            )],
        )
        .await?;
        let Reply::Catalogue {
            items, categories, ..
        } = details::decode_reply(replies.first().ok_or("catalogue reply")?).map_err(debug)?
        else {
            return Err("catalogue refused".into());
        };
        assert!(items.is_empty());
        assert!(!categories.is_empty());
        let next_query = admitted.continuity.next_command_id;
        let replies = routed_market_payloads(
            &owner,
            &mut admitted,
            [(
                next_query,
                details::encode_query(&Query::Catalogue {
                    filter: Filter::default(),
                    page: 0,
                })
                .map_err(debug)?,
            )],
        )
        .await?;
        let Reply::Catalogue { items, .. } =
            details::decode_reply(replies.first().ok_or("default catalogue")?).map_err(debug)?
        else {
            return Err("default catalogue refused".into());
        };
        let first = items
            .first()
            .ok_or("active catalogue must enumerate marketable types")?
            .clone();
        let filter = Filter {
            category: first.categories.first().cloned(),
            vocation: first
                .vocations
                .as_ref()
                .map(|vs| vs.first().copied().unwrap_or(1)),
            minimum_level: first.level,
            maximum_level: first.level,
            forge_class: first.forge_class,
            depot_only: first.depot_units > 0,
            ..Default::default()
        };
        let next_query = admitted.continuity.next_command_id;
        let replies = routed_market_payloads(
            &owner,
            &mut admitted,
            [(
                next_query,
                details::encode_query(&Query::Catalogue {
                    filter: filter.clone(),
                    page: 0,
                })
                .map_err(debug)?,
            )],
        )
        .await?;
        let Reply::Catalogue { items, .. } =
            details::decode_reply(replies.first().ok_or("filtered catalogue")?).map_err(debug)?
        else {
            return Err("filtered catalogue refused".into());
        };
        assert!(items.iter().any(|item| item.definition == first.definition));
        assert!(items.iter().all(|item| filter.matches(item)));
        if let MarketScenario::Catalogue(extension) = scenario {
            let next = admitted.continuity.next_command_id;
            let request = |tier: Option<u8>, page: u32| -> TestResult<Vec<u8>> {
                // Emit the new request shape independently of the protocol encoder.
                let mut filter = serde_json::json!({});
                if let Some(tier) = tier {
                    filter["forge_tier"] = tier.into();
                }
                let json = serde_json::to_vec(&serde_json::json!({
                    "query": "Catalogue", "filter": filter, "page": page,
                }))?;
                let mut payload = vec![8, 9, 66, u8::try_from(json.len())?];
                payload.extend(json);
                Ok(payload)
            };
            let legacy =
                routed_market_payloads(&owner, &mut admitted, [(next, request(Some(0), 0)?)])
                    .await?;
            assert_eq!(
                details::decode_reply(&legacy[0]).map_err(debug)?,
                Reply::Refused { code: 9 }
            );
            assert!(first.appearance.is_none());
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 18, 37, 63, 588],
                )
                .ok_or("selected Market catalogue capability")?;
            let next = admitted.continuity.next_command_id;
            match extension {
                CatalogueExtension::Tier => {
                    let replies = routed_market_payloads(
                        &owner,
                        &mut admitted,
                        [
                            (next, request(Some(0), 0)?),
                            (next + 1, request(Some(1), 0)?),
                        ],
                    )
                    .await?;
                    let tier_zero: serde_json::Value = serde_json::from_slice(&replies[0])?;
                    let upgraded: serde_json::Value = serde_json::from_slice(&replies[1])?;
                    assert_eq!(tier_zero["items"][0]["definition"], first.definition);
                    assert_eq!(upgraded["items"], serde_json::json!([]));
                }
                CatalogueExtension::Artwork => {
                    let item_position = native
                        .market_references()
                        .into_iter()
                        .filter(|reference| {
                            index
                                .definition_at(*reference)
                                .is_some_and(|(key, revision)| {
                                    native.marketable_definition(key, revision)
                                })
                        })
                        .position(|item| item.get() == reference)
                        .ok_or("fixture ware in catalogue")?;
                    let page = u32::try_from(item_position / details::PAGE_SIZE)?;
                    let replies = routed_market_payloads(
                        &owner,
                        &mut admitted,
                        [(next, request(None, page)?)],
                    )
                    .await?;
                    let Reply::Catalogue { items, .. } =
                        details::decode_reply(&replies[0]).map_err(debug)?
                    else {
                        return Err("artwork catalogue refused".into());
                    };
                    let item = items
                        .iter()
                        .find(|item| item.definition == reference)
                        .ok_or("fixture ware in returned page")?;
                    let policy = native
                        .item_policy(&key, &revision)
                        .ok_or("qualified item")?;
                    let id = policy
                        .record()
                        .production_binding
                        .external_id
                        .parse::<u16>()?;
                    let artwork = item
                        .appearance
                        .as_ref()
                        .ok_or("qualified item has no appearance")?;
                    assert_eq!(artwork.object_appearance_id.get(), id);
                    assert_eq!(
                        artwork.catalogue_digest,
                        generation.identity().client_artifact_digest()
                    );
                }
            }
        }
        let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
            connection_generation: crate::foundation::ConnectionGeneration::new(99)
                .map_err(debug)?,
            ..fence
        };
        assert!(
            harness
                .root
                .market_projection(
                    &authority,
                    &harness.node,
                    stale,
                    Some(key.clone()),
                    None,
                    None
                )
                .await
                .is_err()
        );
        assert_eq!(before_queries, snapshot(&harness).await?);
        // Retained history fixture: a separate completed offer at a different price and
        // quantity. This is projection data only, never current mutation authority.
        let mut retained = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *retained)
            .await?;
        let prior: String = sqlx::query_scalar(
            "SELECT transaction_id::text FROM game_market_settlements WHERE kind=2 LIMIT 1",
        )
        .fetch_one(&mut *retained)
        .await?;
        let extra: String =
            sqlx::query_scalar("SELECT game_market_identity($1::uuid,'t124-price-sample')::text")
                .bind(&prior)
                .fetch_one(&mut *retained)
                .await?;
        sqlx::query("INSERT INTO game_market_offers SELECT (jsonb_populate_record(NULL::game_market_offers,to_jsonb(o)||jsonb_build_object('offer_id',game_market_identity(o.offer_id,'t124-price-offer'),'side',1,'piece_price',201,'amount',1,'remaining',0,'state',2,'ended_as',NULL,'ended_at_us',floor(extract(epoch FROM clock_timestamp())*1000000)::bigint,'end_sequence',nextval('game_market_end_sequence'),'inbox_reservation',0,'matching_pending',false))).* FROM game_market_offers o JOIN game_market_settlements s ON s.offer_id=o.offer_id WHERE s.transaction_id=$1::uuid").bind(&prior).execute(&mut *retained).await?;
        sqlx::query("INSERT INTO game_market_settlements SELECT (jsonb_populate_record(NULL::game_market_settlements,to_jsonb(s)||jsonb_build_object('transaction_id',$2::uuid,'offer_id',game_market_identity(s.offer_id,'t124-price-offer'),'moved_units',1,'created_xact_id',pg_current_xact_id()))).* FROM game_market_settlements s WHERE s.transaction_id=$1::uuid").bind(&prior).bind(&extra).execute(&mut *retained).await?;
        sqlx::query("INSERT INTO game_market_history SELECT $2::uuid,character_id,game_market_identity(offer_id,'t124-price-offer'),1,201,occurred_at_us FROM game_market_history WHERE transaction_id=$1::uuid").bind(&prior).bind(&extra).execute(&mut *retained).await?;
        retained.commit().await?;
        let next_query = admitted.continuity.next_command_id;
        let replies = routed_market_payloads(
            &owner,
            &mut admitted,
            [(
                next_query,
                details::encode_query(&Query::Statistics {
                    definition: reference,
                })
                .map_err(debug)?,
            )],
        )
        .await?;
        let Reply::Statistics(prices) =
            details::decode_reply(replies.first().ok_or("retained statistics")?).map_err(debug)?
        else {
            return Err("retained statistics refused".into());
        };
        assert_eq!(
            (
                prices.trades,
                prices.units,
                prices.minimum,
                prices.maximum,
                prices.average
            ),
            (2, 5, Some(100), Some(201), Some(150)),
            "unit-price arithmetic mean must not become amount-weighted"
        );
        assert_eq!(
            (prices.buy.trades, prices.buy.units, prices.buy.average),
            (1, 1, Some(201))
        );
        assert_eq!(
            (prices.sell.trades, prices.sell.units, prices.sell.average),
            (1, 4, Some(100))
        );
        if matches!(scenario, MarketScenario::PriceLookup) {
            let before = snapshot(&harness).await?;
            {
                let mut runtime = owner.runtime.lock().await;
                let expected = runtime.read_actor_position(deps.actor).map_err(debug)?;
                runtime
                    .relocate_arena_player(
                        deps.actor,
                        session,
                        expected,
                        MovementLocalPosition {
                            x: 3,
                            y: 0,
                            floor: 7,
                        },
                    )
                    .map_err(debug)?;
            }
            let next = admitted.continuity.next_command_id;
            let offer = routed_market(&owner, &mut admitted, [(next, sell)]).await?;
            assert_eq!(
                decode_reply(offer.first().ok_or("off-depot offer reply")?)
                    .map_err(debug)?
                    .code,
                11
            );
            let query = details::encode_query(&Query::Statistics {
                definition: reference,
            })
            .map_err(debug)?;
            let next = admitted.continuity.next_command_id;
            let replies = routed_market_payloads(
                &owner,
                &mut admitted,
                [
                    (next, query.clone()),
                    (
                        next + 1,
                        details::encode_query(&Query::Book {
                            definition: reference,
                            page: 0,
                        })
                        .map_err(debug)?,
                    ),
                    (
                        next + 2,
                        details::encode_query(&Query::Catalogue {
                            filter: Filter::default(),
                            page: 0,
                        })
                        .map_err(debug)?,
                    ),
                ],
            )
            .await?;
            assert_eq!(replies.len(), 3);
            for reply in &replies[1..] {
                assert_eq!(
                    details::decode_reply(reply).map_err(debug)?,
                    Reply::Refused { code: 11 }
                );
            }
            let reply =
                details::decode_reply(replies.first().ok_or("off-depot prices")?).map_err(debug)?;
            let Reply::Statistics(mut remote) = reply else {
                return Err(format!("off-depot price lookup returned {reply:?}").into());
            };
            // Both queries use their own statement timestamp.
            remote.as_of_us = prices.as_of_us;
            remote.since_us = prices.since_us;
            assert_eq!(remote, prices);

            // Keep Tokio from advancing its paused clock while the SQL socket is idle.
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let clock_guard = tokio::task::spawn_blocking(move || {
                let _ = wait.recv();
            });
            tokio::time::pause();
            let window = std::time::Duration::from_secs(1);
            tokio::time::advance(window).await;
            let next = admitted.continuity.next_command_id;
            let burst = routed_market_payloads(
                &owner,
                &mut admitted,
                (next..=next + 10).map(|id| (id, query.clone())),
            )
            .await;
            tokio::time::advance(window).await;
            let next = admitted.continuity.next_command_id;
            let after_window = routed_market_payloads(&owner, &mut admitted, [(next, query)]).await;
            tokio::time::resume();
            drop(release);
            clock_guard.await?;

            let burst = burst?;
            assert_eq!(burst.len(), 11);
            for reply in &burst[..10] {
                assert!(matches!(
                    details::decode_reply(reply).map_err(debug)?,
                    Reply::Statistics(_)
                ));
            }
            assert_eq!(
                details::decode_reply(&burst[10]).map_err(debug)?,
                Reply::Refused {
                    code: details::STATISTICS_RATE_LIMITED
                },
            );
            let after_window = after_window?;
            assert!(matches!(
                details::decode_reply(after_window.first().ok_or("statistics after rate window")?)
                    .map_err(debug)?,
                Reply::Statistics(_)
            ));
            assert_eq!(before, snapshot(&harness).await?);
        }
        // Privileged fixture timestamp substitution: the production read still resolves
        // current fences independently; no mutation helper is weakened for this test.
        for (offset, expected) in [
            (-31_i64 * 86400000000, 0_u64),
            (86400000000, 0),
            (-29_i64 * 86400000000, 2),
        ] {
            let mut fixture = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *fixture)
                .await?;
            sqlx::query("UPDATE game_market_settlements SET occurred_at_us=floor(extract(epoch FROM clock_timestamp())*1000000)::bigint+$1 WHERE kind=2").bind(offset).execute(&mut *fixture).await?;
            fixture.commit().await?;
            let projection = harness
                .root
                .market_projection(
                    &authority,
                    &harness.node,
                    fence,
                    Some(key.clone()),
                    None,
                    None,
                )
                .await?;
            assert_eq!(projection.statistics.trades, expected);
            assert_eq!(
                projection.statistics.minimum,
                if expected == 0 { None } else { Some(100) }
            );
        }
        let other_world = crate::foundation::WorldId::decode(&id(95)).map_err(debug)?;
        let wrong_world = crate::durability::item_transfer::CurrentCharacterItemFence {
            runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(
                other_world,
                admitted.channel_id,
            ),
            ..fence
        };
        assert!(
            harness
                .root
                .market_projection(
                    &authority,
                    &harness.node,
                    wrong_world,
                    Some(key.clone()),
                    None,
                    None
                )
                .await
                .is_err()
        );
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

fn uuid(text: &str) -> TestResult<[u8; 16]> {
    let hex = text.replace('-', "");
    let mut out = [0; 16];
    for (n, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[n * 2..n * 2 + 2], 16)?;
    }
    Ok(out)
}

pub(super) async fn snapshot(h: &Harness) -> TestResult<String> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_array((SELECT jsonb_agg(to_jsonb(b) ORDER BY account_id) FROM game_account_bank_balances b),(SELECT jsonb_agg(to_jsonb(i) ORDER BY item_instance_id) FROM game_item_instances i),(SELECT jsonb_agg(to_jsonb(o) ORDER BY offer_id) FROM game_market_offers o),(SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_character_inbox_locations l),(SELECT jsonb_agg(to_jsonb(l) ORDER BY item_instance_id) FROM game_item_market_escrow_locations l))::text").fetch_one(&h.pool).await?)
}

async fn personal_expiry(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    replay: bool,
    three_offers: bool,
) -> TestResult {
    use crate::durability::market::LIFETIME_US;

    let other = crate::durability::guild_chat_fixture::sid(90, 1);
    crate::durability::guild_chat_fixture::historical_character(
        &h.pool,
        90,
        crate::domain::CharacterId::from_bytes(other).map_err(debug)?,
        crate::durability::guild_chat_fixture::sid(90, 2),
        id(42),
        "Buyer",
    )
    .await?;

    // Retained escrow and an older expiry for another character in the same world.
    let offer = id(190);
    let item = id(200);
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "INSERT INTO game_market_books VALUES (encode($1,'hex')::uuid,'oteryn:item.tibia.i3031')",
    )
    .bind(id(42).as_slice())
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
        SELECT encode(v.offer,'hex')::uuid,world_id,'oteryn:item.tibia.i3031','definition-r1',v.side,account_id,character_id,1,1,1,v.created,v.created+$5,1,v.gold,0,1
        FROM game_character_roots JOIN (VALUES ($1::bytea,$2::bytea,2,1::bigint,0),($3,$4,1,0,1)) v(offer,owner,side,created,gold) ON character_id=encode(v.owner,'hex')::uuid")
        .bind(offer.as_slice()).bind(id(41).as_slice()).bind(id(191).as_slice()).bind(other.as_slice())
        .bind(LIFETIME_US).execute(&mut *seed).await?;
    sqlx::query(
        "INSERT INTO game_character_inbox_counters(character_id,market_reserved)
        SELECT character_id,1 FROM game_market_offers
        ON CONFLICT (character_id) DO UPDATE SET market_reserved=EXCLUDED.market_reserved",
    )
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3031','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(item.as_slice()).bind(id(42).as_slice()).bind(id(201).as_slice()).execute(&mut *seed).await?;
    sqlx::query("INSERT INTO game_item_market_escrow_locations VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
        .bind(item.as_slice()).bind(id(42).as_slice()).bind(offer.as_slice()).execute(&mut *seed).await?;
    let additional = [id(192), id(193)];
    if three_offers {
        for additional_offer in additional {
            sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
                SELECT encode($1,'hex')::uuid,world_id,definition_key,definition_revision,1,account_id,character_id,1,1,1,created_at_us,expires_at_us,1,1,0,1
                FROM game_market_offers WHERE offer_id=encode($2,'hex')::uuid")
                .bind(additional_offer.as_slice()).bind(offer.as_slice()).execute(&mut *seed).await?;
        }
        sqlx::query("UPDATE game_character_inbox_counters SET market_reserved=3 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *seed).await?;
    }
    seed.commit().await?;

    if replay {
        // The fixture root has one holder. Keep the runtime role on that connection
        // while the separate admin pool is used for fixture setup and assertions.
        let mut connection = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        sqlx::query("SET ROLE oteryn_game_runtime")
            .execute(&mut *connection)
            .await?;
        let role: String = sqlx::query_scalar("SELECT current_user")
            .fetch_one(&mut *connection)
            .await?;
        assert_eq!(role, "oteryn_game_runtime");
        let returned = connection
            .return_to_pool_observed_until(
                std::time::Instant::now() + std::time::Duration::from_secs(5),
            )
            .await;
        assert!(matches!(
            returned,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
        ));
    }

    let request = MarketRequest {
        action: if replay { 4 } else { 3 },
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    };
    let first = if replay {
        end_due_offers(h, owner).await?;
        let reply = read_history(owner, admitted, request).await?;
        let expected = [offer, additional[0], additional[1]];
        let expected = &expected[..if three_offers { 3 } else { 1 }];
        assert_eq!(reply.rows.len(), expected.len());
        for offer in expected {
            assert!(
                reply
                    .rows
                    .iter()
                    .any(|row| row.offer == *offer && row.state == 2 && row.amount == 1)
            );
            let state: i16 = sqlx::query_scalar(
                "SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
            )
            .bind(offer.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(state, 4, "the History row must represent an expiry");
        }
        let other_state: i16 = sqlx::query_scalar(
            "SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
        )
        .bind(id(191).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_ne!(other_state, 1, "the jobs end every due offer of the World");
        Some(reply)
    } else {
        let fence = admitted.item_fence.ok_or("current item fence")?;
        let read = || {
            h.root
                .query_market(owner.character, &h.node, fence, request, String::new())
        };
        let mut blocker = h.pool.begin().await?;
        sqlx::query("SELECT 1 FROM game_market_books FOR UPDATE")
            .execute(&mut *blocker)
            .await?;
        let listed = read().await?;
        blocker.rollback().await?;
        assert_eq!(listed.len(), 1, "a busy book leaves the offer unsettled");
        assert_eq!(listed[0].0.id.as_bytes(), &offer);
        assert_eq!(
            listed[0].0.state,
            crate::durability::market::OfferState::Open
        );
        end_due_offers(h, owner).await?;
        assert!(
            read().await?.is_empty(),
            "the expired sell offer remained in My Offers"
        );
        None
    };
    let returned: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM game_item_character_inbox_locations
        WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid)
        AND NOT EXISTS (SELECT 1 FROM game_item_market_escrow_locations WHERE item_instance_id=encode($1,'hex')::uuid)")
        .bind(item.as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(
        returned,
        "the expired sell offer must return its escrow to the owner's Inbox"
    );
    if let Some(first) = first {
        let settled = snapshot(h).await?;
        let mut blocker = h.pool.begin().await?;
        sqlx::query("SELECT 1 FROM game_market_books FOR UPDATE")
            .execute(&mut *blocker)
            .await?;
        let again = read_history(owner, admitted, request).await?;
        blocker.rollback().await?;
        assert_eq!(again, first);
        assert_eq!(snapshot(h).await?, settled);
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_market_operations WHERE transaction_id=game_market_identity(encode($1,'hex')::uuid,'expire')")
            .bind(offer.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(receipts, 1);
        eprintln!(
            "MARKET_HISTORY_RUNTIME_ASSERTIONS_COMPLETED due_offers={}",
            first.rows.len()
        );
    }
    Ok(())
}

/// Runs the jobs of the World until no offer is past its end.
async fn end_due_offers(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    for _ in 0..40 {
        let due: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_market_offers WHERE state=1 AND expires_at_us<=public.game_market_statement_us())")
            .fetch_one(&h.pool).await?;
        if !due {
            return Ok(());
        }
        owner.run_market_jobs().await;
    }
    Err("the jobs left a Market offer past its end".into())
}

async fn market_reproof(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    sell: MarketRequest,
    empty: MarketRequest,
) -> TestResult {
    use oteryn_protocol_oteryn::market_details::{self as details, Filter, Query, Reply};
    use std::time::Duration;

    let mut admission_lock = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_durability_admission_account_guards IN EXCLUSIVE MODE")
        .execute(&mut *admission_lock)
        .await?;
    // Hold this lock at the production command boundary, after transport
    // admission. The transport's own admission reads use the same table.
    let payload = encode_request(sell).map_err(debug)?;
    let next = admitted.continuity.next_command_id;
    let pending = owner
        .market_command(*admitted, next, &payload)
        .await
        .ok_or("market admission contention reply")?;
    let pending = decode_reply(&pending).map_err(debug)?;
    assert_eq!(
        pending.code, 15,
        "admission lock contention must be retryable"
    );
    admission_lock.rollback().await?;
    let placed = routed_market(owner, admitted, [(next, sell)]).await?;
    assert_eq!(placed.len(), 1);
    let placed = decode_reply(&placed[0]).map_err(debug)?;
    assert_eq!(placed.code, 1);
    let mut cases = vec![
        encode_request(empty),
        encode_request(MarketRequest {
            action: 2,
            definition: sell.definition,
            ..empty
        }),
        encode_request(MarketRequest { action: 3, ..empty }),
        encode_request(MarketRequest { action: 4, ..empty }),
    ]
    .into_iter()
    .collect::<Result<Vec<_>, _>>()
    .map_err(debug)?;
    for query in [
        Query::Catalogue {
            filter: Filter::default(),
            page: 0,
        },
        Query::Book {
            definition: sell.definition,
            page: 0,
        },
        Query::Statistics {
            definition: sell.definition,
        },
    ] {
        cases.push(details::encode_query(&query).map_err(debug)?);
    }
    for request in [
        MarketRequest {
            action: 5,
            amount: 1,
            ..sell
        },
        sell,
        MarketRequest {
            action: 7,
            offer: placed.offer,
            ..empty
        },
        MarketRequest {
            action: 8,
            offer: placed.offer,
            amount: 1,
            ..empty
        },
    ] {
        cases.push(encode_request(request).map_err(debug)?);
    }
    let initial_pin = owner.runtime.lock().await.content_pin().clone();
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_market_operations")
        .fetch_one(&h.pool)
        .await?;
    let accept_case = cases.len() - 1;
    let actor = admitted.runtime_actor.ok_or("admitted Market actor")?;
    let session = admitted.game_session_id;
    let replacement_generation = admitted.continuity.connection_generation + 1;
    for (case, payload) in cases.into_iter().enumerate() {
        let details_request = details::is_query(&payload);
        if case < 7 {
            // A look locks nothing, so only the holder of a node without read connections makes
            // it wait. The wares need no database at all. The holder of the last case comes back
            // to the pool in a task of its own.
            h.root.await_ready().await?;
            let holder = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
            let mut call = std::pin::pin!(owner.market_command(
                *admitted,
                admitted.continuity.next_command_id + u64::try_from(case)?,
                &payload,
            ));
            let first = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(call.as_mut(), cx))
            })
            .await;
            let reply = match first {
                std::task::Poll::Ready(reply) => {
                    assert_eq!(case, 0, "a stored look waits for the only connection");
                    let reply = decode_reply(&reply.ok_or("wares reply")?).map_err(debug)?;
                    assert_eq!(reply.code, 1);
                    drop(holder);
                    continue;
                }
                std::task::Poll::Pending => {
                    let changed = ChannelContentPin::test(admitted.world_id);
                    owner
                        .runtime
                        .lock()
                        .await
                        .replace_encounter_fixture_content(changed);
                    drop(holder);
                    call.await.ok_or("Market look reply")?
                }
            };
            owner
                .runtime
                .lock()
                .await
                .replace_encounter_fixture_content(initial_pin.clone());
            if details_request {
                assert_eq!(
                    details::decode_reply(&reply).map_err(debug)?,
                    Reply::Refused { code: 9 },
                    "Market details case {case}"
                );
            } else {
                let reply = decode_reply(&reply).map_err(debug)?;
                assert_eq!(
                    reply.code, 9,
                    "Market look {case} must re-prove runtime admission"
                );
                assert!(reply.rows.is_empty());
            }
            continue;
        }
        let mut blocker = h.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT 1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR NO KEY UPDATE")
            .bind(id(41).as_slice()).execute(&mut *blocker).await?;
        let id = admitted.continuity.next_command_id + u64::try_from(case)?;
        let world = admitted.world_id;
        // Invoke the production command for this admitted actor. A fresh
        // transport would lock the character row during its join snapshot.
        let call = owner.market_command(*admitted, id, &payload);
        let change = async {
            tokio::time::timeout(Duration::from_secs(2), async {
                loop {
                    let waiting: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                         WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                           AND query LIKE '%FROM game_character_roots%FOR NO KEY UPDATE')",
                    )
                    .bind(blocker_pid)
                    .fetch_one(&h.pool)
                    .await?;
                    if waiting {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                Ok::<(), sqlx::Error>(())
            })
            .await
            .map_err(|_| format!("Market case {case} did not reach the item fence"))??;
            {
                let mut runtime = owner.runtime.lock().await;
                if case == accept_case {
                    owner
                        .states
                        .spell_states
                        .try_lock()?
                        .replace_cooldown_transport(actor, session, replacement_generation);
                } else {
                    runtime.replace_encounter_fixture_content(ChannelContentPin::test(world));
                }
            }
            blocker.rollback().await?;
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (answer, changed) = tokio::join!(call, change);
        changed?;
        owner
            .runtime
            .lock()
            .await
            .replace_encounter_fixture_content(initial_pin.clone());
        let reply = answer.ok_or_else(|| format!("Market case {case} produced no reply"))?;
        let reply = decode_reply(&reply).map_err(debug)?;
        assert_eq!(
            reply.code, 9,
            "Market case {case} must re-prove runtime admission after SQL"
        );
        assert!(reply.rows.is_empty());
        let after: i64 = sqlx::query_scalar("SELECT count(*) FROM game_market_operations")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(
            after, receipts,
            "an invalidated Market command wrote a receipt"
        );
    }
    eprintln!("market re-proof reached all 11 production command cases");
    Ok(())
}

async fn read_history(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    request: MarketRequest,
) -> TestResult<MarketReply> {
    let command_id = admitted.continuity.next_command_id;
    let replies = routed_market(owner, admitted, [(command_id, request)]).await?;
    assert_eq!(replies.len(), 1);
    let reply = decode_reply(&replies[0]).map_err(debug)?;
    assert_eq!(
        reply.code, 1,
        "depot-admitted runtime-role History reply: {reply:?}"
    );
    assert_eq!(reply.action, request.action);
    Ok(reply)
}

/// Looks from the memory of a Channel while the write connection is taken, and what the memory
/// does when another Channel took the offer that it still shows.
async fn market_memory(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    buyer: crate::durability::item_transfer::CurrentCharacterItemFence,
    sell: MarketRequest,
    ware: crate::durability::item_mint::TypedDefinitionRef,
) -> TestResult {
    use crate::durability::guild_chat_fixture as people;
    use oteryn_protocol_oteryn::market_details::{self as details, Filter, Query, Reply};

    // Somebody on another Channel with two units of the ware in the depot.
    let other = people::sid(91, 1);
    people::historical_character(
        &h.pool,
        91,
        crate::domain::CharacterId::from_bytes(other).map_err(debug)?,
        people::sid(91, 2),
        id(42),
        "Seller",
    )
    .await?;
    let other_fence = people::historical_session(&h.pool, 91, buyer).await?;
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,2,1,encode($5,'hex')::uuid)")
        .bind(id(204).as_slice()).bind(id(42).as_slice()).bind(&ware.production_key).bind(&ware.revision_ref).bind(id(205).as_slice()).execute(&mut *seed).await?;
    sqlx::query(
        "INSERT INTO game_character_depot_box_counters VALUES(encode($1,'hex')::uuid,0,1,2,1)",
    )
    .bind(other.as_slice())
    .execute(&mut *seed)
    .await?;
    sqlx::query("INSERT INTO game_item_character_depot_locations(item_instance_id,world_id,character_id,town_id,box_number,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,1,1)")
        .bind(id(204).as_slice()).bind(id(42).as_slice()).bind(other.as_slice()).execute(&mut *seed).await?;
    seed.commit().await?;

    let elsewhere = async |fence: crate::durability::item_transfer::CurrentCharacterItemFence,
                           command: u64,
                           request: MarketRequest|
           -> TestResult<MarketReply> {
        let command = CommandRef::new(
            fence.game_session_id,
            CommandId::new(command).map_err(debug)?,
        );
        let ware = (request.action != 7).then(|| ware.clone());
        Ok(h.root
            .commit_market(owner.character, &h.node, fence, command, request, ware, 0)
            .await?)
    };
    let look = async |request: MarketRequest| -> TestResult<MarketReply> {
        let payload = encode_request(request).map_err(debug)?;
        let reply = owner
            .market_command(admitted, 1, &payload)
            .await
            .ok_or("Market reply")?;
        decode_reply(&reply).map_err(debug)
    };
    let empty = MarketRequest {
        action: 1,
        definition: 0,
        offer: [0; 16],
        amount: 0,
        price: 0,
        anonymous: false,
        page: 0,
    };
    let book = MarketRequest {
        action: 2,
        definition: sell.definition,
        ..empty
    };
    let own = MarketRequest { action: 3, ..empty };

    let wanted = elsewhere(
        buyer,
        1,
        MarketRequest {
            action: 5,
            amount: 2,
            ..sell
        },
    )
    .await?;
    assert_eq!(wanted.code, 1);
    // Capture the authoritative expiry before holding the write connection.
    let expiry: i64 = sqlx::query_scalar(
        "SELECT expires_at_us FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
    )
    .bind(wanted.offer.as_slice())
    .fetch_one(&h.pool)
    .await?;
    let mut place = None;
    owner.read_market_changes(&mut place).await.map_err(debug)?;

    // Every look is answered while another owner keeps the write connection.
    h.root.await_ready().await?;
    let held = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    tokio::time::timeout(crate::gameplay_transport::COMMAND_HOLDER_WINDOW, async {
        for request in [empty, own, MarketRequest { action: 4, ..empty }] {
            assert_eq!(look(request).await?.code, 1);
        }
        let legacy = look(book).await?;
        assert_eq!(legacy.code, 1);
        assert_eq!(legacy.rows.len(), 1);
        assert!(legacy.rows[0].expires_at_us.is_none());
        // Query::Book opts into row metadata. Compare it with the same opt-in
        // on the regular book request and verify the anonymous offer stays private.
        let payload =
            oteryn_protocol_oteryn::market::encode_presented_request(book).map_err(debug)?;
        let reply = owner
            .market_command(admitted, 1, &payload)
            .await
            .ok_or("presented book")?;
        let shown = decode_reply(&reply).map_err(debug)?;
        assert_eq!(shown.code, 1);
        assert_eq!(shown.rows.len(), 1);
        assert_eq!(
            (shown.rows[0].offer, shown.rows[0].amount),
            (wanted.offer, 2)
        );
        let mut expected = legacy.rows;
        expected[0].expires_at_us = Some(expiry);
        assert_eq!(shown.rows, expected);
        assert!(shown.rows[0].anonymous && shown.rows[0].holder_name.is_none());
        for query in [
            Query::Catalogue {
                filter: Filter {
                    depot_only: true,
                    ..Filter::default()
                },
                page: 0,
            },
            Query::Book {
                definition: sell.definition,
                page: 0,
            },
            Query::Statistics {
                definition: sell.definition,
            },
        ] {
            let payload = details::encode_query(&query).map_err(debug)?;
            let reply = owner
                .market_command(admitted, 1, &payload)
                .await
                .ok_or("details reply")?;
            match details::decode_reply(&reply).map_err(debug)? {
                Reply::Catalogue { items, .. } => {
                    let stock: Vec<_> = items
                        .iter()
                        .map(|item| (item.definition, item.depot_units))
                        .collect();
                    assert_eq!(stock, [(sell.definition, 10)]);
                }
                Reply::Book { rows, has_next, .. } => {
                    assert_eq!(rows, shown.rows);
                    assert!(!has_next);
                }
                Reply::Statistics(prices) => assert_eq!(prices.trades, 0),
                Reply::Refused { code } => return Err(format!("look refused: {code}").into()),
            }
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })
    .await??;
    drop(held);

    // Another Channel fills the offer. This one still shows it, and an accept moves nothing.
    let filled = elsewhere(
        other_fence,
        1,
        MarketRequest {
            action: 8,
            offer: wanted.offer,
            amount: 2,
            ..empty
        },
    )
    .await?;
    assert_eq!(filled.code, 1);
    assert_eq!(look(book).await?.rows.len(), 1, "no round has run since");
    let before = snapshot(h).await?;
    let late = MarketRequest {
        action: 8,
        offer: wanted.offer,
        amount: 2,
        ..empty
    };
    let payload = encode_request(late).map_err(debug)?;
    let refused = owner
        .market_command(admitted, 1, &payload)
        .await
        .ok_or("accept reply")?;
    assert_eq!(decode_reply(&refused).map_err(debug)?.code, 6);
    assert_eq!(
        snapshot(h).await?,
        before,
        "a refused accept moves no gold and no item"
    );
    assert!(
        look(book).await?.rows.is_empty(),
        "the refusal corrects the memory"
    );

    // An own placement is there at once.
    let payload = encode_request(sell).map_err(debug)?;
    let placed = owner
        .market_command(admitted, 2, &payload)
        .await
        .ok_or("placement reply")?;
    let placed = decode_reply(&placed).map_err(debug)?;
    assert_eq!(placed.code, 1);
    let mine = look(own).await?;
    assert_eq!(mine.rows.len(), 1);
    assert_eq!(
        (mine.rows[0].offer, mine.rows[0].amount),
        (placed.offer, 10)
    );

    // A buyer elsewhere is matched by the jobs of the World while nobody looks, and the next
    // round shows the rest and both executions.
    let matched = elsewhere(
        buyer,
        2,
        MarketRequest {
            action: 5,
            amount: 1,
            ..sell
        },
    )
    .await?;
    assert_eq!(matched.code, 1);
    let run_jobs = async || -> TestResult {
        for _ in 0..10 {
            if !h
                .root
                .advance_market(owner.character, &h.node, admitted.world_id)
                .await?
            {
                return Ok(());
            }
        }
        Err("the Market jobs did not end".into())
    };
    run_jobs().await?;
    owner.read_market_changes(&mut place).await.map_err(debug)?;
    assert_eq!(look(own).await?.rows[0].amount, 9);
    let query = Query::Statistics {
        definition: sell.definition,
    };
    let payload = details::encode_query(&query).map_err(debug)?;
    let reply = owner
        .market_command(admitted, 1, &payload)
        .await
        .ok_or("statistics reply")?;
    let Reply::Statistics(shown) = details::decode_reply(&reply).map_err(debug)? else {
        return Err("statistics refused".into());
    };
    let stored = h
        .root
        .market_projection(
            owner.character,
            &h.node,
            admitted.item_fence.ok_or("item fence")?,
            Some(ware.production_key.clone()),
            None,
            None,
        )
        .await?
        .statistics;
    assert_eq!((shown.trades, shown.units), (2, 3));
    assert_eq!((&shown.buy, &shown.sell), (&stored.buy, &stored.sell));
    assert_eq!(
        (
            shown.trades,
            shown.units,
            shown.minimum,
            shown.maximum,
            shown.average
        ),
        (
            stored.trades,
            stored.units,
            stored.minimum,
            stored.maximum,
            stored.average
        )
    );

    // The jobs end an offer that is past its time while nobody looks.
    let mut aged = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *aged)
        .await?;
    sqlx::query("UPDATE game_market_offers SET created_at_us=1,expires_at_us=2592000000001 WHERE offer_id=encode($1,'hex')::uuid")
        .bind(placed.offer.as_slice()).execute(&mut *aged).await?;
    aged.commit().await?;
    run_jobs().await?;
    let state: i16 = sqlx::query_scalar(
        "SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid",
    )
    .bind(placed.offer.as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, 4);
    owner.read_market_changes(&mut place).await.map_err(debug)?;
    let after = look(own).await?;
    assert_eq!((after.code, after.rows.len()), (1, 0));
    eprintln!("market memory reached its last assertion");
    Ok(())
}
