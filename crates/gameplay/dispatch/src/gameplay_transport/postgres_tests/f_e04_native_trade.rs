use super::{
    Dependencies, TestResult, fixture::join_two, player_trade_fixtures::seed_trade_backpack,
};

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

use oteryn_dev_client::client_ui::player_trade::{
    Intent as PanelIntent, PlayerTradePanel, PlayerTradeResponse, apply_projection, apply_result,
    request, status_text,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command, item_view,
    player_trade::{self as wire, Intent, ResultCode},
    world_spatial_entities::EntityRef,
};

use tokio::{io::AsyncWriteExt, sync::Mutex};

use std::time::Duration;
use tokio::io::DuplexStream;

#[test]
fn trade_refusals_return_exact_codes_and_preserve_custody() -> TestResult {
    run_case(
        stringify!(trade_refusals_return_exact_codes_and_preserve_custody),
        Case::Refusals,
    )
}

#[test]
fn nested_backpacks_swap_with_mirrored_views_and_single_receipt() -> TestResult {
    run_case(
        stringify!(nested_backpacks_swap_with_mirrored_views_and_single_receipt),
        Case::Exchange,
    )
}

#[test]
fn capacity_loss_after_first_accept_rejects_both_transfers() -> TestResult {
    run_case(
        stringify!(capacity_loss_after_first_accept_rejects_both_transfers),
        Case::Capacity,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Refusals,
    Exchange,
    Capacity,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, "e04_native_trade", true)
                    .await
                    .map_err(debug)?;
                let result = Box::pin(scenario(&h, case))
                    .await
                    .map_err(|error| error.to_string());
                h.cleanup().await.map_err(debug)?;
                result?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok::<_, String>(())
            })
        })?
        .join()
        .map_err(|_| "native trade test thread panicked")??;
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let mut currents = Vec::new();
    let players = [(60, 63, 70), (61, 64, 71), (62, 65, 72)];
    let count = if case == Case::Refusals { 3 } else { 2 };
    for &(character, account, session) in &players[..count] {
        currents.push(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(
                h, character, account, session, now,
            )
            .await?,
        );
    }

    for (current, bag, key) in [
        (&currents[0], 90, "oteryn:item.tibia.i3607"),
        (&currents[1], 92, "oteryn:item.tibia.i3604"),
    ] {
        seed_trade_backpack(
            &h.pool,
            *current.commit().character_id().as_bytes(),
            bag,
            bag + 1,
            if case == Case::Exchange {
                "oteryn:item.tibia.i2854"
            } else {
                key
            },
            if case == Case::Exchange { 1 } else { 3 },
        )
        .await?;
    }
    if case == Case::Exchange {
        seed_contents(&h.pool).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    if case != Case::Refusals {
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
                expected_character_revision: crate::domain::CharacterRevision::new(1)
                    .map_err(debug)?,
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
    }
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;

    let source = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    ));
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            Some(source),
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
    let visible = runtime.visible_entities();
    let mut targets = Vec::new();
    for session in &admitted {
        let actor = session.runtime_actor.ok_or("player actor")?;
        let player = visible
            .players
            .iter()
            .find(|player| player.actor == actor)
            .ok_or("visible player")?;
        targets.push(EntityRef {
            identity: actor.placement_identity(),
            generation: player.generation,
        });
    }
    let runtime = Mutex::new(runtime);
    use crate::gameplay_transport::{
        composed_test_owner::ComposedTestOwner,
        world_required_capabilities::{BoundRequiredCapabilities, offered_for_scope},
    };
    let required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        currents[0].current_runtime_scope(),
        1,
        "policy-1",
        offered_for_scope(false, Some(active)),
    )
    .map_err(debug)?;
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence: &deps.evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities,
        runtime: &runtime,
        room: &deps.room,
        door: &deps.door,
        spells: &deps.spells,
        achievements: &deps.achievements,
        imported_charms: &deps.charms,
    }
    .build();
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&h.pool).await?;

    let map_budget = crate::gameplay_transport::AdmissionRetryBudget::for_root(
        &admitted[0].game_session_id,
        &h.root,
    );
    assert!(
        map_budget
            .retry_until(async || owner.ensure_source_map_initialized().await)
            .await
    );
    for session in &mut admitted {
        owner.admit_loop_training(session).await;
        assert_eq!(session.first_entry, FirstEntryOutcome::Positioned);
        session.continuity.selected_capabilities = if case == Case::Exchange {
            SelectedCapabilities::select(
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[3, 4, 6, 12, 14, 21, 60, 61, 132, 501, 590],
            )
        } else {
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 21, 60])
        }
        .ok_or("trade capability")?;
    }

    let checkpoint = if case == Case::Capacity {
        Some(super::suspended_capacity_fixture::prepare(&h.pool, &owner, admitted[1], true).await?)
    } else {
        None
    };
    let (mut server_a, a) = tokio::io::duplex(1 << 20);
    let (mut server_b, b) = tokio::io::duplex(1 << 20);
    let (start_b, ready_b) = tokio::sync::oneshot::channel();
    let (mut server_c, c) = tokio::io::duplex(1 << 20);
    let (start_c, ready_c) = tokio::sync::oneshot::channel();
    let serving = join_two(
        Box::pin(serve_admitted(
            &mut server_a,
            admitted[0],
            &owner,
            IDLE_LIVENESS,
        )),
        async {
            if ready_b.await.is_ok() {
                Box::pin(serve_admitted(
                    &mut server_b,
                    admitted[1],
                    &owner,
                    IDLE_LIVENESS,
                ))
                .await;
            }
        },
    );
    let owner = &owner;
    let third_peer = async {
        if ready_c.await.is_ok() {
            Box::pin(serve_admitted(
                &mut server_c,
                admitted[2],
                owner,
                IDLE_LIVENESS,
            ))
            .await;
        }
    };
    let driving = async {
        let mut a = a;
        let mut b = b;
        let mut c = c;
        receive(&mut a, MessageType::SnapshotCommit).await?;
        if case == Case::Refusals {
            refuse_offers(&h.pool, &mut a, targets[1]).await?;
        }
        start_b.send(()).map_err(|_| "start peer B")?;
        receive(&mut b, MessageType::SnapshotCommit).await?;
        if case == Case::Refusals {
            start_c.send(()).map_err(|_| "start peer C")?;
            receive(&mut c, MessageType::SnapshotCommit).await?;
            refuse_busy_and_missing_backpack(
                &h.pool,
                &mut a,
                &mut b,
                [targets[0], targets[1], targets[2]],
            )
            .await?;
            c.shutdown().await?;
        } else {
            drop(start_c);
            let peers = [&mut a, &mut b];
            let targets = [targets[1], targets[0]];
            if let Some(checkpoint) = checkpoint {
                capacity_loss(&h.pool, peers, targets, || {
                    owner.seed_pending_imbuement_for_test(admitted[1].game_session_id, checkpoint);
                })
                .await?;
            } else {
                exchange_nested(&h.pool, peers, targets, &runtime, admitted[1]).await?;
            }
        }
        b.shutdown().await?;
        a.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(
            async {
                join_two(serving, third_peer).await;
                Ok(())
            },
            driving
        )
    })
    .await??;
    Ok(())
}

async fn refuse_offers(
    pool: &sqlx::PgPool,
    client: &mut DuplexStream,
    target: EntityRef,
) -> TestResult {
    let before = custody(pool).await?;
    assert_eq!(before.len(), 2);
    let offer = |partner, item| wire::encode_intent(Intent::Offer { partner, item }).map_err(debug);
    let stale = wire::encode_intent(Intent::Accept { trade_id: id(99) }).map_err(debug)?;
    for (index, (payload, status, code)) in [
        (vec![0xff], CommandStatus::Rejected, ResultCode::Rejected),
        (
            offer(target, 2)?,
            CommandStatus::Accepted,
            ResultCode::NotSupported,
        ),
        (
            offer(target, u64::MAX)?,
            CommandStatus::Accepted,
            ResultCode::NotTradeable,
        ),
        (stale, CommandStatus::Accepted, ResultCode::Stale),
    ]
    .into_iter()
    .enumerate()
    {
        let command_id = u64::try_from(index)? + 1;
        command(client, command_id, &payload, status, code).await?;
        assert_eq!(custody(pool).await?, before, "command {command_id}");
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(pool)
                .await?,
            0
        );
    }
    Ok(())
}

async fn refuse_busy_and_missing_backpack(
    pool: &sqlx::PgPool,
    a: &mut DuplexStream,
    b: &mut DuplexStream,
    [target_a, target_b, target_c]: [EntityRef; 3],
) -> TestResult {
    let before = custody(pool).await?;
    let offer = |partner| wire::encode_intent(Intent::Offer { partner, item: 2 }).map_err(debug);
    command(
        a,
        5,
        &offer(target_b)?,
        CommandStatus::Accepted,
        ResultCode::Offered,
    )
    .await?;
    let request = offer(target_c)?;
    command(
        b,
        1,
        &request,
        CommandStatus::Accepted,
        ResultCode::PartnerBusy,
    )
    .await?;
    assert_eq!(custody(pool).await?, before);
    let cancel = wire::encode_intent(Intent::Cancel).map_err(debug)?;
    command(
        b,
        2,
        &cancel,
        CommandStatus::Accepted,
        ResultCode::Cancelled,
    )
    .await?;
    for peer in [a, &mut *b] {
        let closed = trade_projection(peer, 4, false).await?;
        assert_eq!(closed.reason, 2);
        assert_eq!(closed.message, ResultCode::Cancelled.message());
    }
    command(
        b,
        3,
        &request,
        CommandStatus::Accepted,
        ResultCode::NoBackpack,
    )
    .await?;
    // Crystal 201189f8 src/game/game.cpp:5249-5254 rejects owned items.
    let binding = sqlx::query(
        "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause)
         SELECT item_instance_id,world_id,character_id,'STORE_PURCHASE'
         FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(93).as_slice())
    .execute(pool)
    .await?;
    assert_eq!(binding.rows_affected(), 1);
    command(
        b,
        4,
        &offer(target_a)?,
        CommandStatus::Accepted,
        ResultCode::NotTradeable,
    )
    .await?;
    assert_eq!(custody(pool).await?, before);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(pool)
            .await?,
        0
    );
    Ok(())
}

async fn capacity_loss(
    pool: &sqlx::PgPool,
    [a, b]: [&mut DuplexStream; 2],
    targets: [EntityRef; 2],
    expire_capacity: impl FnOnce(),
) -> TestResult {
    let before = custody(pool).await?;
    let items_before = super::antidup::totals(pool).await?["items"].clone();
    for (peer, partner) in [(&mut *a, targets[0]), (&mut *b, targets[1])] {
        let offer = wire::encode_intent(Intent::Offer { partner, item: 2 }).map_err(debug)?;
        command(
            peer,
            1,
            &offer,
            CommandStatus::Accepted,
            ResultCode::Offered,
        )
        .await?;
    }
    let ready_a = trade_projection(a, 2, false).await?;
    let ready_b = trade_projection(b, 2, false).await?;
    let mut panels = active_panels([&ready_a, &ready_b]);
    let accept = wire::encode_intent(Intent::Accept {
        trade_id: ready_b.trade_id.ok_or("ready trade id")?,
    })
    .map_err(debug)?;
    command(b, 2, &accept, CommandStatus::Accepted, ResultCode::Accepted).await?;
    // Crystal 201189f8 src/game/game.cpp:5440-5443 dry-runs capacity for
    // both recipients before removing either offered item.
    expire_capacity();
    let intent = request(&mut panels[0], PanelIntent::Accept).ok_or("client accept intent")?;
    assert_eq!(intent.payload, accept);
    assert!(panels[0].pending);
    let refused = command(
        a,
        2,
        &intent.payload,
        CommandStatus::Accepted,
        ResultCode::NoRoom,
    )
    .await?;
    apply_result(&mut panels[0], &refused);
    assert_eq!(panels[0].feedback, Some(ResultCode::NoRoom.message()));
    assert!(!panels[0].pending);
    assert_eq!(custody(pool).await?, before);
    assert_eq!(super::antidup::totals(pool).await?["items"], items_before);
    for (peer, panel) in [a, b].into_iter().zip(&mut panels) {
        let closed = trade_projection(peer, 4, false).await?;
        assert_eq!(closed.reason, 3);
        assert_panel_reset(panel, &closed);
        assert!(status_text(panel).contains(ResultCode::NoRoom.message()));
    }
    Ok(())
}

async fn seed_contents(pool: &sqlx::PgPool) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (child, parent, definition, quantity) in [
        (95, 91, "oteryn:item.tibia.i2854", 1i64),
        (96, 95, "oteryn:item.tibia.i3607", 3),
        (97, 93, "oteryn:item.tibia.i2854", 1),
        (98, 97, "oteryn:item.tibia.i3604", 5),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($1,'hex')::uuid)")
            .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(definition).bind(quantity).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)")
            .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(id(parent).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn exchange_nested(
    pool: &sqlx::PgPool,
    [a, b]: [&mut DuplexStream; 2],
    targets: [EntityRef; 2],
    runtime: &Mutex<ChannelRuntimeV1>,
    partner: AdmittedSession,
) -> TestResult {
    let before = custody(pool).await?;
    assert_eq!(before.len(), 2);
    let offer = |partner| wire::encode_intent(Intent::Offer { partner, item: 2 }).map_err(debug);
    // Crystal 201189f8 src/game/game.cpp:5229-5234 limits initiation to
    // Chebyshev distance two on the same floor.
    let actor = partner.runtime_actor.ok_or("partner actor")?;
    for _ in 0..3 {
        move_partner(runtime, actor, 1).await?;
    }
    command(
        a,
        1,
        &offer(targets[0])?,
        CommandStatus::Accepted,
        ResultCode::TooFar,
    )
    .await?;
    assert_eq!(custody(pool).await?, before);
    move_partner(runtime, actor, -1).await?;

    // Crystal 201189f8 src/game/game.cpp:5375-5388 sends an invitation before
    // the counteroffer and publishes both offers when the counteroffer arrives.
    command(
        a,
        2,
        &offer(targets[0])?,
        CommandStatus::Accepted,
        ResultCode::Offered,
    )
    .await?;
    let incoming = projection(b, 1).await?;
    assert!(incoming.message.ends_with(" wants to trade with you."));
    assert_eq!(incoming.own, None);
    assert!(incoming.contents[1].is_empty());
    command(
        b,
        1,
        &offer(targets[1])?,
        CommandStatus::Accepted,
        ResultCode::Offered,
    )
    .await?;
    let [view_a, view_b] = [projection(a, 2).await?, projection(b, 2).await?];
    assert_eq!([view_a.partner, view_b.partner], targets.map(Some));
    assert_eq!(view_a.trade_id, view_b.trade_id);
    assert_eq!(view_a.contents[0], view_b.contents[1]);
    assert_eq!(view_a.contents[1], view_b.contents[0]);
    for (tree, appearance, quantity) in [
        (&view_a.contents[0], 3607, 3),
        (&view_a.contents[1], 3604, 5),
    ] {
        assert_eq!(
            tree.iter().map(|entry| entry.parent).collect::<Vec<_>>(),
            [None, Some(0), Some(1)]
        );
        assert_eq!(
            tree[2].item.appearance_id.map(|id| id.get()),
            Some(appearance)
        );
        assert_eq!(tree[2].item.count, quantity);
    }
    let accept = wire::encode_intent(Intent::Accept {
        trade_id: view_a.trade_id.ok_or("trade id")?,
    })
    .map_err(debug)?;
    command(a, 3, &accept, CommandStatus::Accepted, ResultCode::Accepted).await?;
    assert_eq!(custody(pool).await?, before);

    // The Oteryn offer-change rule retires the ready pair and both accepts.
    // Crystal's ready-state guard is in src/game/game.cpp:5358-5365.
    command(
        b,
        2,
        &offer(targets[1])?,
        CommandStatus::Accepted,
        ResultCode::Stale,
    )
    .await?;
    let mut panels = active_panels([&view_a, &view_b]);
    for (peer, panel) in [&mut *a, &mut *b].into_iter().zip(&mut panels) {
        let closed = projection(peer, 4).await?;
        assert_eq!(closed.reason, 4);
        assert_panel_reset(panel, &closed);
        assert!(status_text(panel).contains(ResultCode::Stale.message()));
    }
    command(a, 4, &accept, CommandStatus::Accepted, ResultCode::Stale).await?;
    assert_eq!(custody(pool).await?, before);

    command(
        a,
        5,
        &offer(targets[0])?,
        CommandStatus::Accepted,
        ResultCode::Offered,
    )
    .await?;
    command(
        b,
        3,
        &offer(targets[1])?,
        CommandStatus::Accepted,
        ResultCode::Offered,
    )
    .await?;
    let ready = projection(a, 2).await?;
    let peer_ready = projection(b, 2).await?;
    let mut panels = active_panels([&ready, &peer_ready]);
    assert_eq!(ready.accepted, [false, false]);
    assert_ne!(ready.trade_id, view_a.trade_id);
    let accept = wire::encode_intent(Intent::Accept {
        trade_id: ready.trade_id.ok_or("replacement trade id")?,
    })
    .map_err(debug)?;
    // Crystal 201189f8 src/game/game.cpp:5410-5453 attempts both adds and
    // removes only after both sides accept.
    command(a, 6, &accept, CommandStatus::Accepted, ResultCode::Accepted).await?;
    assert_eq!(custody(pool).await?, before);
    command(
        b,
        4,
        &accept,
        CommandStatus::Accepted,
        ResultCode::Completed,
    )
    .await?;
    for (peer, panel) in [&mut *a, &mut *b].into_iter().zip(&mut panels) {
        let closed = projection(peer, 4).await?;
        assert_eq!(closed.reason, 1);
        assert_panel_reset(panel, &closed);
        let inventory = inventory_delta(peer).await?;
        assert_eq!(inventory.entries.len(), 1);
        assert_eq!(inventory.entries[0].count.get(), 1);
        assert_ne!(inventory.entries[0].handle.get(), 2);
        panel.items.inventory = inventory;
        assert!(status_text(panel).contains("Trade: closed"));
    }
    command(
        b,
        4,
        &accept,
        CommandStatus::DuplicateReplay,
        ResultCode::Completed,
    )
    .await?;
    let mut expected = before;
    let (left, right) = expected.split_at_mut(1);
    std::mem::swap(&mut left[0].1, &mut right[0].1);
    assert_eq!(custody(pool).await?, expected);
    let descendants: Vec<(Vec<u8>, Vec<u8>, i64)> = sqlx::query_as(
        "SELECT uuid_send(e.item_instance_id), uuid_send(e.parent_item_instance_id), i.quantity
         FROM game_item_nested_entries e JOIN game_item_instances i USING (item_instance_id)
         ORDER BY e.item_instance_id LIMIT 5",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(
        descendants,
        [(95, 91, 1), (96, 95, 3), (97, 93, 1), (98, 97, 5)].map(|(child, parent, quantity)| (
            id(child).to_vec(),
            id(parent).to_vec(),
            quantity
        ))
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_audit_outbox a JOIN game_player_trades t ON t.event_id=a.event_id").fetch_one(pool).await?,
        1,
    );
    Ok(())
}

fn active_panels(states: [&wire::State; 2]) -> [PlayerTradePanel; 2] {
    states.map(|state| {
        let mut panel = PlayerTradePanel {
            selected: true,
            ..PlayerTradePanel::default()
        };
        apply_projection(&mut panel, state);
        assert!(panel.show_requested);
        assert_eq!(panel.partner, state.partner);
        panel.offer = state.partner.map(|partner| (partner, 2));
        panel
    })
}

fn assert_panel_reset(panel: &mut PlayerTradePanel, state: &wire::State) {
    apply_projection(panel, state);
    assert_eq!(panel.partner, None);
    assert_eq!(panel.offer, None);
    assert_eq!(panel.state.as_ref(), Some(state));
}

async fn inventory_delta(stream: &mut DuplexStream) -> TestResult<item_view::CharacterInventory> {
    loop {
        let bytes = receive(stream, MessageType::StateDelta).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
            return item_view::decode_character_inventory_with_appearances(
                delta.payload,
                true,
                false,
            )
            .map_err(|error| debug(error).into());
        }
    }
}

async fn move_partner(
    runtime: &Mutex<ChannelRuntimeV1>,
    actor: crate::foundation::ExactActorRef,
    dx: i32,
) -> TestResult {
    let mut runtime = runtime.lock().await;
    let from = runtime.read_actor_position(actor).map_err(debug)?;
    runtime
        .borrow_movement_position()
        .commit_cardinal(
            from,
            crate::foundation::MovementLocalPosition {
                x: from.position().x + dx,
                ..from.position()
            },
        )
        .map_err(debug)?;
    Ok(())
}

async fn projection(stream: &mut DuplexStream, phase: u8) -> TestResult<wire::State> {
    trade_projection(stream, phase, true).await
}

async fn trade_projection(
    stream: &mut DuplexStream,
    phase: u8,
    details: bool,
) -> TestResult<wire::State> {
    loop {
        let bytes = receive(stream, MessageType::StateDelta).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
        if delta.domain_id == wire::STATE_DOMAIN_PLAYER_TRADE {
            let state =
                wire::decode_state_negotiated(delta.payload, details, details).map_err(debug)?;
            if state.phase == phase {
                return Ok(state);
            }
        }
    }
}

async fn command(
    stream: &mut DuplexStream,
    command_id: u64,
    payload: &[u8],
    status: CommandStatus,
    code: ResultCode,
) -> TestResult<PlayerTradeResponse> {
    let frame = encode_client_command(
        1,
        &ClientCommandValue {
            command_id,
            command_type: wire::COMMAND_TYPE_PLAYER_TRADE_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(stream, &frame).await?;
    let reply = receive(stream, MessageType::CommandResult).await?;
    let result = decode_command_result(decode_wire_envelope(&reply).map_err(debug)?.payload())
        .map_err(debug)?;
    assert_eq!(result.command_id, command_id);
    assert_eq!(
        (result.status, result.payload),
        (status, code.payload().as_slice()),
        "command {command_id}"
    );
    Ok(PlayerTradeResponse {
        status: result.status,
        result: wire::decode_result(result.payload).map_err(debug)?,
        state: None,
    })
}

async fn custody(pool: &sqlx::PgPool) -> TestResult<Vec<(Vec<u8>, Vec<u8>, i64)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(e.item_instance_id), uuid_send(e.character_id), i.quantity
         FROM game_item_container_entries e JOIN game_item_instances i USING (item_instance_id)
         WHERE e.item_instance_id IN (encode($1,'hex')::uuid, encode($2,'hex')::uuid)
         ORDER BY e.item_instance_id",
    )
    .bind(id(91).as_slice())
    .bind(id(93).as_slice())
    .fetch_all(pool)
    .await?)
}

async fn receive(stream: &mut DuplexStream, kind: MessageType) -> TestResult<Vec<u8>> {
    loop {
        let bytes = read_frame(stream).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == kind {
            return Ok(bytes);
        }
        if envelope.message_type() == MessageType::LivenessProbe {
            let probe =
                oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload()).map_err(debug)?;
            let ack = oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0).map_err(debug)?;
            write_frame(stream, &ack).await?;
        }
    }
}
