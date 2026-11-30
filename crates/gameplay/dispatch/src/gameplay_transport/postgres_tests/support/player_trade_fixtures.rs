use super::{Dependencies, TestResult, fixture::join_two};

use crate::bestiary_postgres_harness::{self as fixture, CHANNEL, Harness, WORLD, debug, id};

use crate::foundation::{ChannelId, ChannelRuntimeV1, MessageType, WorldId};

use crate::gameplay_transport::{
    SeamRooms,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
        IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command, item_view,
    player_trade::{self as wire, Intent, ResultCode},
    world_spatial_entities::EntityRef,
};

use tokio::{io::AsyncWriteExt, sync::Mutex};

pub(super) fn run_scenario(inspection: bool) -> TestResult {
    run_scenario_with_offer_contention(inspection, false)
}

pub(super) fn run_scenario_with_offer_contention(inspection: bool, offer_contention: bool) -> TestResult {
    run_scenario_with_read_priority(inspection, offer_contention, false, false, false)
}

pub(super) fn run_scenario_with_read_priority(
    inspection: bool,
    offer_contention: bool,
    read_priority: bool,
    contents: bool,
    check_capacity: bool,
) -> TestResult {
    run_trade_scenario(
        inspection,
        offer_contention,
        read_priority.then_some(TradeReadCase::Priority),
        contents,
        check_capacity,
    )
}

#[derive(Clone, Copy)]
pub(super) enum TradeReadCase {
    Priority,
    UnrelatedCancel,
    FrozenReceipt,
    OpenChanged,
    CancelChanged,
    OfferChanged,
    OfferCustodyChanged,
    CounterChanged,
    LookChanged,
    AcceptChanged,
    InspectionChanged,
    ObservationChanged,
    SettlementChanged,
    SettlementInRange,
    SettlementBusy,
    RecoveryChanged,
    ResumeReceipt,
    InventoryChanged,
    OpenBackpackRefresh,
}

pub(super) fn run_trade_read_case(case: TradeReadCase) -> TestResult {
    run_trade_scenario(false, false, Some(case), false, false)
}

fn run_trade_scenario(
    inspection: bool,
    offer_contention: bool,
    read_priority: Option<TradeReadCase>,
    contents: bool,
    check_capacity: bool,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, "player_trade_wire", true)
                    .await
                    .map_err(debug)?;
                let result = scenario(
                    &h,
                    inspection,
                    offer_contention,
                    read_priority,
                    contents,
                    check_capacity,
                )
                .await
                .map_err(|e| e.to_string());
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "trade wire thread panicked")??;
    Ok(())
}

pub(super) async fn seed_trade_backpack(
    pool: &sqlx::PgPool,
    character: [u8; 16],
    bag: u8,
    leaf: u8,
    key: &str,
    quantity: i64,
) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(character.as_slice()).execute(&mut *tx).await?;
    for (item, definition, quantity) in [
        (bag, "oteryn:item.tibia.i2854", 1),
        (leaf, key, quantity),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($5,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(WORLD).as_slice()).bind(definition).bind(quantity).bind(id(120).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(character.as_slice()).bind(id(bag).as_slice()).bind(id(WORLD).as_slice()).bind(id(bag+20).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(character.as_slice()).bind(id(WORLD).as_slice()).bind(id(bag).as_slice()).bind(id(leaf).as_slice()).bind(id(leaf+20).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn scenario(
    h: &Harness,
    inspection: bool,
    offer_contention: bool,
    read_priority: Option<TradeReadCase>,
    contents: bool,
    check_capacity: bool,
) -> TestResult {
    eprintln!("TRADE-WIRE-1: PostgreSQL harness started; two native Fresh admissions");
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut currents = Vec::new();
    let mut players = vec![(60, 63, 70), (61, 64, 71)];
    if matches!(read_priority, Some(TradeReadCase::UnrelatedCancel | TradeReadCase::FrozenReceipt)) {
        players.push((62, 65, 72));
    }
    if matches!(read_priority, Some(TradeReadCase::UnrelatedCancel)) {
        players.push((68, 66, 73));
    }
    for (character, account, session) in players {
        currents.push(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(
                h, character, account, session, now,
            )
            .await?,
        );
    }

    seed_trade_backpack(
        &h.pool,
        *currents[0].commit().character_id().as_bytes(),
        90,
        91,
        if contents {
            "oteryn:item.tibia.i2854"
        } else {
            "oteryn:item.tibia.i3607"
        },
        if contents { 1 } else { 3 },
    )
    .await?;
    seed_trade_backpack(
        &h.pool,
        *currents[1].commit().character_id().as_bytes(),
        92,
        93,
        if contents {
            "oteryn:item.tibia.i2854"
        } else {
            "oteryn:item.tibia.i3604"
        },
        if contents { 1 } else { 3 },
    )
    .await?;

    if contents {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for root in [91u8, 93] {
            for (child, parent, key, quantity, ordinal) in [
                (root + 40, root, "oteryn:item.tibia.i2854", 1i64, 1i64),
                (root + 60, root + 40, "oteryn:item.tibia.i3607", 3, 2),
                (root + 80, root + 40, "oteryn:item.tibia.i2874", 1, 1),
            ] {
                sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($1,'hex')::uuid)")
                    .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(key).bind(quantity).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
                    .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(id(parent).as_slice()).bind(ordinal).execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,7,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(root + 80).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if inspection {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3264','definition-r1',1,1,encode($1,'hex')::uuid)").bind(id(115).as_slice()).bind(id(WORLD).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)").bind(currents[1].commit().character_id().as_bytes().as_slice()).bind(id(WORLD).as_slice()).bind(id(115).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,0,'oteryn:imbuement.strike',$2,3,72000000,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(115).as_slice()).bind(oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION).bind(id(116).as_slice()).bind(id(117).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if matches!(read_priority, Some(TradeReadCase::UnrelatedCancel)) {
        for (current, bag, leaf) in [(&currents[2], 94, 95), (&currents[3], 96, 97)] {
            seed_trade_backpack(
                &h.pool,
                *current.commit().character_id().as_bytes(),
                bag,
                leaf,
                "oteryn:item.tibia.i3607",
                1,
            )
            .await?;
        }
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    for current in &currents {
        use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
        use crate::durability::character_progression::{
            CurrentCharacterGameplayFence, ProgressionInitializationRequest,
        };
        use oteryn_simulation_determinism::{ExactI64, RoundingMode};
        let item = crate::gameplay_transport::item_fence_of(*current).ok_or("item fence")?;
        let context = fixture::context();
        let fence = CurrentCharacterGameplayFence {
            character_id: item.character_id,
            game_session_id: item.game_session_id,
            connection_generation: item.connection_generation,
            character_lease_generation: item.character_lease_generation,
            runtime_scope: item.runtime_scope,
            scope_ownership_generation: item.scope_ownership_generation,
            expected_character_revision: crate::domain::CharacterRevision::new(1).map_err(debug)?,
        };
        h.root
            .initialize_character_progression(
                &recovery,
                &h.node,
                fence,
                ProgressionInitializationRequest {
                    context: context.clone(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                    policy: FiniteProgressionPolicy {
                        context,
                        policy_revision: "policy-1".into(),
                        reward_revision: "reward-1".into(),
                        death_policy_revision: "death-1".into(),
                        declared_difference_revision: "declaration-1".into(),
                        thresholds: [
                            LevelThreshold {
                                level: 1,
                                minimum_experience: ExactI64::new(0),
                            },
                            LevelThreshold {
                                level: 2,
                                minimum_experience: ExactI64::new(100),
                            },
                        ],
                        terminal_exclusive_experience: ExactI64::new(200),
                        death_loss_numerator: 1,
                        death_loss_denominator: 10,
                        death_loss_rounding: RoundingMode::Floor,
                    },
                },
            )
            .await
            .map_err(debug)?;
    }
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    // The build writer requires the same content revision as the durable fixture roots.
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active")?;
    let frame_digest = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let (channel_pin, _, _, _) = pin.into_channel_parts();
    let deps = Dependencies::with_content(
        channel_pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        channel_pin,
    )
    .map_err(debug)?;
    let mut admitted = Vec::new();
    for (i, current) in currents.iter().enumerate() {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                account_id: id(63 + u8::try_from(i)?),
                transport: current.current_transport().ok_or("native transport")?,
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let targets: Vec<_> = runtime
        .visible_entities()
        .players
        .iter()
        .map(|p| EntityRef {
            identity: p.actor.placement_identity(),
            generation: p.generation,
        })
        .collect();
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner { root: &h.root, character: &recovery, holder: &h.node, evidence: &deps.evidence, world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(&[], currents[0].current_runtime_scope(), 1, "policy-1", crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, Some(active))).map_err(debug)?,
        runtime: &runtime, room: &deps.room, door: &deps.door, spells: &deps.spells, achievements: &deps.achievements, imported_charms: &deps.charms }.build();
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&h.pool).await?;
    // This is the ordinary idempotent admission step: temporary holder/commit
    // unavailability must reach real readiness under the existing entry budget.
    let map_budget = crate::gameplay_transport::AdmissionRetryBudget::for_root(
        &admitted[0].game_session_id,
        &h.root,
    );
    let initialize = async {
        map_budget
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await
    };
    let initialized = if offer_contention {
        use crate::gameplay_transport::player_trade::{CheckError, preflight::read_retry};
        let held = read_retry(&h.root, async || {
            h.root.try_acquire_ready().map_err(CheckError::from)
        })
        .await
        .map_err(debug)?;
        assert!(
            !owner.ensure_source_map_initialized().await,
            "the held root must prevent the initial map commit"
        );
        let (initialized, ()) = join_two(initialize, async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            drop(held);
        })
        .await;
        initialized
    } else {
        initialize.await
    };
    assert!(initialized, "real source-map initialization");
    let check_container_preview =
        !contents && !check_capacity && !inspection && !offer_contention && read_priority.is_none();
    for a in &mut admitted {
        owner.admit_loop_training(a).await;
        assert_eq!(a.first_entry, FirstEntryOutcome::Positioned);
        a.continuity.selected_capabilities = SelectedCapabilities::select(
            if contents || check_capacity || check_container_preview {
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
            } else {
                owner.offered_capabilities()
            },
            if contents {
                &[3, 4, 6, 12, 14, 21, 60, 61, 132, 501, 590]
            } else if check_capacity {
                &[4, 6, 21, 60, 508]
            } else if inspection {
                &[4, 6, 21, 60, 132]
            } else if check_container_preview {
                &[4, 6, 21, 37, 60, 62, 601]
            } else {
                &[4, 6, 21, 60]
            },
        )
        .ok_or("selected")?;
        assert!(a.continuity.selected_capabilities.contains(60));
        if contents {
            assert!([12, 14, 61, 501].iter().all(|&id| a.continuity.selected_capabilities.contains(id)));
        }
    }

    if let Some(case) = read_priority {
        return read_priority_case(h, &owner, &admitted, &targets, case).await;
    }

    let (mut server_a, client_a) = tokio::io::duplex(1 << 20);
    let (mut server_b, client_b) = tokio::io::duplex(1 << 20);
    let (start_b, ready_b) = tokio::sync::oneshot::channel();
    let owner_ref = &owner;
    let a_admitted = admitted[0];
    let b_admitted = admitted[1];
    let serving = join_two(
        async move { serve_admitted(&mut server_a, a_admitted, owner_ref, IDLE_LIVENESS).await },
        async move {
            let _ = ready_b.await;
            serve_admitted(&mut server_b, b_admitted, owner_ref, IDLE_LIVENESS).await
        },
    );
    let driving = async {
        let mut a = Peer::open(client_a).await?;
        a.details = contents;
        let a_cap = if check_capacity {
            Some(
                tokio::time::timeout(std::time::Duration::from_secs(7), a.capacity())
                    .await
                    .map_err(|_| "initial capacity for peer A")??,
            )
        } else {
            None
        };
        start_b.send(()).map_err(|_| "start second session")?;
        let mut b = Peer::open(client_b).await?;
        b.details = contents;
        let capacity = if let Some(a_cap) = a_cap {
            let b_cap = tokio::time::timeout(std::time::Duration::from_secs(7), b.capacity())
                .await
                .map_err(|_| "initial capacity for peer B")??;
            Some((
                a_cap,
                b_cap,
                tokio::time::Instant::now() + std::time::Duration::from_secs(4),
            ))
        } else {
            None
        };

        let offer_a = Intent::Offer {
            partner: targets[1],
            item: 2,
        };
        let offer_b = Intent::Offer {
            partner: targets[0],
            item: 2,
        };
        let offered = if offer_contention {
            use crate::gameplay_transport::player_trade::{CheckError, preflight::read_retry};
            let held = read_retry(&h.root, async || {
                h.root.try_acquire_ready().map_err(CheckError::from)
            })
            .await
            .map_err(debug)?;
            let (offered, ()) = join_two(a.trade(offer_a), async move {
                // Model an in-flight background read returning the sole ready holder.
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                drop(held);
            })
            .await;
            offered?
        } else {
            a.trade(offer_a).await?
        };
        assert_eq!(offered, ResultCode::Offered.payload());
        if check_container_preview {
            use oteryn_protocol_oteryn::container_batch::{COMMAND_TYPE_STASH_CONTAINER, Request};
            let payload = Request::Preview {
                source: std::num::NonZeroU64::MIN,
                recursive: true,
            }
            .encode();
            let reply = a.send(a.next, COMMAND_TYPE_STASH_CONTAINER, &payload).await?;
            a.next += 1;
            assert_eq!(reply, (CommandStatus::Rejected, Vec::new()));
            assert!(
                owner.states.player_trades.open(admitted[0].game_session_id),
                "a rejected container preview must leave the live trade open"
            );
        }
        let (_, first, _) = owner
            .trade_observation(admitted[1].game_session_id)
            .await
            .ok_or("partner offer state")?;
        assert!(first.counter.is_none());
        assert!(first.message.ends_with(" wants to trade with you."));
        assert_eq!(b.trade(offer_b).await?, ResultCode::Offered.payload());
        let (_, state, _) = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("ready")?;
        assert_eq!(state.phase, 2);
        assert!(state.message.is_empty());
        assert!(state.own.is_some() && state.counter.is_some());
        let trade_id = state.trade_id.ok_or("trade id")?;
        if let Some((a_cap, b_cap, deadline)) = capacity {
            assert!(b_cap.free > a_cap.free, "B starts with the lighter offer");
            let accepted_b = b.trade(Intent::Accept { trade_id }).await?;
            assert_eq!(accepted_b, ResultCode::Accepted.payload());
            let accepted_a = a.trade(Intent::Accept { trade_id }).await?;
            assert_eq!(accepted_a, ResultCode::Completed.payload());
            let after = tokio::time::timeout_at(deadline, b.capacity())
                .await
                .map_err(|_| "peer B capacity after completed trade")??;
            assert_eq!(after.capacity, b_cap.capacity);
            assert_eq!(
                after.capacity - after.free,
                a_cap.capacity - a_cap.free,
                "the receiving peer's Cap must reflect the heavier offer",
            );
            a.close().await?;
            b.close().await?;
            return Ok::<_, Box<dyn std::error::Error>>(());
        }
        if contents {
            assert!(
                first.contents[1].is_empty(),
                "counter tree stays undisclosed"
            );
            assert_eq!(state.contents.each_ref().map(Vec::len), [4, 4]);
            assert_eq!(
                state.contents[0]
                    .iter()
                    .map(|node| node.parent)
                    .collect::<Vec<_>>(),
                vec![None, Some(0), Some(1), Some(1)]
            );
            a.trade_state(&state).await?;
            let (_, partner_state, _) = owner
                .trade_observation(admitted[1].game_session_id)
                .await
                .ok_or("partner ready")?;
            b.trade_state(&partner_state).await?;
            for peer in [&a, &b] {
                let received = wire::decode_state_negotiated(
                    peer.last_trade.as_deref().ok_or("ready trade bytes")?,
                    true,
                    true,
                )
                .map_err(debug)?;
                assert_eq!(received.own.and_then(|offer| offer.appearance_id).map(|id| id.get()), Some(2854));
                assert_eq!(received.counter.and_then(|offer| offer.appearance_id).map(|id| id.get()), Some(2854));
                assert_eq!(
                    received.contents.each_ref().map(|tree| tree[3].item.appearance_id.map(|id| id.get())),
                    [Some(2874), Some(2874)],
                );
                assert_eq!(
                    received.contents.each_ref().map(|tree| tree[3].item.sub_type),
                    [7, 7],
                );
            }
            let payload = oteryn_protocol_oteryn::inspection::encode_request(
                oteryn_protocol_oteryn::inspection::Request::Trade {
                    counter: true,
                    index: 2,
                },
            )
            .map_err(debug)?;
            let result = a.command(153, &payload).await?;
            let reply = oteryn_protocol_oteryn::inspection::decode_reply(&result).map_err(debug)?;
            assert_eq!(reply.status, 1);
            assert_eq!(reply.items[0].count, 3);
            assert!(!reply.items[0].name.is_empty());
        }

        if inspection {
            use oteryn_protocol_oteryn::inspection::{self as inspect, Request};
            let reply = a
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Player(targets[1])).map_err(debug)?,
                )
                .await?;
            assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 6);
            let reply = a
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Permission {
                        action: 1,
                        target: Some(targets[1]),
                    })
                    .map_err(debug)?,
                )
                .await?;
            assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 7);
            let reply = b
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Permission {
                        action: 6,
                        target: None,
                    })
                    .map_err(debug)?,
                )
                .await?;
            assert_eq!(
                inspect::decode_reply(&reply).map_err(debug)?.requests,
                vec![targets[0]]
            );
            for (action, expected) in [(2, 1), (3, 6), (4, 1), (5, 6)] {
                let target = if action <= 3 { Some(targets[0]) } else { None };
                let reply = b
                    .command(
                        inspect::COMMAND_TYPE_INSPECTION,
                        &inspect::encode_request(Request::Permission { action, target })
                            .map_err(debug)?,
                    )
                    .await?;
                assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 8);
                // A peer's background staff refresh shares the single DB holder.
                // Inspection must keep its reads on the same gameplay lane.
                let (refreshed, reply) = join_two(
                    owner.refresh_staff(b_admitted),
                    a.command(
                        inspect::COMMAND_TYPE_INSPECTION,
                        &inspect::encode_request(Request::Player(targets[1])).map_err(debug)?,
                    ),
                )
                .await;
                assert!(refreshed);
                let reply = reply?;
                let inspected = inspect::decode_reply(&reply).map_err(debug)?;
                assert_eq!(inspected.status, expected);
                if expected == 1 {
                    assert_eq!(inspected.items.len(), 2);
                    assert_eq!(inspected.items[1].slot, 10);
                    assert!(
                        inspected.items[0]
                            .attributes
                            .iter()
                            .any(|(label, value)| label == "Imbuement Slot 1"
                                && value.contains("Powerful Strike")
                                && value.contains("20:00h"))
                    );
                    assert!(
                        inspected.items[0]
                            .attributes
                            .contains(&("Attack".into(), "14".into()))
                    );
                }
            }
            {
                use crate::gameplay_transport::player_trade::{CheckError, preflight::read_retry};
                let held = read_retry(&h.root, async || {
                    h.root.try_acquire_ready().map_err(CheckError::from)
                })
                .await
                .map_err(debug)?;
                // On this current-thread runtime both locks are free before the
                // first poll. Only the deliberately borrowed DB holder can wait.
                {
                    let runtime = owner.runtime.lock().await;
                    let states = owner.states.spell_states.lock().await;
                    drop(states);
                    drop(runtime);
                }
                let mut read = std::pin::pin!(
                    owner.inspection_trade_item(a_admitted, true, 0)
                );
                let first = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(std::future::Future::poll(read.as_mut(), cx))
                })
                .await;
                assert!(
                    first.is_pending(),
                    "busy holder must wait, not hide the current offer: {first:?}"
                );
                drop(held);
                let (instance, definition, count) = read
                    .await
                    .ok_or("current counteroffer after holder return")?;
                assert_eq!(instance, id(93));
                assert_eq!(definition.production_key, "oteryn:item.tibia.i3604");
                assert_eq!(count, 3);
            }
            for (counter, index, expected) in [(false, 0, 1), (true, 0, 1), (true, 1, 2)] {
                let payload =
                    inspect::encode_request(Request::Trade { counter, index }).map_err(debug)?;
                // A peer refresh can own the shared holder while this read begins.
                // It must not turn a current offer into a custody refusal.
                let (refresh, reply) = super::fixture::join_two(
                    owner.refresh_staff(b_admitted),
                    a.command(inspect::COMMAND_TYPE_INSPECTION, &payload),
                )
                .await;
                assert!(refresh, "trade inspection peer refresh");
                let reply = inspect::decode_reply(&reply?).map_err(debug)?;
                assert_eq!(
                    reply.status, expected,
                    "counter={counter} index={index}: {reply:?}"
                );
                if expected == 1 {
                    assert_eq!(reply.items[0].count, 3);
                    assert!(reply.items[0].attributes.iter().any(|(k, _)| k == "Weight"));
                }
            }
            // This new mechanic case ends after its read-only assertions. The original
            // player_trade_postgres test runs every swap/replay/cancellation assertion below.
            a.close().await?;
            b.close().await?;
            return Ok::<_, Box<dyn std::error::Error>>(());
        }

        // Move the partner two cells on Y while the dialog is open. Look must use
        // current authoritative positions, not the positions when offers were made.
        let partner = admitted[1].runtime_actor.ok_or("partner actor")?;
        {
            let mut runtime = runtime.lock().await;
            let observer = runtime
                .read_actor_position(admitted[0].runtime_actor.ok_or("observer actor")?)
                .map_err(debug)?
                .position();
            assert_eq!(
                runtime
                    .read_actor_position(partner)
                    .map_err(debug)?
                    .position(),
                observer
            );
            for _ in 0..2 {
                let p = runtime.read_actor_position(partner).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(
                        p,
                        crate::foundation::MovementLocalPosition {
                            y: p.position().y + 1,
                            ..p.position()
                        },
                    )
                    .map_err(debug)?;
            }
        }
        for (peer, session) in [
            (&mut a, admitted[0].game_session_id),
            (&mut b, admitted[1].game_session_id),
        ] {
            assert_eq!(
                peer.trade(Intent::Look {
                    trade_id,
                    counter_offer: false,
                })
                .await?,
                ResultCode::Offered.payload()
            );
            let own = owner.trade_observation(session).await.ok_or("own look")?.1;
            assert!(
                own.look.contains(" oz."),
                "own offer shows near-only weight"
            );
            peer.trade_state(&own).await?;
        }
        assert_eq!(
            a.trade(Intent::Look {
                trade_id,
                counter_offer: true
            })
            .await?,
            ResultCode::Offered.payload()
        );
        assert_eq!(
            b.trade(Intent::Look {
                trade_id,
                counter_offer: true
            })
            .await?,
            ResultCode::Offered.payload()
        );
        let looked_a = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("own inspection")?
            .1;
        let looked_b = owner
            .trade_observation(admitted[1].game_session_id)
            .await
            .ok_or("partner inspection")?
            .1;
        assert!(!looked_a.look.is_empty() && !looked_b.look.is_empty());
        assert!(
            !looked_a.look.contains(" oz.") && !looked_b.look.contains(" oz."),
            "counter offers at distance two hide near-only weight"
        );
        a.trade_state(&looked_a).await?;
        b.trade_state(&looked_b).await?;
        for _ in 0..2 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(partner).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        y: p.position().y - 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        let (accepted_a, accepted_b) = join_two(
            a.trade(Intent::Accept { trade_id }),
            b.trade(Intent::Accept { trade_id }),
        )
        .await;
        let accepted_a = accepted_a?;
        let accepted_b = accepted_b?;
        assert!(
            (accepted_a == ResultCode::Accepted.payload()
                && accepted_b == ResultCode::Completed.payload())
                || (accepted_b == ResultCode::Accepted.payload()
                    && accepted_a == ResultCode::Completed.payload())
        );
        let completing_peer = if accepted_a == ResultCode::Completed.payload() {
            &mut a
        } else {
            &mut b
        };
        let replay = completing_peer
            .send(completing_peer.next - 1, 78, &[0xff])
            .await?;
        assert_eq!(replay.0, CommandStatus::DuplicateReplay);
        assert_eq!(replay.1, ResultCode::Completed.payload());
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let expected_a = index
            .definition_ref(
                "Item",
                if contents {
                    "oteryn:item.tibia.i2854"
                } else {
                    "oteryn:item.tibia.i3604"
                },
                "definition-r1",
            )
            .ok_or("a item")?;
        let expected_b = index
            .definition_ref(
                "Item",
                if contents {
                    "oteryn:item.tibia.i2854"
                } else {
                    "oteryn:item.tibia.i3607"
                },
                "definition-r1",
            )
            .ok_or("b item")?;
        a.inventory(expected_a).await?;
        b.inventory(expected_b).await?;
        let owners: Vec<(Vec<u8>,Vec<u8>)> = sqlx::query_as("SELECT uuid_send(item_instance_id),uuid_send(character_id) FROM game_item_container_entries WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id")
            .bind(id(91).as_slice()).bind(id(93).as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(
            owners,
            vec![
                (
                    id(91).to_vec(),
                    currents[1].commit().character_id().as_bytes().to_vec()
                ),
                (
                    id(93).to_vec(),
                    currents[0].commit().character_id().as_bytes().to_vec()
                )
            ]
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        // A fresh dialog uses the new inventory handle. Cancellation works from either side.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let handle_a = a.last_inventory.as_ref().ok_or("a inventory")?.entries[0]
            .handle
            .get();
        let handle_b = b.last_inventory.as_ref().ok_or("b inventory")?.entries[0]
            .handle
            .get();
        let offer_a = Intent::Offer {
            partner: targets[1],
            item: handle_a,
        };
        let offer_b = Intent::Offer {
            partner: targets[0],
            item: handle_b,
        };
        for cancel_by_a in [true, false] {
            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
            assert!(
                owner
                    .trade_observation(admitted[0].game_session_id)
                    .await
                    .ok_or("fresh offer")?
                    .1
                    .message
                    .is_empty()
            );
            assert_eq!(
                if cancel_by_a {
                    a.trade(Intent::Cancel).await?
                } else {
                    b.trade(Intent::Cancel).await?
                },
                ResultCode::Cancelled.payload()
            );
        }
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        assert_eq!(b.trade(offer_b).await?, ResultCode::Offered.payload());
        let pair = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("pair")?
            .1
            .trade_id
            .ok_or("pair id")?;
        assert_eq!(
            a.trade(Intent::Accept { trade_id: pair }).await?,
            ResultCode::Accepted.payload()
        );
        // The accepted rule cancels a changed offer, retiring both accepts and the old id.
        assert_eq!(b.trade(offer_b).await?, ResultCode::Stale.payload());
        assert_eq!(
            a.trade(Intent::Accept { trade_id: pair }).await?,
            ResultCode::Stale.payload()
        );
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        assert_eq!(
            owner
                .trade_observation(admitted[0].game_session_id)
                .await
                .ok_or("reserved move source")?
                .1
                .phase,
            1
        );
        let move_selection = item_view::ItemMoveSelection {
            equip_drop: contents,
            container_tree: contents,
            world_interaction: false,
            manual_sort: false,
        };
        for (source, destination) in [
            (u64::MAX, item_view::ItemMoveDestination::MainBackpack),
            (handle_a, item_view::ItemMoveDestination::Container(
                std::num::NonZeroU64::MAX, None,
            )),
        ].into_iter().take(1 + usize::from(contents)) {
            let payload = item_view::encode_item_move_intent_for(
                &item_view::ItemMoveIntent {
                    source: std::num::NonZeroU64::new(source).ok_or("move source")?,
                    destination,
                },
                move_selection,
            ).map_err(debug)?;
            let result = a.command(9, &payload).await?;
            assert_eq!(
                item_view::decode_item_move_result(&result).map_err(debug)?,
                item_view::ItemMoveOutcome::Stale,
            );
            assert!(owner.states.player_trades.open(admitted[0].game_session_id),
                "invalid move must preserve the offer");
        }
        let payload = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
            source: std::num::NonZeroU64::new(handle_a).ok_or("handle")?,
            destination: item_view::ItemMoveDestination::MainBackpack,
        })
        .map_err(debug)?;
        let move_result = a.command(9, &payload).await?;
        assert_eq!(
            item_view::decode_item_move_result(&move_result).map_err(debug)?,
            item_view::ItemMoveOutcome::Moved
        );
        assert!(!owner.states.player_trades.open(admitted[0].game_session_id));
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        if contents {
            let bag = std::num::NonZeroU64::new(handle_a).ok_or("offered bag")?;
            let equip = item_view::encode_item_move_intent_for(
                &item_view::ItemMoveIntent {
                    source: bag,
                    destination: item_view::ItemMoveDestination::Equipment(item_view::EquipmentSlot::Head),
                },
                move_selection,
            ).map_err(debug)?;
            let result = a.command(9, &equip).await?;
            assert_eq!(
                item_view::decode_item_move_result_for(&result, move_selection).map_err(debug)?,
                item_view::ItemMoveOutcome::SlotMismatch,
            );
            assert!(owner.states.player_trades.open(admitted[0].game_session_id));
            let (offered_view, nested) = a.open_container(bag).await?;
            let (_, leaf) = a.open_container(nested).await?;
            let mut payload = item_view::encode_item_move_intent_for(
                &item_view::ItemMoveIntent {
                    source: leaf,
                    destination: item_view::ItemMoveDestination::Container(bag, None),
                },
                move_selection,
            ).map_err(debug)?;
            // Command 9 field 6: split one unit from the offered bag's nested stack.
            payload.extend([0x30, 1]);
            let result = a.command(9, &payload).await?;
            assert_eq!(item_view::decode_item_move_result(&result).map_err(debug)?, item_view::ItemMoveOutcome::Moved);
            assert!(!owner.states.player_trades.open(admitted[0].game_session_id));
            let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(153).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(quantity, 2, "moving a split withdraws the offered subtree");
            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
            let backpack = a.last_inventory.as_ref().and_then(|inventory| inventory.main_backpack)
                .ok_or("trade source backpack")?.handle;
            let (source_view, _) = a.open_container(backpack).await?;
            // Model a visibility observation holding the runtime while awaiting storage.
            let runtime_guard = runtime.lock().await;
            tokio::time::timeout(std::time::Duration::from_secs(1), a.close_container(offered_view))
                .await.map_err(|_| "unrelated close waited for the channel runtime")??;
            drop(runtime_guard);
            let (_, open, _) = owner.trade_observation(admitted[0].game_session_id)
                .await.ok_or("trade after closing the offered bag's view")?;
            assert_eq!(open.phase, 1);
            a.close_container(source_view).await?;
            for (peer, session) in [(&mut a, admitted[0]), (&mut b, admitted[1])] {
                let (_, closed, _) = owner.trade_observation(session.game_session_id)
                    .await.ok_or("trade after closing the source backpack")?;
                assert_eq!((closed.phase, closed.reason), (4, 2));
                peer.trade_state(&closed).await?;
            }
            // Open puts the offered bag into the backpack's view slot and removes
            // the source binding. Both live peers must receive the withdrawal.
            let (source_view, _) = a.open_container(backpack).await?;
            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
            use oteryn_protocol_oteryn::container_tree as tree;
            let replace = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
                handle: bag, replace_view: Some(source_view),
            }).map_err(debug)?;
            let replaced = a.command(tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &replace).await?;
            assert_eq!(tree::decode_container_view_result(&replaced).map_err(debug)?, tree::ContainerViewOutcome::Opened);
            for (peer, session) in [(&mut a, admitted[0]), (&mut b, admitted[1])] {
                let (_, closed, _) = owner.trade_observation(session.game_session_id)
                    .await.ok_or("trade after replacing its source backpack view")?;
                assert_eq!((closed.phase, closed.reason), (4, 2));
                peer.trade_state(&closed).await?;
            }

            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        }
        let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(
            &oteryn_protocol_oteryn::world_object::UseIntent {
                target: oteryn_protocol_oteryn::world_object::UseTarget::Item(
                    std::num::NonZeroU64::new(handle_a).ok_or("offered handle")?,
                ),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            },
        )
        .map_err(debug)?;
        let used = a.send(a.next, 2, &payload).await?;
        a.next += 1;
        assert_eq!(used.0, CommandStatus::Rejected);
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&used.1).map_err(debug)?,
            oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
        );
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        let actor = admitted[1].runtime_actor.ok_or("actor")?;
        let original = runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        for _ in 0..3 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        x: p.position().x + 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        let walked_away = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("walk away cancellation")?
            .1;
        assert_eq!((walked_away.phase, walked_away.reason), (4, 2));
        assert_eq!(a.trade(offer_a).await?, ResultCode::TooFar.payload());
        for _ in 0..3 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        x: p.position().x - 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        assert_eq!(
            runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            original
        );
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        // Logout's pre-fence reads can occupy the root's single holder. An unavailable
        // observation must retain the offered dialog, rather than invent a rejection.
        let before_contention = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("before root contention")?;
        assert_eq!(before_contention.1.phase, 1);
        // Exercise the background refresh at the exact point where the fixture
        // takes a holder to qualify its unavailable-observation path.
        let (refreshed, held) = join_two(owner.staff_refresh(admitted[0]), async {
            let _lane = owner
                .spell_lane
                .acquire()
                .await
                .map_err(|_| "fixture lane unresolved")?;
            crate::gameplay_transport::player_trade::preflight::read_retry(&h.root, async || {
                h.root
                    .try_issue_semantic_pass()
                    .map_err(crate::gameplay_transport::player_trade::CheckError::from)
            })
            .await
            .map_err(debug)
        })
        .await;
        assert!(refreshed);
        let held = held?;
        let during_contention = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("during root contention")?;
        assert_eq!(during_contention, before_contention);
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let logged_out = b.command(23, &[]).await?;
        assert_eq!(
            oteryn_protocol_oteryn::logout::decode_logout_result(&logged_out).map_err(debug)?,
            oteryn_protocol_oteryn::logout::LogoutResult::Accepted
        );
        // Explicit native logout cancels the partner before releasing the lease.
        loop {
            let (_, state, _) = owner
                .trade_observation(admitted[0].game_session_id)
                .await
                .ok_or("after logout")?;
            if state.phase == 4 {
                assert_eq!(state.reason, 2);
                break;
            }
            tokio::task::yield_now().await;
        }
        a.close().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, result) = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        join_two(serving, driving),
    )
    .await?;
    result?;
    if check_capacity {
        return Ok(());
    }
    let markers: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE cause='offline_settlement'), count(*) FILTER (WHERE cause='logout') FROM game_character_training_markers",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        markers,
        (2, i64::from(!inspection)),
        "default training preserves trade; only explicit logout writes its marker"
    );
    if inspection {
        return Ok(());
    }
    let request = owner
        .states
        .player_trades
        .completed_request()
        .ok_or("committed native request")?;
    let restarted = crate::durability::DurabilityRoot::connect_test_runtime(&h.database.url)?;
    assert!(restarted.maintain_ready_once().await?);
    let recovered = restarted
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    assert_eq!(
        restarted
            .reconcile_player_trade(&recovered, request)
            .await?,
        Ok(crate::durability::player_trade::TradeReceipt::AlreadyCommitted)
    );
    for (current, expected) in currents.iter().zip([93, 91]) {
        let character =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
                .map_err(debug)?;
        let backpack = restarted
            .read_character_backpack(&recovered, character)
            .await?
            .ok_or("restart backpack")?;
        assert_eq!(backpack.entries.len(), 1);
        assert_eq!(backpack.entries[0].item.item_instance_id, id(expected));
        assert_eq!(
            backpack.entries[0].item.quantity,
            if contents { 1 } else { 3 }
        );
    }
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_audit_outbox a JOIN game_player_trades t ON t.event_id=a.event_id").fetch_one(&h.pool).await?,1);
    Ok(())
}

// Exercise the real read-only owner under ordinary command reservations. The existing
// scenario above also runs the full TCP ingress, replay and durable exchange path.
async fn read_priority_case(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &[AdmittedSession],
    targets: &[EntityRef],
    case: TradeReadCase,
) -> TestResult {
    use crate::gameplay_transport::session_ingress::SessionCommandStream;
    if matches!(case, TradeReadCase::OpenChanged) {
        let opening = trade_read_with_interleaving(h, owner.trade_open(admitted[0]), async {
            let actor = admitted[0].runtime_actor.ok_or("trade actor")?;
            owner.runtime.lock().await.remove_terminal_session(admitted[0].game_session_id, actor)
                .map_err(debug)?;
            Ok(())
        }).await?;
        assert!(opening.is_none());
        assert!(owner.trade_observation(admitted[0].game_session_id).await.is_none());
        return Ok(());
    }
    for session in admitted {
        let expected = crate::gameplay_transport::character_gameplay_fence::current(
            owner,
            session.game_session_id,
            true,
        )
        .await
        .ok_or("separate canonical fence reads")?;
        let batched = owner
            .current_quest_fence_durable(session.game_session_id)
            .await?
            .ok_or("batched canonical fence")?;
        assert_eq!(
            batched, expected,
            "batch preserves every current generation and revision"
        );
        owner.trade_open(*session).await.ok_or("open trade owner")?;
    }
    let mut streams = [
        SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted[0])
            .ok_or("first command stream")?,
        SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted[1])
            .ok_or("second command stream")?,
    ];
    if matches!(case, TradeReadCase::UnrelatedCancel) {
        let mut stream =
            SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted[2])
                .ok_or("unrelated command stream")?;
        assert_eq!(
            reserved_trade_command(
                owner, admitted[2], &mut stream, 1,
                Intent::Offer { partner: targets[3], item: 2 }, Some(id(95)),
            ).await?,
            ResultCode::Offered,
        );
        let mut blocker = lock_trade_table(&h.pool, "LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE").await?;
        let offer = reserved_trade_command(
            owner, admitted[0], &mut streams[0], 1,
            Intent::Offer { partner: targets[1], item: 2 }, Some(id(91)),
        );
        let mut offer = std::pin::pin!(offer);
        wait_for_trade_read(&h.pool, &mut blocker, offer.as_mut()).await?;
        assert_eq!(
            reserved_trade_command(owner, admitted[2], &mut stream, 2, Intent::Cancel, None).await?,
            ResultCode::Cancelled,
        );
        // Cross the command retry budget while staying inside the database deadline.
        tokio::time::sleep(
            crate::gameplay_transport::COMMAND_HOLDER_WINDOW + std::time::Duration::from_millis(100),
        ).await;
        blocker.rollback().await?;
        assert_eq!(offer.await?, ResultCode::Offered);
        return Ok(());
    }
    if matches!(case, TradeReadCase::OfferCustodyChanged) {
        use crate::gameplay_transport::player_trade::TRADE_READ_PAUSE;
        let pause: std::sync::Arc<[tokio::sync::Notify; 2]> = Default::default();
        let offer = TRADE_READ_PAUSE.scope(std::cell::RefCell::new(Some(pause.clone())),
            reserved_trade_command(owner, admitted[0], &mut streams[0], 1,
                Intent::Offer { item: 2, partner: targets[1] }, Some(id(91))));
        let change = async {
            pause[0].notified().await;
            let _lane = owner.spell_lane_permit().await.ok_or("recipient writer lane")?;
            // Change the recipient's backpack contents after the real Offer
            // owner read both backpacks and before it publishes a record.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
            let moved = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(93).as_slice()).execute(&mut *tx).await?;
            assert_eq!(moved.rows_affected(), 1);
            tx.commit().await?;
            drop(_lane);
            pause[1].notify_one();
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (offer, change) = tokio::time::timeout(std::time::Duration::from_secs(3), join_two(offer, change)).await?;
        change?;
        assert_eq!(offer?, ResultCode::Offered);
        let (_, state, _) = owner.trade_observation(admitted[0].game_session_id)
            .await.ok_or("first Offer projection")?;
        assert_eq!(state.phase, 1, "the freshly published Offer must retain current custody");
        return Ok(());
    }
    if matches!(case, TradeReadCase::OfferChanged) {
        let result = trade_read_with_interleaving(
            h,
            reserved_trade_command(owner, admitted[0], &mut streams[0], 1,
                Intent::Offer { partner: targets[1], item: 2 }, Some(id(91))),
            move_peer_out_of_range(owner, admitted[1], admitted[0]),
        ).await??;
        assert_eq!(result, ResultCode::TooFar);
        assert!(!owner.states.player_trades.open(admitted[0].game_session_id));
        return Ok(());
    }
    assert_eq!(
        trade_read_without_channel_locks(
            h, owner,
            reserved_trade_command(
                owner,
                admitted[0],
                &mut streams[0],
                1,
                Intent::Offer {
                    partner: targets[1],
                    item: 2
                },
                Some(id(91))
            ),
        )
        .await??,
        ResultCode::Offered,
    );
    if matches!(case, TradeReadCase::CancelChanged) {
        let permit = owner.spell_lane.acquire().await.map_err(|_| "fixture lane unresolved")?;
        let cancel = reserved_trade_command(owner, admitted[0], &mut streams[0], 2,
            Intent::Cancel, None);
        let mut cancel = std::pin::pin!(cancel);
        std::future::poll_fn(|context| {
            use std::task::Poll;
            match cancel.as_mut().poll(context) {
                Poll::Pending => Poll::Ready(Ok(())),
                Poll::Ready(_) => Poll::Ready(Err("cancel did not wait for the lane")),
            }
        }).await?;
        let actor = admitted[0].runtime_actor.ok_or("trade actor")?;
        owner.runtime.lock().await.remove_terminal_session(admitted[0].game_session_id, actor)
            .map_err(debug)?;
        drop(permit);
        assert_eq!(cancel.await?, ResultCode::Stale);
        assert!(owner.states.player_trades.open(admitted[0].game_session_id));
        return Ok(());
    }
    // The destination preflight yielded to this offer. Exercise the safe-exit boundary
    // directly while the real peer's offer is open.
    assert!(matches!(
        owner.logout_session_as(admitted[1], true).await,
        Err(oteryn_protocol_oteryn::channel_switch::SwitchLock::Trade)
    ));
    if matches!(case, TradeReadCase::CounterChanged) {
        let result = trade_read_with_interleaving(
            h,
            reserved_trade_command(owner, admitted[1], &mut streams[1], 1,
                Intent::Offer { partner: targets[0], item: 2 }, Some(id(93))),
            async {
                owner.states.player_trades.cancel(admitted[0].game_session_id);
                Ok(())
            },
        ).await??;
        assert_eq!(result, ResultCode::Stale);
        assert!(!owner.states.player_trades.open(admitted[0].game_session_id));
        return Ok(());
    }
    assert_eq!(
        trade_command_handoff(
            &h.root,
            reserved_trade_command(
                owner,
                admitted[1],
                &mut streams[1],
                1,
                Intent::Offer {
                    partner: targets[0],
                    item: 2
                },
                Some(id(93)),
            )
        )
        .await?,
        ResultCode::Offered,
    );
    let (_, state, _) = trade_read_without_channel_locks(
        h, owner, owner.trade_observation(admitted[0].game_session_id),
    ).await?.ok_or("ready trade")?;
    assert_eq!(state.phase, 2);
    let trade_id = state.trade_id.ok_or("trade id")?;
    let cancel = || async {
        owner.states.player_trades.cancel(admitted[1].game_session_id);
        Ok(())
    };
    match case {
        TradeReadCase::LookChanged | TradeReadCase::AcceptChanged => {
            let intent = if matches!(case, TradeReadCase::LookChanged) {
                Intent::Look { trade_id, counter_offer: true }
            } else {
                Intent::Accept { trade_id }
            };
            let result = trade_read_with_interleaving(h,
                reserved_trade_command(owner, admitted[0], &mut streams[0], 2, intent, None),
                cancel(),
            ).await??;
            assert_eq!(result, ResultCode::Stale);
            let (_, state, _) = owner.trade_observation(admitted[0].game_session_id)
                .await.ok_or("closed projection")?;
            assert_eq!((state.phase, state.reason), (4, 2));
            assert!(state.look.is_empty());
            assert_eq!(state.accepted, [false; 2]);
            return Ok(());
        }
        TradeReadCase::InspectionChanged => {
            let reply = trade_read_with_interleaving(
                h,
                owner.inspection_command(
                    admitted[0], 2,
                    oteryn_protocol_oteryn::inspection::Request::Trade { counter: true, index: 0 },
                    None,
                ),
                cancel(),
            ).await?;
            assert_eq!(reply.status, 2);
            assert!(reply.items.is_empty());
            return Ok(());
        }
        TradeReadCase::ObservationChanged => {
            let (_, state, _) = trade_read_with_interleaving(
                h, owner.trade_observation(admitted[0].game_session_id), cancel(),
            ).await?.ok_or("closed projection")?;
            assert_eq!((state.phase, state.reason), (4, 2));
            return Ok(());
        }
        _ => {}
    }
    assert_eq!(
        trade_command_handoff(
            &h.root,
            reserved_trade_command(
                owner,
                admitted[0],
                &mut streams[0],
                2,
                Intent::Look {
                    trade_id,
                    counter_offer: true
                },
                None,
            )
        )
        .await?,
        ResultCode::Offered,
    );
    let (_, looked, _) = owner
        .trade_observation(admitted[0].game_session_id)
        .await
        .ok_or("looked trade")?;
    assert_eq!(looked.phase, 2, "a busy Look must keep the READY dialog");
    assert!(!looked.look.is_empty());
    assert_eq!(
        reserved_trade_command(
            owner,
            admitted[0],
            &mut streams[0],
            3,
            Intent::Accept { trade_id },
            None
        )
        .await?,
        ResultCode::Accepted,
    );
    if matches!(case, TradeReadCase::SettlementChanged | TradeReadCase::SettlementBusy | TradeReadCase::SettlementInRange) {
        let mut blocker = lock_trade_table(&h.pool, "LOCK TABLE game_player_trades IN ACCESS EXCLUSIVE MODE").await?;
        let accept = reserved_trade_command(owner, admitted[1], &mut streams[1], 2,
            Intent::Accept { trade_id }, None);
        let mut accept = std::pin::pin!(accept);
        let pid = wait_for_trade_read(&h.pool, &mut blocker, accept.as_mut()).await?;
        assert!(owner.spell_lane.idle_sequence().is_some());
        if matches!(case, TradeReadCase::SettlementBusy) {
            assert!(sqlx::query_scalar::<_, bool>("SELECT pg_cancel_backend($1)")
                .bind(pid).fetch_one(&h.pool).await?);
            assert_eq!(accept.await?, ResultCode::PartnerBusy);
            blocker.rollback().await?;
            assert!(!owner.states.player_trades.transitioning(admitted[0].game_session_id));
            assert!(owner.states.player_trades.open(admitted[0].game_session_id));
        } else if matches!(case, TradeReadCase::SettlementInRange) {
            let actor = admitted[0].runtime_actor.ok_or("first accepter")?;
            let mut runtime = owner.runtime.lock().await;
            let from = runtime.read_actor_position(actor).map_err(debug)?;
            let to = crate::foundation::MovementLocalPosition {
                x: from.position().x + 1,
                ..from.position()
            };
            runtime.borrow_movement_position().commit_cardinal(from, to).map_err(debug)?;
            drop(runtime);
            blocker.rollback().await?;
            assert_eq!(accept.await?, ResultCode::Completed);
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool).await?, 1);
            return Ok(());
        } else {
            move_peer_out_of_range(owner, admitted[0], admitted[1]).await?;
            blocker.rollback().await?;
            assert_eq!(accept.await?, ResultCode::TooFar);
        }
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(&h.pool).await?, 0);
        return Ok(());
    }
    if matches!(case, TradeReadCase::ResumeReceipt) {
        use crate::gameplay_transport::{connection::ResumeAttempt, session_ingress::CommandAction};
        assert!(matches!(streams[1].begin(2, 1, 1, false), Ok(CommandAction::Execute)));
        assert_eq!(
            owner.trade_command(admitted[1], 2, Intent::Accept { trade_id }, None).await,
            Some(ResultCode::Completed)
        );
        drop(streams);
        let mut lost = admitted[1];
        lost.continuity.next_command_id = 2;
        lost.continuity.server_sequence = 1;
        owner.states.insert_lost(lost).map_err(|_| "publish lost session")?;
        let retry = crate::gameplay_transport::AdmissionRetryBudget::for_root(
            &lost.game_session_id, &h.root,
        );
        let transport = crate::foundation::AuthenticatedTransportRefV1::decode(&id(109)).map_err(debug)?;
        let mut wrote = false;
        // The malformed credential ends the attempt after ingress recovery.
        let _ = owner.resume_lost(&retry, ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: b"",
            transport,
            last_applied_server_sequence: 1,
            supported_capabilities: &[],
        }, &mut wrote).await;
        assert!(owner.states.command_ingress.recover_trade_continuity(&mut lost).is_some());
        assert!(owner.states.command_ingress.resumable(&lost));
        assert_eq!((lost.continuity.next_command_id, lost.continuity.server_sequence), (3, 2));
        assert!(!wrote);
        return Ok(());
    }
    if matches!(case, TradeReadCase::FrozenReceipt | TradeReadCase::RecoveryChanged) {
        use oteryn_protocol_oteryn::creature_push::{CreaturePushDisposition, CreaturePushIntent};

        let mut blocker = lock_trade_table(&h.pool, "LOCK TABLE game_player_trades IN ACCESS EXCLUSIVE MODE").await?;
        {
            let accept = reserved_trade_command(
                owner,
                admitted[1],
                &mut streams[1],
                2,
                Intent::Accept { trade_id },
                None,
            );
            let mut accept = std::pin::pin!(accept);
            let pid = wait_for_trade_read(&h.pool, &mut blocker, accept.as_mut()).await?;
            assert!(sqlx::query_scalar::<_, bool>("SELECT pg_cancel_backend($1)")
                .bind(pid).fetch_one(&h.pool).await?);
        }
        assert!(owner.states.player_trades.transitioning(admitted[1].game_session_id));
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while !h.root.is_ready() {
                h.root.maintain_ready_once().await?;
                tokio::task::yield_now().await;
            }
            Ok::<(), crate::durability::DurabilityError>(())
        }).await??;

        if matches!(case, TradeReadCase::RecoveryChanged) {
            let refresh = owner.trade_observation(admitted[0].game_session_id);
            let mut refresh = std::pin::pin!(refresh);
            wait_for_trade_read(&h.pool, &mut blocker, refresh.as_mut()).await?;
            move_peer_out_of_range(owner, admitted[0], admitted[1]).await?;
            blocker.rollback().await?;
            let (_, state, inventory_changed) = refresh.await.ok_or("reconciled refusal")?;
            assert_eq!((state.phase, state.reason, inventory_changed), (4, 2, false));
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool).await?, 0);
            return Ok(());
        }
        let actor = admitted[2].runtime_actor.ok_or("unrelated actor")?;
        let destination = {
            let runtime = owner.runtime.lock().await;
            let position = runtime.read_actor_position(actor).map_err(debug)?.position();
            owner.wire_position_frame(&runtime)
                .and_then(|frame| frame.project(position))
                .ok_or("unrelated actor position")?
        };
        let refresh = owner.trade_observation(admitted[0].game_session_id);
        let mut refresh = std::pin::pin!(refresh);
        wait_for_trade_read(&h.pool, &mut blocker, refresh.as_mut()).await?;
        let push = tokio::time::timeout(
            std::time::Duration::from_millis(300),
            owner.push_creature_now(actor, admitted[2].game_session_id, CreaturePushIntent {
                target: targets[2],
                destination,
            }),
        ).await;
        assert!(matches!(push, Ok(CreaturePushDisposition::NotPossible)),
            "self-push must reach its normal refusal while the receipt read is blocked: {push:?}");
        blocker.rollback().await?;
        let (_, settled, inventory_changed) = refresh.await.ok_or("reconciled trade")?;
        assert_eq!((settled.phase, settled.reason, inventory_changed), (4, 1, true));
    } else {
        assert_eq!(
            trade_command_handoff(
                &h.root,
                reserved_trade_command(
                    owner,
                    admitted[1],
                    &mut streams[1],
                    2,
                    Intent::Accept { trade_id },
                    None,
                )
            )
            .await?,
            ResultCode::Completed,
        );
    }
    if matches!(case, TradeReadCase::OpenBackpackRefresh) {
        use crate::gameplay_transport::{
            container_view::{ContainerObservation, ContainerViewState, PendingOpen},
            item_view::{ItemKey, SessionItemView},
        };
        let actor = admitted[0].runtime_actor.ok_or("first accepter")?;
        let mut view = SessionItemView::resume(admitted[0].continuity.item_view);
        let mut containers = ContainerViewState::default();
        let key = ItemKey::Instance(id(90));
        let (_, opened) = containers.apply(&mut view, PendingOpen::new_view(key),
            Some(ContainerObservation::Container { parent: None, capacity: 8, entries: Vec::new() }),
        ).map_err(debug)?;
        assert!(opened.is_some());
        let mut blocker = lock_trade_table(&h.pool, "LOCK TABLE game_item_nested_entries IN ACCESS EXCLUSIVE MODE").await?;
        let read = crate::gameplay_transport::loop_move::observe_container(
            owner, actor, admitted[0].item_fence, key,
        );
        let mut read = std::pin::pin!(read);
        wait_for_trade_read(&h.pool, &mut blocker, read.as_mut()).await?;
        let lane = tokio::time::timeout(std::time::Duration::from_millis(300), owner.spell_lane.acquire())
            .await.map_err(|_| "post-trade open backpack read held the Channel lane")?
            .map_err(|_| "unresolved writer")?;
        // Changing the writer sequence while the read is suspended invalidates this refresh.
        drop(lane);
        blocker.rollback().await?;
        assert!(read.await.is_none());
        assert!(owner.trade_inventory_deltas(admitted[0], &mut view, Some(&mut containers)).await.is_some());
        assert_eq!(containers.containers(), vec![key]);
        assert!(owner.runtime.lock().await.player_control_facts(actor, admitted[0].game_session_id).is_ok());
    }
    if matches!(case, TradeReadCase::InventoryChanged) {
        let mut view = crate::gameplay_transport::item_view::SessionItemView::resume(
            admitted[0].continuity.item_view,
        );
        let before = view.continuity();
        let result = trade_read_with_interleaving(h,
            owner.trade_inventory_deltas(admitted[0], &mut view, None),
            async {
                let (revision, _, _) = owner.trade_observation(admitted[0].game_session_id)
                    .await.ok_or("settled projection")?;
                owner.trade_delivered(admitted[0].game_session_id, revision);
                Ok(())
            },
        ).await?;
        assert!(result.is_none());
        assert_eq!(view.continuity(), before);
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(&h.pool)
            .await?,
        1,
        "one atomic exchange"
    );
    Ok(())
}

async fn move_peer_out_of_range(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    partner: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("trade actor")?;
    let mut runtime = owner.runtime.lock().await;
    let partner = runtime.read_actor_position(partner.runtime_actor.ok_or("trade partner")?)
        .map_err(debug)?.position();
    let start = runtime.read_actor_position(actor).map_err(debug)?.position();
    let step = if start.x >= partner.x { 1 } else { -1 };
    for _ in 0..3 {
        let position = runtime.read_actor_position(actor).map_err(debug)?;
        runtime.borrow_movement_position().commit_cardinal(
            position,
            crate::foundation::MovementLocalPosition {
                x: position.position().x + step,
                ..position.position()
            },
        ).map_err(debug)?;
    }
    Ok(())
}

async fn trade_read_with_interleaving<T>(
    h: &Harness,
    read: impl std::future::Future<Output = T>,
    change: impl std::future::Future<Output = TestResult>,
) -> TestResult<T> {
    let mut blocker = lock_trade_table(&h.pool,
        "LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE",
    ).await?;
    let mut read = std::pin::pin!(read);
    wait_for_trade_read(&h.pool, &mut blocker, read.as_mut()).await?;
    change.await?;
    blocker.rollback().await?;
    Ok(read.await)
}

// Wait for PostgreSQL to identify the blocked reader before probing either in-process lock.
async fn trade_read_without_channel_locks<T>(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    read: impl std::future::Future<Output = T>,
) -> TestResult<T> {
    let mut blocker = lock_trade_table(&h.pool, "LOCK TABLE game_durability_reconnect_sessions IN ACCESS EXCLUSIVE MODE").await?;
    let mut read = std::pin::pin!(read);
    wait_for_trade_read(&h.pool, &mut blocker, read.as_mut()).await?;
    assert!(owner.runtime.try_lock().is_ok(), "trade read held the channel runtime");
    assert!(
        owner.spell_lane.idle_sequence().is_some(),
        "trade read held the spell lane"
    );
    blocker.rollback().await?;
    Ok(read.await)
}

pub(super) async fn lock_trade_table<'a>(
    pool: &'a sqlx::PgPool,
    lock: &'static str,
) -> TestResult<sqlx::Transaction<'a, sqlx::Postgres>> {
    let mut blocker = pool.begin().await?;
    sqlx::query(lock)
        .execute(&mut *blocker).await?;
    Ok(blocker)
}

pub(super) async fn wait_for_trade_read<T>(
    pool: &sqlx::PgPool,
    blocker: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    read: std::pin::Pin<&mut impl std::future::Future<Output = T>>,
) -> TestResult<i32> {
    let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut **blocker).await?;
    let blocked = async {
        loop {
            let waiting: Option<i32> = sqlx::query_scalar(
                "SELECT pid FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)) LIMIT 1",
            ).bind(blocker_pid).fetch_optional(pool).await?;
            if let Some(pid) = waiting {
                return Ok::<i32, sqlx::Error>(pid);
            }
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        biased;
        status = tokio::time::timeout(std::time::Duration::from_secs(3), blocked) => Ok(status??),
        _ = read => Err("trade read completed before reaching the blocked relation".into()),
    }
}

async fn reserved_trade_command(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    stream: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    id: u64,
    intent: Intent,
    item: Option<[u8; 16]>,
) -> TestResult<ResultCode> {
    use crate::gameplay_transport::{item_view::ItemKey, session_ingress::CommandAction};
    assert!(matches!(
        stream.begin(id, 1, id - 1, false),
        Ok(CommandAction::Execute)
    ));
    let result = owner
        .trade_command(admitted, id, intent, item.map(ItemKey::Instance))
        .await
        .ok_or("trade command ended without a result")?;
    let frame = oteryn_protocol_oteryn::encode_command_result(
        1,
        id,
        id,
        CommandStatus::Accepted,
        &result.payload(),
    )
    .map_err(debug)?;
    stream
        .terminalize_with(id, &frame, || {
            owner.player_trade_terminalized(admitted.game_session_id, id);
        })
        .ok_or("terminalize trade command")?;
    Ok(result)
}

async fn trade_command_handoff(
    root: &crate::durability::DurabilityRoot,
    command: impl std::future::Future<Output = TestResult<ResultCode>>,
) -> TestResult<ResultCode> {
    use std::{future::Future, task::Poll};
    let held = root.try_issue_background_semantic_pass().map_err(debug)?;
    let command = crate::durability::DurabilityRoot::with_holder_owner(command);
    let mut command = std::pin::pin!(command);
    let first = std::future::poll_fn(|cx| Poll::Ready(command.as_mut().poll(cx))).await;
    assert!(
        first.is_pending(),
        "a busy trade read must await the holder"
    );
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    // The waiting command has not been repolled since the holder returned.
    for _ in 0..16 {
        assert!(matches!(
            root.try_issue_background_semantic_pass(),
            Err(crate::durability::DurabilityError::RootUnavailable)
        ));
    }
    crate::durability::DurabilityRoot::with_background_holder(async {
        // Tick consumers use the ordinary journal/Character checkout, including
        // spawned root work, rather than the explicit monster background API.
        let _observation = root.foreground_demand()?;
        let background = root.clone();
        root.spawn_task(async move {
            assert!(matches!(
                background.try_issue_semantic_pass(),
                Err(crate::durability::DurabilityError::RootUnavailable)
            ));
            Ok::<(), crate::durability::DurabilityError>(())
        })
        .await
        .map_err(debug)??;
        Ok::<(), Box<dyn std::error::Error>>(())
    })
    .await?;
    let result = command.await?;
    root.try_issue_background_semantic_pass()?
        .run(|_, _| Box::pin(async { Ok(()) }))
        .await?;
    Ok(result)
}

struct Peer {
    writer: std::sync::Arc<Mutex<tokio::io::WriteHalf<tokio::io::DuplexStream>>>,
    frames: tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    reader: tokio::task::JoinHandle<()>,
    next: u64,
    last_inventory: Option<item_view::CharacterInventory>,
    last_trade: Option<Vec<u8>>,
    trade_revision: u64,
    details: bool,
    sequence: u64,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Peer {
    async fn open(stream: tokio::io::DuplexStream) -> TestResult<Self> {
        let (mut read, write) = tokio::io::split(stream);
        let writer = std::sync::Arc::new(Mutex::new(write));
        let ack_writer = std::sync::Arc::clone(&writer);
        let (tx, frames) = tokio::sync::mpsc::channel(256);
        // Real peers keep answering liveness even while the other player is deciding.
        let reader = tokio::spawn(async move {
            loop {
                let frame = read_frame(&mut read).await;
                if let Ok(bytes) = &frame
                    && let Ok(envelope) = decode_wire_envelope(bytes)
                    && envelope.message_type() == MessageType::LivenessProbe
                {
                    let ack = oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                        .and_then(|probe| oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0));
                    let Ok(ack) = ack else {
                        break;
                    };
                    if write_frame(&mut *ack_writer.lock().await, &ack)
                        .await
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
                let failed = frame.is_err();
                if tx.send(frame).await.is_err() || failed {
                    break;
                }
            }
        });
        let mut peer = Self {
            writer,
            frames,
            reader,
            next: 1,
            last_inventory: None,
            last_trade: None,
            trade_revision: 1,
            details: false,
            sequence: 0,
        };
        loop {
            let frame = peer.read().await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        Ok(peer)
    }
    async fn read(&mut self) -> TestResult<Vec<u8>> {
        let frame = self.frames.recv().await.ok_or("peer reader ended")??;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.server_sequence() != 0 {
            self.sequence += 1;
            assert_eq!(envelope.server_sequence(), self.sequence);
        }
        Ok(frame)
    }
    async fn capacity(
        &mut self,
    ) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
        loop {
            let frame = self.read().await?;
            if let Some(value) = capacity_frame(&frame, &[4, 6, 21, 60, 508])? {
                return Ok(value);
            }
            self.capture(&frame)?;
        }
    }
    async fn close(&mut self) -> TestResult {
        self.writer.lock().await.shutdown().await?;
        Ok(())
    }
    async fn send(
        &mut self,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut *self.writer.lock().await, &frame).await?;
        loop {
            let frame = self.read().await?;
            let e = decode_wire_envelope(&frame).map_err(debug)?;
            if e.message_type() == MessageType::CommandResult {
                let r = decode_command_result(e.payload()).map_err(debug)?;
                assert_eq!(r.command_id, id);
                return Ok((r.status, r.payload.to_vec()));
            }
            self.capture(&frame)?;
        }
    }
    fn capture(&mut self, frame: &[u8]) -> TestResult {
        let e = decode_wire_envelope(frame).map_err(debug)?;
        if e.message_type() == MessageType::StateDelta {
            let d = decode_state_delta(e.payload()).map_err(debug)?;
            if d.domain_id == wire::STATE_DOMAIN_PLAYER_TRADE {
                assert_eq!(d.base_revision, self.trade_revision);
                assert!(d.new_revision > self.trade_revision);
                self.trade_revision = d.new_revision;
                self.last_trade = Some(d.payload.to_vec());
            }
            if d.domain_id == 9 {
                self.last_inventory =
                    Some(item_view::decode_character_inventory_with_equip_drop(d.payload, self.details).map_err(debug)?);
            }
        }
        Ok(())
    }
    async fn command(&mut self, kind: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
        let r = self.send(self.next, kind, payload).await?;
        self.next += 1;
        assert_eq!(
            r.0,
            CommandStatus::Accepted,
            "command {kind}, id {}, intent {:?}, result {:?}",
            self.next - 1,
            wire::decode_intent(payload),
            r.1
        );
        Ok(r.1)
    }
    async fn open_container(&mut self, handle: item_view::ItemHandle) -> TestResult<(u8, item_view::ItemHandle)> {
        use oteryn_protocol_oteryn::container_tree as tree;
        let payload = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
            handle, replace_view: None,
        }).map_err(debug)?;
        let reply = self.command(tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &payload).await?;
        assert_eq!(tree::decode_container_view_result(&reply).map_err(debug)?, tree::ContainerViewOutcome::Opened);
        loop {
            let frame = self.read().await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    let views = tree::decode_container_views(delta.payload).map_err(debug)?;
                    if let Some(view) = views.views.iter().find(|view| view.container_handle == handle) {
                        return Ok((view.view_id, view.entries.first().ok_or("container child")?.handle));
                    }
                }
            }
            self.capture(&frame)?;
        }
    }
    async fn close_container(&mut self, view_id: u8) -> TestResult {
        use oteryn_protocol_oteryn::container_tree as tree;
        let payload = tree::encode_container_view_intent(&tree::ContainerViewIntent::Close { view_id })
            .map_err(debug)?;
        let reply = self.command(tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &payload).await?;
        assert_eq!(tree::decode_container_view_result(&reply).map_err(debug)?, tree::ContainerViewOutcome::Closed);
        loop {
            let frame = self.read().await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    let views = tree::decode_container_views(delta.payload).map_err(debug)?;
                    assert!(views.views.iter().all(|view| view.view_id != view_id));
                    return Ok(());
                }
            }
            self.capture(&frame)?;
        }
    }

    async fn trade(&mut self, intent: Intent) -> TestResult<Vec<u8>> {
        let r = self
            .command(78, &wire::encode_intent(intent).map_err(debug)?)
            .await?;
        Ok(r)
    }
    async fn trade_state(&mut self, state: &wire::State) -> TestResult {
        let expected = wire::encode_state_negotiated(state, self.details, self.details).map_err(debug)?;
        while self.last_trade.as_ref() != Some(&expected) {
            let frame = self.read().await?;
            self.capture(&frame)?;
        }
        if self.details {
            let decoded =
                wire::decode_state_negotiated(self.last_trade.as_deref().ok_or("trade bytes")?, true, true)
                    .map_err(debug)?;
            let panel = oteryn_dev_client::client_ui::player_trade::PlayerTradePanel {
                selected: true,
                state: Some(decoded),
                ..Default::default()
            };
            assert_eq!(
                panel.state.as_ref().ok_or("retained trade UI")?.contents,
                state.contents
            );
        }
        Ok(())
    }
    async fn inventory(&mut self, definition: std::num::NonZeroU32) -> TestResult {
        while self.last_inventory.as_ref().is_none_or(|i| {
            i.entries
                .first()
                .is_none_or(|e| e.item_definition_ref != definition)
        }) {
            let frame = self.read().await?;
            self.capture(&frame)?;
        }
        Ok(())
    }
}

pub(super) fn capacity_frame(
    frame: &[u8],
    selected: &[u32],
) -> TestResult<Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>> {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
    };
    let envelope = decode_wire_envelope(frame).map_err(debug)?;
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
    if delta.domain_id != 1 || delta.delta_type != 2 {
        return Ok(None);
    }
    let (_, _, sidecar) = decode_world_spatial_entities_delta_with_sidecar(
        delta.payload,
        EntityFields::selected(selected),
    )
    .map_err(debug)?;
    Ok(match sidecar {
        Some(DeltaSidecar::InventoryCapacity(value)) => Some(value),
        _ => None,
    })
}
