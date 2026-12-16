//! Mounted fixture for the Katana journey in the compiled Rookgaard map.

use std::sync::Arc;

use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::wire;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, LogoutReply, SessionContinuity,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
};
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::WorldObjectTarget;

use crate::map::boot::BundleWorld;

pub(super) async fn play(
    h: &Harness,
    exercise: impl for<'a, 'b, 'c, 'd> AsyncFnOnce(
        &'a Harness,
        &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
        &'a mut AdmittedSession,
        &'a BundleWorld,
    ) -> TestResult,
) -> TestResult {
    super::reset();
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("production generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = source_world(native)?;
    let start = world.start();
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let room = activation.qualified_room();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    let journal = load_embedded_quest_log(&source)?.content;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(source.catalogue().clone()));
    owner.quest_log_content = Some(QuestLogLines::new(journal).ok_or("journal bounds")?);

    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(session).await?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "first fence")?
        .ok_or("first session")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(deps.actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    assert!(owner.track_restored(session, deps.actor, &AdmissionPosition::FirstLogin, fence));
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    deps.initialize(&owner).await;

    Box::pin(exercise(h, &mut owner, &mut admitted, &world)).await
}

fn source_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTeleport, NativeCrop, native_scene_with_appearances,
    };

    let regions: [(u8, &[u8]); 3] = [
        (
            9,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z09-x125-y125.b3"
            )),
        ),
        (
            10,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z10-x125-y125.b3"
            )),
        ),
        (
            11,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z11-x125-y125.b3"
            )),
        ),
    ];
    let floors = regions
        .into_iter()
        .map(|(floor, bytes)| NativeCrop {
            bytes,
            region: (floor, 125, 125),
            bounds: (32163, 32128, 32187, 32154),
            start: (32178, 32132),
            expected: Vec::new(),
        })
        .collect();
    // The open door and switched lever are source-script states. Neither is
    // placed in these sectors, so admit their definitions from the native registry.
    native_scene_with_appearances(
        native,
        floors,
        &[ExpectedTeleport {
            position: (32171, 32149, 11),
            ordinal: 1,
            destination: (32180, 32148, 11),
        }],
        &[2773, 5108],
    )
}

pub(super) async fn relog(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id;
    let last =
        super::full_world_support::position(owner, admitted.runtime_actor.ok_or("first actor")?)
            .await?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "first fence")?
        .ok_or("first session")?;
    assert_eq!(
        owner.logout_session(*admitted).await,
        LogoutReply::Result(LogoutResult::Accepted)
    );
    let next = super::full_world_support::relogin(h).await?;
    assert_ne!(next, session);
    let current = store.current_session(next).await?;
    let successor = owner
        .current_quest_fence(next)
        .await
        .map_err(|()| "successor fence")?
        .ok_or("successor session")?;
    assert_eq!(successor.character_id, fence.character_id);
    assert_eq!(
        successor.character_lease_generation,
        fence.character_lease_generation + 1
    );
    let restored = owner
        .read_admission_position(successor)
        .await
        .map_err(|()| "saved position")?;
    assert!(matches!(restored, AdmissionPosition::Stored(_)));
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(next).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, next, current.current_character_lease())
            .map_err(debug)?;
        owner
            .initialize_admitted_position(&mut runtime, actor, next, &restored)
            .await
            .map_err(debug)?;
        actor
    };
    assert!(owner.track_restored(next, actor, &restored, successor));
    *admitted = AdmittedSession {
        game_session_id: next,
        runtime_actor: Some(actor),
        item_fence: Some(successor.item_fence()),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: id(40),
        }),
        continuity: SessionContinuity {
            connection_generation: current.current_connection_generation().get(),
            selected_capabilities: admitted.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        ..*admitted
    };
    owner.admit_progression_session(admitted).await;
    owner.admit_quest_session(admitted).await;
    assert_eq!(
        super::full_world_support::position(owner, actor).await?,
        last
    );
    Ok(())
}

pub(super) async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    query: QuestLogQuery,
) -> TestResult<QuestLogView> {
    super::reward_journey_fixtures::wait_for_journal_query(admitted).await?;
    // Check a copy of the real per-session limiter, leaving the wire command
    // to record its own slot. Several mission events can finish within one window.
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        let mut ticks = tokio::time::interval(std::time::Duration::from_millis(10));
        loop {
            let mut queries = admitted.continuity.quest_log.queries;
            if queries.admit(tokio::time::Instant::now()) {
                break;
            }
            ticks.tick().await;
        }
    })
    .await?;
    let command = admitted.continuity.next_command_id;
    let body = wire(
        owner,
        admitted,
        command,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&query).map_err(debug)?,
    )
    .await?;
    Ok(decode_quest_log(&body)
        .map_err(debug)?
        .view
        .ok_or("quest log view")?)
}

pub(super) fn target(world: &BundleWorld, key: u64) -> WorldObjectTarget {
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    WorldObjectTarget {
        placement,
        expected_revision: world.facts().object_revision(key),
    }
}

pub(super) const fn tile(x: u16, y: u16, floor: i8) -> TilePos {
    TilePos { x, y, floor }
}

pub(super) async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    destination: TilePos,
) -> TestResult {
    use std::collections::{BTreeMap, VecDeque};

    use crate::content::{CollisionClass, LogicalCell};
    use crate::map::floor::{Cell, Ground, resolve_landing};
    use crate::movement::CardinalStep;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    let actor = admitted.runtime_actor.ok_or("walking actor")?;
    let from = super::full_world_support::position(owner, actor).await?;
    let start = (from.x, from.y, i32::from(from.floor));
    let goal = (
        i32::from(destination.x),
        i32::from(destination.y),
        -i32::from(destination.floor),
    );
    let map = owner.bundle_map().ok_or("compiled world")?;
    let cells = owner.movement_cells();
    let ground =
        |(x, y, z): Cell| match cells.index().lookup(cells.scope(), LogicalCell { x, y, z }) {
            Ok(CollisionClass::Walkable) => Ground::Walkable,
            Ok(CollisionClass::Blocked) => Ground::Blocked,
            Err(_) => Ground::Absent,
        };
    let directions = [
        (CardinalStep::North, StepDirection::North),
        (CardinalStep::East, StepDirection::East),
        (CardinalStep::South, StepDirection::South),
        (CardinalStep::West, StepDirection::West),
    ];
    let mut queue = VecDeque::from([start]);
    let mut arrivals = BTreeMap::new();
    while let Some(from) = queue.pop_front() {
        if from == goal {
            break;
        }
        for (step, direction) in directions {
            let Ok(next) = resolve_landing(&map.floors, ground, |_| true, from, step) else {
                continue;
            };
            if next != start
                && let std::collections::btree_map::Entry::Vacant(entry) = arrivals.entry(next)
            {
                entry.insert((from, direction));
                queue.push_back(next);
            }
        }
        assert!(
            arrivals.len() <= 32_768,
            "route search from {start:?} to {goal:?} exceeded its bound"
        );
    }
    let mut route = Vec::new();
    let mut at = goal;
    while at != start {
        let &(previous, step) = arrivals
            .get(&at)
            .ok_or_else(|| format!("no source route from {start:?} to {goal:?}"))?;
        route.push((step, at));
        at = previous;
    }
    for (direction, expected) in route.into_iter().rev() {
        super::annihilator_route_fixtures::step(owner, admitted, direction).await?;
        let position = super::full_world_support::position(owner, actor).await?;
        assert_eq!(
            (position.x, position.y, i32::from(position.floor)),
            expected
        );
    }
    Ok(())
}
