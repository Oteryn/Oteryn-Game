//! MINING-1 PostgreSQL qualification through the production USE dispatcher.
use crate::bestiary_postgres_harness as postgres_fixture;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{
    ChannelId, ChannelRuntimeV1, ExactActorRef, GameSessionId, NodeId, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, SessionContinuity, UseCommand,
    UseOutcome,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use postgres_fixture::{Harness, TestResult, configured_admin, debug, id, item_fence};
use std::cell::Cell;
use std::time::Duration;
use tokio::sync::Mutex;

#[path = "mining/fixture.rs"]
pub(super) mod fixture;
#[path = "mining/full_backpack.rs"]
mod full_backpack;
#[path = "mining/restart.rs"]
mod restart;
#[path = "mining/wire.rs"]
mod wire;

#[test]
fn mining_pick_refining_commits_and_replays_through_real_wire_on_postgres() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            postgres_fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(fixture::scenario(admin, false))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "mining e2e panicked")?
        .map_err(Into::into)
}

thread_local! {
    // I12: the first inventory read after a committed refine cannot be encoded by domain 9.
    static PROJECTION_RETRY: Cell<bool> = const { Cell::new(false) };
    static REJECT_NEXT_PROJECTION: Cell<bool> = const { Cell::new(false) };
    static REJECTED_PROJECTIONS: Cell<usize> = const { Cell::new(0) };
}

#[test]
fn i12_pick_refine_retries_inventory_after_committed_reply_postgres() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            PROJECTION_RETRY.set(true);
            postgres_fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(fixture::scenario(admin, false))
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "mining projection retry panicked")?
        .map_err(Into::into)
}

struct WireOwner<'a, 'b, 'f, 's>(&'a ComposedFreshAdmission<'b, 'f, 's>);
impl FreshAdmissionAuthority for WireOwner<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.0.session_commands()
    }
    async fn observe(
        &self,
        actor: ExactActorRef,
    ) -> Option<crate::gameplay_transport::world_spatial::WorldSpatialObservation> {
        self.0.observe(actor).await
    }
    async fn admit(
        &self,
        _: crate::gameplay_transport::connection::FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, crate::gameplay_transport::connection::AdmissionRefusal> {
        Err(crate::gameplay_transport::connection::AdmissionRefusal::Unavailable)
    }
    async fn observe_character_inventory(
        &self,
        _: ExactActorRef,
        _: GameSessionId,
    ) -> Option<crate::gameplay_transport::item_view::InventoryItems> {
        let bag = self
            .0
            .root
            .read_character_backpack(self.0.character, item_fence().ok()?.character_id)
            .await
            .ok()?;
        let runtime = self.0.runtime.lock().await;
        let index = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.0.active_generation,
        )?;
        let mut observed =
            crate::gameplay_transport::item_view::inventory_from_backpack(bag.as_ref(), |d| {
                crate::gameplay_transport::item_ref_admission::definition_ref(index, d)
            })?;
        if REJECT_NEXT_PROJECTION.replace(false) {
            // A repeated item cannot be encoded by domain 9.
            observed.entries.extend_from_within(..);
            REJECTED_PROJECTIONS.set(REJECTED_PROJECTIONS.get() + 1);
        }
        Some(observed)
    }
    async fn observe_character_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<Vec<(
        oteryn_protocol_oteryn::item_view::EquipmentSlot,
        crate::gameplay_transport::item_view::ViewItem,
    )>> {
        self.0.observe_character_equipment(actor, session).await
    }
    async fn observe_world_map(
        &self,
        actor: ExactActorRef,
        view: &mut crate::gameplay_transport::world_map::SessionMapView,
        items: &mut crate::gameplay_transport::item_view::SessionItemView,
    ) -> Option<Result<
        Option<crate::gameplay_transport::world_map::MapUpdate>,
        crate::gameplay_transport::world_map::MapViewError,
    >> {
        self.0.observe_world_map(actor, view, items).await
    }
    async fn observe_container(
        &self,
        actor: ExactActorRef,
        fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        target: ItemKey,
    ) -> Option<crate::gameplay_transport::container_view::ContainerObservation> {
        self.0.observe_container(actor, fence, target).await
    }
    async fn use_pick(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
        target: Option<ItemKey>,
    ) -> Option<UseOutcome> {
        let outcome = self
            .0
            .use_pick(actor, command, intent, source, target)
            .await?;
        if PROJECTION_RETRY.get() && outcome.disposition == UseDisposition::Committed {
            REJECT_NEXT_PROJECTION.set(true);
        }
        Some(outcome)
    }
}

async fn run(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    index: &ItemDefinitionIndex,
    lost_ack: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseTarget, encode_item_use_intent, encode_use_item_intent,
    };
    use std::num::NonZeroU64;
    let selected = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 11, 12, 14, 15, 18],
    )
    .expect("bundle capabilities");
    assert!(selected.contains(11) && selected.contains(15));
    let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
        harness.root.clone(),
    )
    .current_session(session)
    .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("mining item fence")?;
    let admitted = AdmittedSession {
        game_session_id: session,
        world_id: owner.world_id,
        channel_id: owner.channel_id,
        runtime_actor: Some(actor),
        first_entry: FirstEntryOutcome::Positioned,
        controller: Some(crate::gameplay_transport::connection::ControllerBinding {
            transport: current.current_transport().ok_or("mining controller")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            selected_capabilities: selected,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(fence),
    };
    if PROJECTION_RETRY.get() {
        return wire::projection_retry(owner, harness, admitted, index).await;
    }
    let pick = index
        .definition_ref(
            "Item",
            "oteryn:item.tibia.i3456",
            index
                .revision("oteryn:item.tibia.i3456")
                .expect("pick revision"),
        )
        .expect("pick index");
    let intent = UseIntent {
        target: UseTarget::ItemByDefinition(pick),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(
            NonZeroU64::new(4).expect("stone handle"),
        )),
        use_with_position: None,
    };
    let bag_index = index
        .definition_ref(
            "Item",
            "oteryn:item.tibia.i2854",
            index
                .revision("oteryn:item.tibia.i2854")
                .expect("bag revision"),
        )
        .expect("bag index");
    let wrong_tool = UseIntent {
        target: UseTarget::ItemByDefinition(bag_index),
        ..intent.clone()
    };
    let wrong_target = UseIntent {
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(5).expect("pick target"))),
        ..intent.clone()
    };
    // main=1, outer=2, inner=3, stone=4, pick=5 (newest entry first).
    let payloads = [
        encode_use_item_intent(NonZeroU64::new(2).expect("outer")),
        encode_use_item_intent(NonZeroU64::new(3).expect("inner")),
        encode_item_use_intent(&wrong_tool).map_err(debug)?,
        encode_item_use_intent(&wrong_target).map_err(debug)?,
        encode_item_use_intent(&intent).map_err(debug)?,
    ];
    full_backpack::set(harness, index, true).await?;
    let full = owner
        .use_pick(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: Some(fence),
            },
            intent.clone(),
            Some(ItemKey::Instance(id(100))),
            Some(ItemKey::Instance(id(110))),
        )
        .await
        .expect("full refusal");
    assert_eq!(full.disposition, UseDisposition::Full);
    assert_eq!(harness.count("game_pick_refinements").await?, 0);
    full_backpack::set(harness, index, false).await?;
    if lost_ack {
        crate::gameplay_transport::mining::test_faults::lose_next_ack();
    }
    let (results, retained) = wire::exchange(owner, admitted, &payloads).await?;
    let expected = if lost_ack {
        &[
            UseDisposition::Committed,
            UseDisposition::Committed,
            UseDisposition::NothingToUse,
            UseDisposition::NothingToUse,
        ][..]
    } else {
        &[
            UseDisposition::Committed,
            UseDisposition::Committed,
            UseDisposition::NothingToUse,
            UseDisposition::NothingToUse,
            UseDisposition::Committed,
        ][..]
    };
    assert_eq!(results, expected);
    assert_eq!(retained.continuity.next_command_id, 6);
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    if lost_ack {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::session_ingress::UseReceipt;

        let reference = CommandRef::new(session, CommandId::new(5).map_err(debug)?);
        let ingress = &owner.states.command_ingress;
        assert!(ingress.pending_reconciliation(reference));
        let (pending, original, receipt) = ingress
            .pending_use_receipt(retained.game_session_id, retained.item_fence)
            .flatten()
            .ok_or("one outstanding mining-pick receipt")?;
        assert_eq!(pending, reference);
        assert_eq!(original, payloads[4]);
        assert!(matches!(receipt, UseReceipt::MiningPick { .. }));
        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(retained, Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
        let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
            owner,
            retained,
            reference,
            2,
            &payloads[4],
            admitted.continuity.server_sequence,
        )
        .await?;
        assert_eq!(resumed.continuity.next_command_id, 6);
        assert!(!ingress.pending_reconciliation(reference));
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(harness.count("game_pick_refinements").await?, 1);
        assert_eq!(harness.count("game_item_use_records").await?, 1);
        assert_eq!(petrologist(harness).await?, vec![1]);
        let quantity: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(110).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(quantity, 1, "the stone was refined exactly once");
        let tool_quantity: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(100).as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(tool_quantity, 1, "the pick was used exactly once");
        eprintln!("MINING_PICK_LOST_ACK_OK");
        return Ok(());
    }
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    assert_eq!(harness.count("game_item_use_records").await?, 1);
    assert_eq!(petrologist(harness).await?, vec![1]);
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(110).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(quantity, 1);
    let tool_quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(100).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(tool_quantity, 1);
    // A committed receipt resolves even when the consumed target's view no longer exists.
    let replay = owner
        .use_pick(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 5,
                item_fence: Some(fence),
            },
            intent.clone(),
            None,
            None,
        )
        .await
        .expect("known replay");
    assert_eq!(replay.disposition, UseDisposition::Committed);
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    restart::reload(harness, session, fence, &intent).await?;
    let mut conflict = intent.clone();
    conflict.use_with_map_item = Some(MapUseTarget::Item(NonZeroU64::new(5).expect("pick handle")));
    assert_eq!(
        owner
            .use_pick(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 5,
                    item_fence: Some(fence)
                },
                conflict,
                None,
                None
            )
            .await
            .expect("conflict")
            .disposition,
        UseDisposition::Rejected
    );
    let inventory = owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .map_err(debug)?;
    assert_eq!(inventory.backpack.expect("backpack").entries.len(), 2);
    let mut stale = fence;
    stale.connection_generation = crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
    assert_eq!(
        owner
            .use_pick(
                actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 6,
                    item_fence: Some(stale)
                },
                intent.clone(),
                Some(ItemKey::Instance(id(100))),
                Some(ItemKey::Instance(id(110)))
            )
            .await
            .expect("stale fence")
            .disposition,
        UseDisposition::Rejected
    );
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    let mut no_map_use = retained;
    no_map_use.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[4, 6, 12, 14, 15, 18],
        )
        .expect("without interaction");
    let (results, _) = wire::exchange(
        owner,
        no_map_use,
        &[encode_item_use_intent(&intent).map_err(debug)?],
    )
    .await?;
    assert_eq!(results, [UseDisposition::Rejected]);
    assert_eq!(harness.count("game_pick_refinements").await?, 1);
    // Two live commands compete for the final unit. The real Channel permit and
    // writer fences admit one conversion; the retired source cannot be refined.
    let attempt = |command_id| {
        owner.use_pick(
            actor,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence),
            },
            intent.clone(),
            Some(ItemKey::Instance(id(100))),
            Some(ItemKey::Instance(id(110))),
        )
    };
    let mut first = std::pin::pin!(attempt(7));
    let mut second = std::pin::pin!(attempt(8));
    let mut a = None;
    let mut b = None;
    let (first, second) = std::future::poll_fn(|cx| {
        use std::future::Future;
        if a.is_none()
            && let std::task::Poll::Ready(value) = first.as_mut().poll(cx)
        {
            a = Some(value);
        }
        if b.is_none()
            && let std::task::Poll::Ready(value) = second.as_mut().poll(cx)
        {
            b = Some(value);
        }
        match (a.take(), b.take()) {
            (Some(first), Some(second)) => std::task::Poll::Ready((first, second)),
            (first, second) => {
                a = first;
                b = second;
                std::task::Poll::Pending
            }
        }
    })
    .await;
    let outcomes = [
        first.expect("first decided"),
        second.expect("second decided"),
    ];
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| o.disposition == UseDisposition::Committed)
            .count(),
        1
    );
    assert_eq!(harness.count("game_pick_refinements").await?, 2);
    let final_state: (i64,i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(110).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(final_state, (0, 2));
    assert_eq!(
        attempt(9).await.expect("depleted refusal").disposition,
        UseDisposition::StaleState
    );
    assert_eq!(harness.count("game_pick_refinements").await?, 2);
    assert_eq!(petrologist(harness).await?, vec![2]);
    eprintln!("MINING_PICK_WIRE_OK dispositions=Committed,Committed,NothingToUse,NothingToUse,Committed receipt=Committed refinements=2");
    Ok(())
}

pub(super) fn lost_ack_scenario() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    postgres_fixture::runtime()?.block_on(fixture::scenario(admin, true))
}

/// Petrologist progress: one per committed refinement, never per replay or refusal.
async fn petrologist(harness: &Harness) -> TestResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress \
          WHERE achievement_key = 'oteryn:achievement/petrologist'",
    )
    .fetch_all(&harness.pool)
    .await?)
}

#[test]
fn mining_pick_lost_ack_recovers_on_real_resume() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("mining-pick-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| lost_ack_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "mining-pick lost-ack scenario panicked")?
        .map_err(Into::into)
}
