use super::fixture::{Harness, debug, run};
use super::{AdmittedSession, TestResult, reset};
use crate::durability::item_decay_retire::{
    CorpseDecayFence, DecayRetireError, DecayRetireRefusal,
};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{
    item_view::{ItemHandle, ItemMoveIntent},
    world_map::{MapDefinition, MapItem, MapOrigin, WorldMapViewSnapshot},
    world_object::UseDisposition,
};
use oteryn_session::{Session, SessionEvent};
use sqlx::types::Uuid;
use std::{cell::RefCell, collections::BTreeMap, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, DuplexStream};

#[test]
fn corpse_decay_revalidates_a_postponed_deadline() -> TestResult {
    scenario(
        "corpse_decay_revalidates_a_postponed_deadline",
        async |h, owner, admitted| {
            kill(owner, &admitted, "moonstone_miner", 60_000).await?;
            revalidate(h, owner).await
        },
    )
}

#[test]
fn corpse_expiry_removes_open_container_and_map_item_from_connected_client() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario(
        "corpse_expiry_removes_open_container_and_map_item_from_connected_client",
        async |h, owner, admitted| connected_client(h, owner, admitted).await,
    )
}

#[test]
fn corpse_decay_defers_when_schedule_reader_is_busy() -> TestResult {
    scenario(
        "corpse_decay_defers_when_schedule_reader_is_busy",
        async |h, owner, admitted| unavailable(h, owner, admitted, false).await,
    )
}

#[test]
fn corpse_decay_defers_when_the_retirement_write_is_unavailable() -> TestResult {
    scenario(
        "corpse_decay_defers_when_the_retirement_write_is_unavailable",
        async |h, owner, admitted| unavailable(h, owner, admitted, true).await,
    )
}

fn scenario(
    name: &'static str,
    exercise: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, || {
        run(async |admin| case(admin, name, exercise).await)
    })
}

async fn case(
    admin: String,
    name: &str,
    exercise: impl AsyncFnOnce(
        &Harness,
        &mut ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
    ) -> TestResult,
) -> TestResult {
    reset();
    // The pinned content is immutable. Each case builds its own runtime and database.
    static SCENE: std::sync::OnceLock<
        Result<super::srx3_activity_source_fixture::SourceScene, String>,
    > = std::sync::OnceLock::new();
    let scene = SCENE
        .get_or_init(|| {
            super::srx3_soul_war_world_fixture_fixtures::source_world(MovementLocalPosition {
                x: 33615,
                y: 31421,
                floor: 10,
            })
            .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(String::as_str)?;
    let deps = scene.dependencies()?;
    let h = Harness::create_with_admission_seed(admin, "f_i06_decay", false, false).await?;
    let result = async {
        let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        super::srx3_activity_source_fixture::install_scene_rooms(&mut owner, scene);
        super::boss_activity_fixtures::issue_content_and_reset(&h, &scene.pin).await?;
        let mut admitted = deps.admitted;
        super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 250).await?;
        owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("native corpse policies")?
            .install_companion_policies(&mut *owner.runtime.lock().await)
            .map_err(debug)?;
        Box::pin(exercise(&h, &mut owner, admitted)).await
    }
    .await;
    h.cleanup().await?;
    result?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn revalidate(h: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    let (corpse, fence) = {
        let runtime = owner.runtime.lock().await;
        let corpse = runtime
            .visible_corpses()
            .into_iter()
            .next()
            .ok_or("visible corpse")?;
        let fence = CorpseDecayFence {
            runtime_scope: runtime.binding().runtime_scope(),
            scope_ownership_generation: runtime.owner_fence().map_err(debug)?.generation(),
        };
        (corpse, fence)
    };
    let item = corpse.item.item_instance_id;
    let children = owner
        .root
        .read_corpse_contents(owner.character, item)
        .await?
        .ok_or("durable corpse contents")?;
    assert!(!children.is_empty());

    let aged = make_due(h, owner, item).await?;
    let due = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, fence.runtime_scope)
        .await
        .map_err(debug)?;
    let [candidate] = due.corpses.as_slice() else {
        return Err("expected exactly one scheduled corpse".into());
    };
    assert_eq!(candidate.corpse_item_instance_id, item);
    assert!(
        candidate
            .decay_at_unix_ms
            .is_some_and(|deadline| deadline <= due.database_now_unix_ms)
    );
    // Postpone the retirement anchor after selection, keeping the terminal-stage proof.
    set_anchor(h, item, due.database_now_unix_ms + 60_000).await?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("item lane")?;
    let result = owner
        .root
        .retire_decayed_corpse(&permit, owner.character, owner.holder, fence, item)
        .await;
    assert!(
        matches!(
            result,
            Err(DecayRetireError::Refused(DecayRetireRefusal::NotYetDue))
        ),
        "the selected corpse has a future deadline at commit: {result:?}"
    );
    drop(permit);
    assert_eq!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?
            .as_ref(),
        Some(&children),
    );
    assert_eq!(retirements(h).await?, 0);
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_some()
    );

    set_anchor(h, item, aged).await?;
    owner.drain_corpse_deadline_batch(1).await;
    assert_eq!(retirements(h).await?, i64::try_from(children.len())? + 1);
    assert!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?
            .is_none()
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_none()
    );
    Ok(())
}

async fn set_anchor(h: &Harness, item: [u8; 16], anchor: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_item_mint_receipts SET materialized_at=$2 WHERE item_instance_id=$1",
    )
    .bind(Uuid::from_bytes(item))
    .bind(anchor)
    .execute(&mut *tx)
    .await?;
    assert_eq!(updated.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn retirements(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_decay_retire_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn kill(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    species: &str,
    command: u64,
) -> TestResult {
    super::qengine_kill_stories_fixtures::death(
        owner,
        admitted,
        &format!("oteryn:creature.{species}"),
        command,
    )
    .await
}

async fn connected_client(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::{DurabilityError, DurabilityRoot, item_transfer::ItemTransferError};
    use crate::gameplay_transport::connection::AdmissionRefusal;
    use crate::gameplay_transport::{AdmissionRetryBudget, capabilities::SelectedCapabilities};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveOutcome, WorldTilePosition,
    };

    // This direct peer has no Channel maintenance loop. The first ground move
    // would scan the whole pinned map for Cake terrain before returning a result.
    // Populate the source cache before starting the bounded holder retry.
    if !owner.refresh_cake_world_map().await {
        let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, owner.root);
        assert!(
            budget
                .retry_until(async || owner.refresh_cake_world_map().await)
                .await
                && budget.check_deadline().is_ok(),
            "Cake terrain is ready within the retry budget before serving the ground move"
        );
    }

    kill(owner, &admitted, "minotaur_cult_zealot", 60_000).await?;
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("visible corpse")?;
    let children = owner
        .root
        .read_corpse_contents(owner.character, corpse.item.item_instance_id)
        .await?
        .ok_or("durable corpse contents")?;
    assert!(!children.is_empty());
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3031", 7)]).await?;

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12, 15, 18],
    )
    .ok_or("corpse observer capabilities")?;

    let body = &corpse.item;
    let definition = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| {
            index.definition_ref(&body.family, &body.production_key, &body.revision_ref)
        })
        .ok_or("corpse map definition")?;
    let wire = RefCell::new(Vec::new());
    let replay = with_recorded_peer(owner, admitted, &wire, async |mut session| {
        let map = session.world_map_snapshot().ok_or("initial world map")?;
        let before = dynamic_items(&map);
        let body_tile = map
            .tiles
            .iter()
            .find(|tile| {
                tile.position.x == corpse.position.x
                    && tile.position.y == corpse.position.y
                    && tile.position.floor == corpse.position.floor
            })
            .ok_or("corpse tile")?;
        let body_handle = body_tile
            .items
            .iter()
            .find_map(|item| match item.origin {
                MapOrigin::Handle(handle) if item.definition == MapDefinition::Item(definition) => {
                    Some(handle)
                }
                _ => None,
            })
            .ok_or("corpse handle")?;
        let coins = session
            .inventory()
            .ok_or("inventory")?
            .entries
            .first()
            .ok_or("coins")?;
        assert_eq!(coins.count.get(), 7);
        let at = session.world_spatial().actor_position;
        let ground_drop = ItemMoveIntent {
            source: coins.handle,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            }),
        };
        let drop = session.move_item(&ground_drop).await?;
        assert_eq!(drop.outcome, ItemMoveOutcome::Moved);
        let after_drop = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let map = session.world_map_snapshot().ok_or("map after drop")?;
                let items = dynamic_items(&map);
                if items.keys().any(|handle| !before.contains_key(handle)) {
                    return Ok::<_, Box<dyn std::error::Error>>(items);
                }
                session.wait_for_events(Duration::from_secs(5)).await?;
            }
        })
        .await??;
        let added: Vec<_> = after_drop
            .iter()
            .filter(|(handle, _)| !before.contains_key(*handle))
            .collect();
        let [(coins_handle, coins_on_ground)] = added.as_slice() else {
            return Err("expected exactly one ordinary ground item from the drop".into());
        };
        assert_eq!(coins_on_ground.count, 7);

        let panel = open_panel(&mut session, body_handle, children.len()).await?;
        let checkpoint = wire.borrow().len();
        session.take_events();

        let item = corpse.item.item_instance_id;
        // The direct peer and driver share a task, but the expiry sweep is an
        // independent owner. Drive deferred sweeps until the corpse is removed.
        DurabilityRoot::with_holder_owner(async {
            make_due(h, owner, item).await?;
            let budget = AdmissionRetryBudget::for_root(&admitted.game_session_id, owner.root);
            tokio::time::timeout_at(budget.deadline, async {
                let settled = budget
                    .retry_until(async || {
                        owner.drain_corpse_deadline_batch(1).await;
                        owner
                            .runtime
                            .lock()
                            .await
                            .bound_corpse(corpse.identity)
                            .is_none()
                    })
                    .await;
                assert!(
                    settled && budget.check_deadline().is_ok(),
                    "the due corpse is removed before the retry deadline"
                );
                assert_eq!(retirements(h).await?, i64::try_from(children.len())? + 1);
                // Retirement invalidates the peer's Ground view. Its refresh can
                // take the sole holder before this independent verification read.
                let contents = loop {
                    match owner.root.read_corpse_contents(owner.character, item).await {
                        Err(ItemTransferError::Unavailable(DurabilityError::RootNotReady))
                            if budget
                                .retries_unavailable(AdmissionRefusal::Unavailable)
                                .await => {}
                        result => break result?,
                    }
                };
                budget.check_deadline()?;
                assert!(contents.is_none());
                eprintln!("HOLDER_PG connected_client_corpse_expiry");
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await?
        })
        .await?;

        let replay = RetirementRecording {
            checkpoint,
            ground_drop,
            body_handle,
            ordinary: (**coins_handle, **coins_on_ground),
            loot_rows: children.len(),
        };
        observe_retirement(&mut session, panel, &replay).await?;
        Ok(replay)
    })
    .await?;
    replay_retirement(admitted, &wire.into_inner(), &replay).await
}

fn dynamic_items(map: &WorldMapViewSnapshot) -> BTreeMap<ItemHandle, MapItem> {
    map.tiles
        .iter()
        .flat_map(|tile| &tile.items)
        .filter_map(|item| match item.origin {
            MapOrigin::Handle(handle) => Some((handle, *item)),
            _ => None,
        })
        .collect()
}

struct RetirementRecording {
    checkpoint: usize,
    ground_drop: ItemMoveIntent,
    body_handle: ItemHandle,
    ordinary: (ItemHandle, MapItem),
    loot_rows: usize,
}

async fn open_panel(
    session: &mut Session<DuplexStream>,
    handle: ItemHandle,
    loot_rows: usize,
) -> TestResult<oteryn_client_ui::container_tree::ContainerPanel> {
    assert_eq!(
        session.use_item(handle).await?.disposition,
        UseDisposition::Committed
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while session
            .open_container()
            .is_none_or(|view| view.container_handle.is_none())
        {
            session.wait_for_events(Duration::from_secs(5)).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    let open = session.open_container().ok_or("open corpse snapshot")?;
    assert_eq!(open.container_handle, Some(handle));
    assert_eq!(open.entries.len(), loot_rows);
    let mut panel = oteryn_client_ui::container_tree::ContainerPanel::default();
    panel.apply_corpse(open.clone());
    assert_eq!(panel.corpse(), Some(open));
    Ok(panel)
}

async fn observe_retirement(
    session: &mut Session<DuplexStream>,
    mut panel: oteryn_client_ui::container_tree::ContainerPanel,
    recording: &RetirementRecording,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut closed = false;
        let mut removed = false;
        while !(closed && removed) {
            for event in session.wait_for_events(Duration::from_secs(5)).await? {
                match event {
                    SessionEvent::OpenContainer(delta) => {
                        assert_eq!(delta.value, Default::default());
                        panel.apply_corpse(delta.value);
                        closed = true;
                    }
                    SessionEvent::WorldMap(_) => {
                        let map = session.world_map_snapshot().ok_or("retirement map")?;
                        removed = !dynamic_items(&map).contains_key(&recording.body_handle);
                    }
                    _ => {}
                }
            }
        }
        let final_map = dynamic_items(&session.world_map_snapshot().ok_or("final map")?);
        assert_eq!(
            final_map.get(&recording.ordinary.0),
            Some(&recording.ordinary.1)
        );
        assert!(panel.corpse().is_none());
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await
    .map_err(|_| "observer did not receive both final corpse deltas")?
}

async fn replay_retirement(
    admitted: AdmittedSession,
    wire: &[u8],
    recording: &RetirementRecording,
) -> TestResult {
    let (client, mut tape) = tokio::io::duplex(wire.len());
    let (open, retire) = wire.split_at(recording.checkpoint);
    tape.write_all(open).await?;
    let mut session = admit_client(client, admitted).await?;
    let dropped = session.move_item(&recording.ground_drop).await?;
    assert_eq!(
        dropped.outcome,
        oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
    );
    let panel = open_panel(&mut session, recording.body_handle, recording.loot_rows).await?;
    let map = dynamic_items(
        &session
            .world_map_snapshot()
            .ok_or("recorded map before expiry")?,
    );
    assert!(map.contains_key(&recording.body_handle));
    assert_eq!(map.get(&recording.ordinary.0), Some(&recording.ordinary.1));
    session.take_events();
    tape.write_all(retire).await?;
    observe_retirement(&mut session, panel, recording).await
}

async fn admit_client(
    stream: DuplexStream,
    admitted: AdmittedSession,
) -> TestResult<Session<DuplexStream>> {
    let fence = admitted.item_fence.ok_or("observer item fence")?;
    Ok(Session::admit(
        stream,
        oteryn_session::Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: oteryn_protocol_oteryn::CharacterId::decode(
                fence.character_id.as_bytes(),
            )
            .map_err(debug)?,
            admission_material: b"corpse observer fixture",
            client_build_id: "corpse-observer",
            supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?)
}

async fn with_recorded_peer<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    wire: &RefCell<Vec<u8>>,
    drive: impl AsyncFnOnce(Session<DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    use crate::gameplay_transport::{
        connection::{IDLE_LIVENESS, serve_admitted},
        tcp_tls::{read_frame, write_frame},
    };
    use oteryn_protocol_oteryn::{
        MessageType, ServerAcceptedValue, decode_wire_envelope, encode_server_accepted,
    };
    let (stream, client) = tokio::io::duplex(256 * 1024);
    let serve = async {
        let mut stream = RecordingStream { stream, wire };
        let bootstrap = read_frame(&mut stream).await?;
        assert_eq!(
            decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        write_frame(&mut stream, &accepted).await?;
        let _ = serve_admitted(&mut stream, admitted, owner, IDLE_LIVENESS).await;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let drive = async { drive(admit_client(client, admitted).await?).await };
    // The listener scopes each connection separately. A server-held spell
    // lane must not suppress the independent driver's bounded holder wait.
    let serve = crate::durability::DurabilityRoot::with_holder_owner(serve);
    let ((), result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serve, drive)
    })
    .await??;
    Ok(result)
}

struct RecordingStream<'a> {
    stream: DuplexStream,
    wire: &'a RefCell<Vec<u8>>,
}

impl AsyncRead for RecordingStream<'_> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for RecordingStream<'_> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let written =
            std::task::ready!(std::pin::Pin::new(&mut self.stream).poll_write(cx, bytes))?;
        self.wire.borrow_mut().extend_from_slice(&bytes[..written]);
        std::task::Poll::Ready(Ok(written))
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

async fn make_due(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: [u8; 16],
) -> TestResult<i64> {
    let mut tx = h.pool.begin().await?;
    let aged = super::corpse_decay_fixtures::age_past_corpse_retirement(&mut tx, item).await?;
    tx.commit().await?;
    for _ in 0..8 {
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        let terminal_ready: bool =
            sqlx::query_scalar("SELECT game_corpse_terminal_stage_ready($1)")
                .bind(Uuid::from_bytes(item))
                .fetch_one(&h.pool)
                .await?;
        if terminal_ready {
            return Ok(aged);
        }
    }
    Err("item owner did not finish the terminal corpse transform".into())
}

async fn unavailable(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    retire_write: bool,
) -> TestResult {
    kill(owner, &admitted, "moonstone_miner", 60_000).await?;
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("visible corpse")?;
    let item = corpse.item.item_instance_id;
    make_due(h, owner, item).await?;
    let children = owner
        .root
        .read_corpse_contents(owner.character, item)
        .await?
        .ok_or("durable corpse contents")?;
    assert!(!children.is_empty());
    if retire_write {
        // Reject the first retirement receipt inside the real custody transaction.
        sqlx::raw_sql(
            "CREATE FUNCTION fixture_i06_unavailable() RETURNS trigger LANGUAGE plpgsql AS $$
             BEGIN RAISE EXCEPTION 'fixture retirement unavailable' USING ERRCODE='23514'; END $$;
             CREATE TRIGGER fixture_i06_unavailable BEFORE INSERT ON game_item_decay_retire_receipts
             FOR EACH ROW EXECUTE FUNCTION fixture_i06_unavailable()",
        )
        .execute(&h.pool)
        .await?;
        owner.drain_corpse_deadline_batch(2).await;
        sqlx::query("DROP TRIGGER fixture_i06_unavailable ON game_item_decay_retire_receipts")
            .execute(&h.pool)
            .await?;
    } else {
        let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
        owner.drain_corpse_deadline_batch(2).await;
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    }
    super::maintain_ready(owner.root).await?;
    assert_eq!(retirements(h).await?, 0);
    assert_eq!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?
            .as_ref(),
        Some(&children),
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_some()
    );
    owner.drain_corpse_deadline_batch(2).await;
    assert_eq!(retirements(h).await?, i64::try_from(children.len())? + 1);
    assert!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?
            .is_none()
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_none()
    );
    Ok(())
}

#[test]
fn corpse_decay_uses_each_species_stage_keys_and_lifetimes() -> TestResult {
    scenario(
        "corpse_decay_uses_each_species_stage_keys_and_lifetimes",
        async |h, owner, admitted| species_deadlines(h, owner, admitted).await,
    )
}

async fn species_deadlines(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 data/items/items.xml:15416 and :16863 (Mammoth),
    // and :90343–90365 (Moonstone Miner). Each pair is (item ID, duration ms).
    for (command, species, chain) in [
        (
            60_000,
            "mammoth",
            &[(6074, 10_000), (5666, 300_000), (5667, 60_000)][..],
        ),
        (
            60_001,
            "moonstone_miner",
            &[
                (54674, 10_000),
                (54675, 300_000),
                (54676, 300_000),
                (54677, 60_000),
            ][..],
        ),
    ] {
        kill(owner, &admitted, species, command).await?;
        let corpse = owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .into_iter()
            .next()
            .ok_or("visible corpse")?;
        let item = Uuid::from_bytes(corpse.item.item_instance_id);
        let lifetime: i64 = sqlx::query_scalar(
            "SELECT game_corpse_retirement_deadline(item_instance_id) - materialized_at
             FROM game_item_mint_receipts WHERE item_instance_id=$1",
        )
        .bind(item)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            lifetime,
            chain.iter().map(|(_, duration)| duration).sum::<i64>(),
            "{species}"
        );

        let schedules: Vec<(String, String, i64)> = sqlx::query_as(
            "SELECT p.definition_production_key, p.target_production_key,
                    p.expires_at_unix_ms - m.materialized_at
             FROM game_spell_field_temporal_schedules p JOIN game_item_mint_receipts m USING(item_instance_id)
             WHERE p.item_instance_id=$1 AND p.source_transaction_id=m.transaction_id
               AND p.source_ordinal=0 AND p.target_production_key IS NOT NULL ORDER BY p.source_stage",
        ).bind(item).fetch_all(&h.pool).await?;
        let mut elapsed = 0;
        let mut expected = Vec::new();
        for pair in chain.windows(2) {
            let [(source, duration), (target, _)] = pair else {
                return Err("expected successive stages".into());
            };
            elapsed += duration;
            expected.push((
                format!("oteryn:item.tibia.i{source}"),
                format!("oteryn:item.tibia.i{target}"),
                elapsed,
            ));
        }
        assert_eq!(
            schedules, expected,
            "{species}: authored transform deadlines"
        );

        // The final stage is removed by corpse retirement, whose exact lifetime
        // is checked separately from transforms and exercised below.
        for (from, to, boundary) in expected {
            for (age, expected_stage) in [(boundary - 3_000, &from), (boundary, &to)] {
                set_age(h, item, age).await?;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .next_item_deadline_pass_us = 0;
                owner.drain_source_item_deadlines().await;
                let stage: String = sqlx::query_scalar(
                    "SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=$1",
                ).bind(item).fetch_one(&h.pool).await?;
                assert_eq!(&stage, expected_stage, "{species} at age {age}");
            }
        }
        for (age, live) in [(lifetime - 3_000, true), (lifetime, false)] {
            set_age(h, item, age).await?;
            owner.drain_corpse_deadline_batch(1).await;
            let on_ground: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM game_item_ground_locations WHERE item_instance_id=$1)",
            )
            .bind(item)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(on_ground, live, "{species} at age {age}");
        }
    }
    Ok(())
}

async fn set_age(h: &Harness, item: Uuid, age: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH before AS (
            SELECT materialized_at FROM game_item_mint_receipts WHERE item_instance_id=$1
         ), shifted AS (
            UPDATE game_item_mint_receipts SET materialized_at=
              floor(extract(epoch FROM clock_timestamp())*1000)::bigint-$2
            FROM before WHERE item_instance_id=$1
            RETURNING game_item_mint_receipts.materialized_at-before.materialized_at AS delta
         )
         UPDATE game_spell_field_temporal_schedules
         SET expires_at_unix_ms=expires_at_unix_ms+shifted.delta
         FROM shifted WHERE item_instance_id=$1",
    )
    .bind(item)
    .bind(age)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn expiry_racing_loot_leaves_one_destination_across_owner_handoff() -> TestResult {
    scenario(
        "expiry_racing_loot_leaves_one_destination_across_owner_handoff",
        loot_race,
    )
}

async fn loot_race(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::gameplay_transport::connection::UseCommand;
    use oteryn_protocol_oteryn::{
        CommandStatus,
        quick_loot::{
            QuickLootAction, QuickLootRefusal, QuickLootRequest, decode_quick_loot_refusal,
            decode_quick_loot_result, encode_quick_loot_refusal,
        },
    };

    kill(owner, &admitted, "moonstone_miner", 60_000).await?;
    let item = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .first()
        .ok_or("visible corpse")?
        .item
        .item_instance_id;
    let children = owner
        .root
        .read_corpse_contents(owner.character, item)
        .await?
        .ok_or("contents before expiry")?;
    assert!(!children.is_empty());
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let predecessor = admitted.item_fence.ok_or("predecessor item fence")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 60_001,
        item_fence: Some(predecessor),
    };
    let request = QuickLootRequest {
        action: QuickLootAction::Click,
        corpse: Some(item),
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };

    make_due(h, owner, item).await?;
    let (reply, ()) = super::fixture::join_two(
        owner.execute_quick_loot(admitted, command, QuickLootInput::Legacy(request)),
        owner.drain_corpse_deadline_batch(1),
    )
    .await;
    let picked: std::collections::BTreeSet<_> = match reply.as_ref() {
        Some((CommandStatus::Accepted, payload)) => {
            // Lose the first response and repeat the same intent. Its result is immutable.
            let replay = owner
                .execute_quick_loot(admitted, command, QuickLootInput::Legacy(request))
                .await;
            assert_eq!(replay, reply);
            decode_quick_loot_result(payload)
                .map_err(debug)?
                .items
                .into_iter()
                .filter(|entry| entry.accepted)
                .map(|entry| entry.item)
                .collect()
        }
        // Every Quick Loot refusal names its reason.
        Some((CommandStatus::Rejected, payload)) if decode_quick_loot_refusal(payload).is_ok() => {
            Default::default()
        }
        other => return Err(format!("unexpected Quick Loot response: {other:?}").into()),
    };
    assert!(picked.iter().all(|id| {
        children
            .iter()
            .any(|child| child.item.item_instance_id == *id)
    }));

    kill(owner, &admitted, "moonstone_miner", 60_003).await?;
    let waiting = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .find(|corpse| corpse.item.item_instance_id != item)
        .ok_or("second corpse waiting for successor")?
        .item
        .item_instance_id;
    let waiting_children = owner
        .root
        .read_corpse_contents(owner.character, waiting)
        .await?
        .ok_or("second corpse contents")?;
    assert!(!waiting_children.is_empty());
    make_due(h, owner, waiting).await?;
    let (_, successor) =
        super::corpse_decay_fixtures::restart_rat_session(owner, h, admitted.game_session_id)
            .await?;
    assert_eq!(
        successor.scope_ownership_generation.get(),
        predecessor.scope_ownership_generation.get() + 1
    );
    super::journal_inventory::runtime_role(owner.root).await?;

    let old_scope = CorpseDecayFence {
        runtime_scope: predecessor.runtime_scope,
        scope_ownership_generation: predecessor.scope_ownership_generation,
    };
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("successor item lane")?;
    let stale_retirement = owner
        .root
        .retire_decayed_corpse(&permit, owner.character, owner.holder, old_scope, waiting)
        .await;
    assert!(
        matches!(stale_retirement, Err(DecayRetireError::AuthorityRejected)),
        "{stale_retirement:?}"
    );
    drop(permit);
    assert_eq!(
        owner
            .root
            .read_corpse_contents(owner.character, waiting)
            .await?
            .as_ref(),
        Some(&waiting_children),
    );

    let old = owner
        .execute_quick_loot(
            admitted,
            UseCommand {
                command_id: 60_002,
                ..command
            },
            QuickLootInput::Legacy(request),
        )
        .await;
    assert_eq!(
        old,
        Some((
            CommandStatus::Rejected,
            encode_quick_loot_refusal(QuickLootRefusal::Stale)
        )),
        "the predecessor actor is stale"
    );
    owner.drain_corpse_deadline_batch(2).await;
    owner.drain_corpse_deadline_batch(2).await;

    assert!(
        owner
            .root
            .read_corpse_contents(owner.character, item)
            .await?
            .is_none()
    );
    let expected = children.len() - picked.len() + waiting_children.len() + 2;
    assert_eq!(retirements(h).await?, i64::try_from(expected)?);
    let successor_retirements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_decay_retire_receipts
         WHERE corpse_item_instance_id=$1 AND fence_scope_ownership_generation=$2::text::numeric",
    )
    .bind(Uuid::from_bytes(waiting))
    .bind(successor.scope_ownership_generation.get().to_string())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        successor_retirements,
        i64::try_from(waiting_children.len())? + 1
    );
    for child in children {
        let id = child.item.item_instance_id;
        let custody: (i16, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT i.lifecycle,i.quantity,
               (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=$1),
               (SELECT count(*) FROM game_item_corpse_container_entries WHERE item_instance_id=$1),
               (SELECT count(*) FROM game_item_decay_retire_receipts WHERE item_instance_id=$1)
             FROM game_item_instances i WHERE i.item_instance_id=$1",
        )
        .bind(Uuid::from_bytes(id))
        .fetch_one(&h.pool)
        .await?;
        let expected = if picked.contains(&id) {
            (1, i64::from(child.item.quantity), 1, 0, 0)
        } else {
            (2, 0, 0, 0, 1)
        };
        assert_eq!(
            custody,
            expected,
            "terminal custody of {}",
            Uuid::from_bytes(id)
        );
    }
    Ok(())
}

#[test]
fn corpse_decay_batch_does_not_cross_scope_handoff() -> TestResult {
    scenario(
        "corpse_decay_batch_does_not_cross_scope_handoff",
        batch_handoff,
    )
}

async fn batch_handoff(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    for id in 60_000..60_002 {
        kill(owner, &admitted, "moonstone_miner", id).await?;
    }
    let (scope, generation, corpses) = {
        let runtime = owner.runtime.lock().await;
        (
            runtime.binding().runtime_scope(),
            runtime.owner_fence().map_err(debug)?.generation(),
            runtime.visible_corpses(),
        )
    };
    assert_eq!(corpses.len(), 2);
    for corpse in corpses {
        make_due(h, owner, corpse.item.item_instance_id).await?;
    }
    let due = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, scope)
        .await
        .map_err(debug)?;
    let [first, waiting] = due.corpses.as_slice() else {
        return Err("expected two due corpses for the batch".into());
    };
    for candidate in [first, waiting] {
        assert!(
            candidate
                .decay_at_unix_ms
                .is_some_and(|deadline| deadline <= due.database_now_unix_ms)
        );
    }
    let first = Uuid::from_bytes(first.corpse_item_instance_id);
    let waiting = waiting.corpse_item_instance_id;
    let waiting_contents = owner
        .root
        .read_corpse_contents(owner.character, waiting)
        .await?
        .ok_or("waiting corpse contents")?;
    assert!(!waiting_contents.is_empty());

    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_item_decay_retire_receipts IN SHARE MODE")
        .execute(&mut *blocker)
        .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let mut successor = owner.clone();
    let handoff = async {
        // The batch has captured the predecessor fence when its first write waits in PG.
        until(async || {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&h.pool)
            .await
        })
        .await?;
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime.owner_fence().map_err(debug)?.generation(),
            generation
        );
        blocker.rollback().await?;

        // Let the first corpse commit with the old fence while its publication
        // queues for the runtime mutex. Queue the successor behind publication.
        until(async || {
            sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_item_decay_retire_receipts
                WHERE item_instance_id=$1 AND corpse_item_instance_id=$1)",
            )
            .bind(first)
            .fetch_one(&h.pool)
            .await
        })
        .await?;
        tokio::time::timeout(Duration::from_secs(5), async {
            while !owner.root.is_ready() {
                super::maintain_ready(owner.root).await?;
                tokio::task::yield_now().await;
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await??;
        let replace = super::corpse_decay_fixtures::restart_channel_owner(&mut successor, h);
        let release = async {
            until(async || {
                sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_durability_admission_runtime_guards
                    WHERE ownership_generation=$1::text::numeric AND ready)",
                )
                .bind((generation.get() + 1).to_string())
                .fetch_one(&h.pool)
                .await
            })
            .await?;
            drop(runtime);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (actor, ()) = tokio::try_join!(replace, release)?;
        assert_eq!(actor.scope_generation().get(), generation.get() + 1);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), handoff) = tokio::time::timeout(
        Duration::from_secs(20),
        super::fixture::join_two(owner.drain_corpse_deadline_batch(2), handoff),
    )
    .await?;
    handoff?;

    assert_eq!(
        successor
            .root
            .read_corpse_contents(successor.character, waiting)
            .await?
            .as_ref(),
        Some(&waiting_contents),
        "the predecessor batch must leave the second corpse for a new sweep",
    );
    successor.drain_corpse_deadline_batch(2).await;
    assert!(
        successor
            .root
            .read_corpse_contents(successor.character, waiting)
            .await?
            .is_none()
    );
    let generation_used: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT fence_scope_ownership_generation::text FROM game_item_decay_retire_receipts
         WHERE corpse_item_instance_id=$1",
    ).bind(Uuid::from_bytes(waiting)).fetch_all(&h.pool).await?;
    assert_eq!(generation_used, [(generation.get() + 1).to_string()]);
    Ok(())
}

async fn until(mut predicate: impl AsyncFnMut() -> Result<bool, sqlx::Error>) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !predicate().await? {
            tokio::task::yield_now().await;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await??;
    Ok(())
}
