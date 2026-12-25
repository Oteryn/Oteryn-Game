//! Catalogue stock follows the depot inputs eligible for Market settlement.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, NodeId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::map::boot::{BootPins, boot, tests::bundle_with_item_ids};
use crate::map::facts::ItemDefinition;
use oteryn_protocol_oteryn::market::{self, MarketRequest};
use oteryn_protocol_oteryn::market_details::{self, Filter, Query, Reply};
use sqlx::types::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Catalogue,
    CreateSell,
    AcceptBuy,
}

#[test]
fn market_catalogue_counts_only_settlement_eligible_stock() -> TestResult {
    run_on_stack(|| scenario(Route::Catalogue))
}

#[test]
fn market_stock_create_sell_offer() -> TestResult {
    run_on_stack(|| scenario(Route::CreateSell))
}

#[test]
fn market_stock_accept_buy_order() -> TestResult {
    run_on_stack(|| scenario(Route::AcceptBuy))
}

#[test]
fn market_stock_installed_writer_uses_the_shared_predicate() -> TestResult {
    run_on_stack(|| {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "market_stock_contract", true, false)
                    .await?;
            let writer: String = sqlx::query_scalar(
            "SELECT pg_get_functiondef('game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure)",
        ).fetch_one(&harness.pool).await?;
            check_writer_contract(&writer)?;

            // Even a writer that calls the helper must fail the contract if it also
            // retains an exclusion inline.
            let inline = writer.replace(
            "EXIT WHEN left_units=0;",
            "EXIT WHEN left_units=0; IF EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id=item.item_instance_id) THEN CONTINUE; END IF;",
        );
            assert_ne!(inline, writer);
            let mut variant = harness.pool.begin().await?;
            sqlx::raw_sql(sqlx::AssertSqlSafe(inline))
                .execute(&mut *variant)
                .await?;
            let installed: String = sqlx::query_scalar(
                "SELECT pg_get_functiondef('game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure)",
            ).fetch_one(&mut *variant).await?;
            let error = check_writer_contract(&installed)
                .err()
                .ok_or("inline variant passed the DB contract")?;
            assert_eq!(
                error.to_string(),
                "Market writer retains inline exclusion: game_item_bindings"
            );
            variant.rollback().await?;
            harness.cleanup().await?;
            eprintln!("DB_CONTRACT_RED_INLINE_VARIANT: {error}");
            Ok(())
        })
    })
}

fn check_writer_contract(writer: &str) -> TestResult {
    for table in [
        "game_item_bindings",
        "game_item_keys",
        "game_item_texts",
        "game_item_timed_states",
        "game_item_imbuements",
        "game_item_tiers",
        "game_spell_item_temporal_schedules",
        "game_spell_field_temporal_schedules",
        "game_item_container_entries",
        "game_item_nested_entries",
    ] {
        if writer.contains(table) {
            return Err(format!("Market writer retains inline exclusion: {table}").into());
        }
    }
    let (_, selector) = writer
        .split_once("left_units:=units;")
        .ok_or("Market selection start")?;
    let (selector, _) = selector
        .split_once("IF left_units<>0")
        .ok_or("Market selection end")?;
    assert_eq!(
        selector.matches("game_market_stock_candidates(").count(),
        2,
        "Market selection and locked recheck must use the shared predicate"
    );
    assert!(!selector.contains("game_item_character_depot_locations"));
    assert!(!selector.contains("game_item_market_escrow_locations"));
    Ok(())
}

fn run_on_stack(case: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || case().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Market stock scenario panicked")??;
    Ok(())
}

fn scenario(route: Route) -> TestResult {
    run(async move |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "market_stock", true, false).await?;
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
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let backpack = "oteryn:item.tibia.i2854";
        let coin = "oteryn:item.tibia.i3031";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, mut pins) = bundle_with_item_ids(
            (
                backpack,
                reference(backpack).ok_or("backpack ref")?.get() - 1,
            ),
            (coin, reference(coin).ok_or("coin ref")?.get() - 1),
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let locker = bundle
            .sectors
            .iter_mut()
            .flat_map(|sector| &mut sector.tiles)
            .find(|tile| tile.x == 6)
            .ok_or("locker tile")?;
        locker.items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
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
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                Some(ItemDefinition {
                    reference: reference(key)?,
                    solid: Some(key == backpack),
                    blocks_projectile: false,
                    pickupable: key == coin,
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
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            admitted.world_id,
            admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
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
        let current = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?
            .0;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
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
        owner.admit_premium(id(40), session);
        owner.admit_promotion(session, None).await.map_err(debug)?;
        deps.initialize(&owner).await;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 63])
                .ok_or("selected Market capability")?;

        // Use distinct catalogue entries from the first page so every exclusion is tested
        // independently in a single reply.
        let mut references = native
            .market_references()
            .into_iter()
            .filter_map(|reference| {
                let (key, revision) = index.definition_at(reference)?;
                native
                    .marketable_definition(key, revision)
                    .then_some((reference, key, revision))
            });
        let peer = crate::durability::guild_chat_fixture::sid(90, 1);
        let peer_account = crate::durability::guild_chat_fixture::sid(90, 2);
        crate::durability::guild_chat_fixture::historical_character(
            &harness.pool,
            90,
            crate::domain::CharacterId::from_bytes(peer).map_err(debug)?,
            peer_account,
            id(42),
            "Market peer",
        )
        .await?;
        let peer_fence = crate::durability::guild_chat_fixture::historical_session(
            &harness.pool,
            90,
            crate::durability::item_transfer::CurrentCharacterItemFence {
                character_lease_generation: 1,
                ..admitted.item_fence.ok_or("item fence")?
            },
        )
        .await?;

        let mut seed = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        let world = Uuid::from_bytes(id(42));
        let character = Uuid::from_bytes(id(41));
        for (account, owner, tag) in [(id(40), id(41), 210), (peer_account, peer, 220)] {
            let [
                account,
                owner,
                operation,
                transaction,
                event,
                platinum,
                gold,
                entry,
                bag,
                channel,
            ] = [
                account,
                owner,
                id(tag),
                id(tag + 1),
                id(tag + 2),
                id(tag + 3),
                id(tag + 4),
                id(tag + 5),
                id(tag + 6),
                id(43),
            ]
            .map(Uuid::from_bytes);
            sqlx::query("INSERT INTO game_account_bank_operations
                (operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,
                 world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,
                 committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id)
                VALUES ($1,$2,$3,1,sha256('seed'),$4,$5,$6,$7,1,1,0,1,sha256('seed'),0,$8,$9,$10)")
                .bind(operation).bind(transaction).bind(event).bind(owner).bind(account).bind(world)
                .bind(channel).bind(platinum).bind(gold).bind(bag).execute(&mut *seed).await?;
            sqlx::query("INSERT INTO game_account_bank_entries
                (entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id)
                VALUES ($1,$2,$3,$4,1,1,999999,1000000,$5)")
                .bind(entry).bind(transaction).bind(account).bind(world).bind(owner).execute(&mut *seed).await?;
            sqlx::query(
                "INSERT INTO game_account_bank_balances(account_id,world_id,balance,last_entry_id)
                VALUES ($1,$2,1000000,$3)",
            )
            .bind(account)
            .bind(world)
            .bind(entry)
            .execute(&mut *seed)
            .await?;
        }
        let mut cases = Vec::new();
        for (case, eligible, mutation) in CASES {
            let (reference, key, revision) = references.next().ok_or("marketable reference")?;
            cases.push((case, reference.get(), key, revision, eligible));
            let item: Uuid = sqlx::query_scalar(
                "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                 VALUES (game_character_uuid_v7(),$1,'Item',$2,$3,1,1,game_character_uuid_v7())
                 RETURNING item_instance_id",
            ).bind(world).bind(key).bind(revision).fetch_one(&mut *seed).await?;
            sqlx::query(
                "INSERT INTO game_item_character_depot_locations
                (item_instance_id,world_id,character_id,town_id,box_number,ordinal)
                VALUES ($1,$2,$3,0,1,$4)",
            )
            .bind(item)
            .bind(world)
            .bind(character)
            .bind(i32::try_from(cases.len())?)
            .execute(&mut *seed)
            .await?;
            if let Some(mutation) = mutation {
                assert_eq!(
                    sqlx::query(mutation)
                        .bind(item)
                        .execute(&mut *seed)
                        .await?
                        .rows_affected(),
                    1,
                    "{case} fixture"
                );
            }
        }
        // Extra rows use a separate box so their relative candidate order is explicit.
        for (case, quantity, copies, excluded_prefix, old_suffix, eligible) in [
            (
                "outside 101 candidates",
                1_i64,
                102_i32,
                101_i32,
                0_i32,
                0_u64,
            ),
            ("101st candidate", 1, 101, 100, 0, 1),
            ("100 touched", 1, 101, 0, 0, 100),
            ("64000 units", 64001, 1, 0, 0, 64000),
            ("mixed revisions", 1, 2, 0, 1, 1),
        ] {
            let (reference, key, revision) = references.next().ok_or("boundary reference")?;
            let first_ordinal = i32::try_from(cases.len())? * 200;
            cases.push((case, reference.get(), key, revision, eligible));
            sqlx::query("WITH numbered AS (
                SELECT n,game_character_uuid_v7() AS item_id FROM generate_series(1,$5) n
            ), inserted AS (
                INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                SELECT item_id,$1,'Item',$3,CASE WHEN n>$5-$8 THEN 'fixture-other-revision' ELSE $4 END,
                    $6,1,game_character_uuid_v7() FROM numbered RETURNING item_instance_id
            ), depot AS (
                INSERT INTO game_item_character_depot_locations
                SELECT item_id,$1,$2,0,2,$7+n FROM numbered JOIN inserted ON item_instance_id=item_id
                RETURNING item_instance_id
            )
            INSERT INTO game_item_tiers(item_instance_id,tier)
            SELECT item_id,1 FROM numbered JOIN depot ON item_instance_id=item_id WHERE n<=$9")
                .bind(world).bind(character).bind(key).bind(revision).bind(copies)
                .bind(quantity).bind(first_ordinal).bind(old_suffix).bind(excluded_prefix)
                .execute(&mut *seed).await?;
        }
        sqlx::query(
            "INSERT INTO game_character_depot_box_counters
            (character_id,town_id,box_number,next_ordinal,committed)
            SELECT character_id,town_id,box_number,max(ordinal)+1,count(*)
            FROM game_item_character_depot_locations GROUP BY character_id,town_id,box_number",
        )
        .execute(&mut *seed)
        .await?;
        seed.commit().await?;

        let catalogue = async |depot_only| -> TestResult<Vec<market_details::Ware>> {
            let payload = market_details::encode_query(&Query::Catalogue {
                filter: Filter {
                    depot_only,
                    ..Default::default()
                },
                page: 0,
            })
            .map_err(debug)?;
            let bytes = owner
                .market_command(admitted, 1, &payload)
                .await
                .ok_or("Market catalogue reply")?;
            let reply = market_details::decode_reply(&bytes).map_err(debug)?;
            let Reply::Catalogue { items, .. } = reply else {
                return Err(format!("Market catalogue returned {reply:?}").into());
            };
            Ok(items)
        };
        if route == Route::Catalogue {
            let items = catalogue(false).await?;
            let depot = catalogue(true).await?;
            let actual: Vec<_> = cases
                .iter()
                .map(|&(case, definition, _, _, _)| {
                    (
                        case,
                        items
                            .iter()
                            .find(|ware| ware.definition == definition)
                            .map(|ware| ware.depot_units),
                        depot.iter().any(|ware| ware.definition == definition),
                    )
                })
                .collect();
            let expected: Vec<_> = cases
                .iter()
                .map(|&(case, _, _, _, eligible)| (case, Some(eligible), eligible > 0))
                .collect();
            assert_eq!(
                actual, expected,
                "Market catalogue depot units and Depot-only by eligibility case"
            );
        } else {
            let mut command = 1_u64;
            let mut counts = Vec::new();
            for &(case, definition, key, revision, eligible) in &cases {
                let count = catalogue(false)
                    .await?
                    .into_iter()
                    .find(|ware| ware.definition == definition)
                    .ok_or("sale ware missing")?
                    .depot_units;
                counts.push((case, count, eligible));
                // The 101st eligible stack triggers the existing touch-limit refusal
                // before writing any item lines.
                let over_touch_limit = case == "100 touched";
                let amount = if over_touch_limit {
                    101
                } else {
                    u32::try_from(eligible.max(1))?
                };
                let request = MarketRequest {
                    action: 6,
                    definition,
                    offer: [0; 16],
                    amount,
                    price: 1,
                    anonymous: false,
                    page: 0,
                };
                let typed = || crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: key.into(),
                    revision_ref: revision.into(),
                };
                let request = if route == Route::AcceptBuy {
                    let buy = harness
                        .root
                        .commit_market(
                            &authority,
                            &harness.node,
                            peer_fence,
                            CommandRef::new(
                                peer_fence.game_session_id,
                                CommandId::new(command).map_err(debug)?,
                            ),
                            MarketRequest {
                                action: 5,
                                ..request
                            },
                            Some(typed()),
                            0,
                        )
                        .await?;
                    assert_eq!(buy.code, 1, "{case}: open buy offer");
                    MarketRequest {
                        action: 8,
                        definition: 0,
                        offer: buy.offer,
                        price: 0,
                        ..request
                    }
                } else {
                    request
                };
                let before = super::market_fixtures::snapshot(&harness).await?;
                let payload = market::encode_request(request).map_err(debug)?;
                let bytes = owner
                    .market_command(admitted, command, &payload)
                    .await
                    .ok_or("Market write reply")?;
                let reply = market::decode_reply(&bytes).map_err(debug)?;
                let expected_code = if over_touch_limit {
                    8
                } else if eligible > 0 {
                    1
                } else {
                    3
                };
                assert_eq!(reply.code, expected_code, "{case}: settlement");
                if expected_code != 1 {
                    assert_eq!(
                        before,
                        super::market_fixtures::snapshot(&harness).await?,
                        "{case}: refused sale preserves value and custody"
                    );
                }
                if expected_code == 1 && route == Route::CreateSell {
                    let escrow: i64 = sqlx::query_scalar(
                        "SELECT coalesce(sum(i.quantity),0)::bigint
                         FROM game_item_market_escrow_locations e JOIN game_item_instances i USING(item_instance_id,world_id)
                         WHERE e.offer_id=$1",
                    ).bind(Uuid::from_bytes(reply.offer)).fetch_one(&harness.pool).await?;
                    assert_eq!(escrow, i64::from(amount), "{case}: sell placement escrow");
                    let buy = harness
                        .root
                        .commit_market(
                            &authority,
                            &harness.node,
                            peer_fence,
                            CommandRef::new(
                                peer_fence.game_session_id,
                                CommandId::new(command).map_err(debug)?,
                            ),
                            MarketRequest {
                                action: 8,
                                definition: 0,
                                offer: reply.offer,
                                price: 0,
                                ..request
                            },
                            Some(typed()),
                            0,
                        )
                        .await?;
                    assert_eq!(buy.code, 1, "{case}: fulfil from escrow");
                }
                let delivered: i64 = sqlx::query_scalar(
                    "SELECT coalesce(sum(i.quantity),0)::bigint FROM game_item_character_inbox_locations l
                     JOIN game_item_instances i USING(item_instance_id,world_id)
                     WHERE l.character_id=$1 AND i.definition_production_key=$2 AND i.definition_revision_ref=$3",
                ).bind(Uuid::from_bytes(peer)).bind(key).bind(revision).fetch_one(&harness.pool).await?;
                assert_eq!(
                    delivered,
                    if expected_code == 1 {
                        i64::from(amount)
                    } else {
                        0
                    },
                    "{case}: buyer inbox"
                );
                command += 1;
            }
            // The successful read is deliberately held across a later custody/state change.
            let (reference, key, revision) = references.next().ok_or("change reference")?;
            let mut seed = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *seed)
                .await?;
            let fresh: Uuid = sqlx::query_scalar(
                "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                    definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                VALUES (game_character_uuid_v7(),$1,'Item',$2,$3,1,1,game_character_uuid_v7()) RETURNING item_instance_id",
            ).bind(world).bind(key).bind(revision).fetch_one(&mut *seed).await?;
            sqlx::query("INSERT INTO game_item_character_depot_locations VALUES ($1,$2,$3,0,3,1)")
                .bind(fresh)
                .bind(world)
                .bind(character)
                .execute(&mut *seed)
                .await?;
            seed.commit().await?;
            assert!(
                catalogue(false)
                    .await?
                    .iter()
                    .any(|ware| ware.definition == reference.get() && ware.depot_units == 1)
            );
            let mut state = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *state)
                .await?;
            sqlx::query("INSERT INTO game_item_tiers VALUES ($1,1)")
                .bind(fresh)
                .execute(&mut *state)
                .await?;
            state.commit().await?;
            let request = MarketRequest {
                action: 6,
                definition: reference.get(),
                offer: [0; 16],
                amount: 1,
                price: 1,
                anonymous: false,
                page: 0,
            };
            let bytes = owner
                .market_command(
                    admitted,
                    command,
                    &market::encode_request(request).map_err(debug)?,
                )
                .await
                .ok_or("Market reply after state change")?;
            assert_eq!(
                market::decode_reply(&bytes).map_err(debug)?.code,
                3,
                "stale catalogue cannot admit a sale"
            );
            let mismatches: Vec<_> = counts
                .into_iter()
                .filter(|&(_, observed, expected)| observed != expected)
                .collect();
            assert!(
                mismatches.is_empty(),
                "settlement-aligned catalogue stock: {mismatches:?}"
            );
        }

        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED market_catalogue_counts_only_settlement_eligible_stock");
        Ok(())
    })
}

// The mutation seeds a retained attribute or revision on an otherwise plain depot copy.
const CASES: [(&str, u64, Option<&str>); 14] = [
    ("plain", 1, None),
    ("imbued", 0, Some("INSERT INTO game_item_imbuements
        (item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id)
        VALUES ($1,0,0,'fixture-imbuement','fixture-r1',1,1000,game_character_uuid_v7(),game_character_uuid_v7())")),
    ("tier > 0", 0, Some("INSERT INTO game_item_tiers (item_instance_id,tier) VALUES ($1,1)")),
    ("binding", 0, Some("INSERT INTO game_item_bindings (item_instance_id,world_id,character_id,cause)
        SELECT item_instance_id,world_id,character_id,'DAILY_REWARD' FROM game_item_character_depot_locations WHERE item_instance_id=$1")),
    ("key", 0, Some("INSERT INTO game_item_keys (item_instance_id,key_number,minted_transaction_id)
        SELECT item_instance_id,1,minted_transaction_id FROM game_item_instances WHERE item_instance_id=$1")),
    ("text", 0, Some("INSERT INTO game_item_texts (item_instance_id,text,written_at,text_revision)
        VALUES ($1,'fixture text',statement_timestamp(),1)")),
    ("timed state", 0, Some("INSERT INTO game_item_timed_states (item_instance_id,charges,state_revision) VALUES ($1,1,1)")),
    ("item temporal schedule", 0, Some("INSERT INTO game_spell_item_temporal_schedules
        (item_instance_id,source_transaction_id,source_ordinal,duration_millis,expires_at_unix_ms,
         definition_family,definition_production_key,definition_revision,content_digest)
        SELECT item_instance_id,minted_transaction_id,1,1000,1,definition_family,definition_production_key,
            definition_revision_ref,sha256('fixture'::bytea) FROM game_item_instances WHERE item_instance_id=$1")),
    ("field temporal schedule", 0, Some("INSERT INTO game_spell_field_temporal_schedules
        (item_instance_id,source_transaction_id,source_ordinal,source_stage,blocks_movement,blocks_projectile,immovable_block_solid,
         duration_millis,expires_at_unix_ms,definition_family,definition_production_key,definition_revision,content_digest)
        SELECT item_instance_id,minted_transaction_id,1,1,false,false,false,1000,1,definition_family,definition_production_key,
            definition_revision_ref,sha256('fixture'::bytea) FROM game_item_instances WHERE item_instance_id=$1")),
    ("non-empty container", 0, Some("WITH child AS (
        INSERT INTO game_item_instances (item_instance_id,world_id,definition_family,definition_production_key,
            definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        SELECT game_character_uuid_v7(),world_id,definition_family,definition_production_key,
            definition_revision_ref,1,1,game_character_uuid_v7() FROM game_item_instances WHERE item_instance_id=$1
        RETURNING item_instance_id,world_id,minted_transaction_id
        )
        INSERT INTO game_item_container_entries (item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT child.item_instance_id,child.world_id,d.character_id,$1,1,child.minted_transaction_id
        FROM child CROSS JOIN game_item_character_depot_locations d WHERE d.item_instance_id=$1")),
    ("non-empty nested container", 0, Some("WITH child AS (
        INSERT INTO game_item_instances (item_instance_id,world_id,definition_family,definition_production_key,
            definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        SELECT game_character_uuid_v7(),world_id,definition_family,definition_production_key,
            definition_revision_ref,1,1,game_character_uuid_v7() FROM game_item_instances WHERE item_instance_id=$1
        RETURNING item_instance_id,world_id,minted_transaction_id
        )
        INSERT INTO game_item_nested_entries (item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT item_instance_id,world_id,$1,1,minted_transaction_id FROM child")),
    ("other definition revision", 0, Some("UPDATE game_item_instances SET definition_revision_ref='fixture-other-revision'
        WHERE item_instance_id=$1")),
    ("non-live", 0, Some("UPDATE game_item_instances SET lifecycle=2,quantity=0,
        last_transaction_id=game_character_uuid_v7() WHERE item_instance_id=$1")),
    ("escrowed", 0, Some("WITH removed AS (
        DELETE FROM game_item_character_depot_locations WHERE item_instance_id=$1 RETURNING world_id
        )
        INSERT INTO game_item_market_escrow_locations(item_instance_id,world_id,offer_id,ordinal)
        SELECT $1,world_id,game_character_uuid_v7(),1 FROM removed")),
];
