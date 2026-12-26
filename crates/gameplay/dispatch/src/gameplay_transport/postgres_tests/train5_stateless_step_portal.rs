use super::desert_earned_route_fixtures::{walk_to, walk_to_adjacent};
use super::fixture::{Harness, debug, id, run};
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::{callback, local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::content::{CollisionClass, LogicalCell, channel_content_pin::ChannelContentPin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition, decode_step_result_profile,
    encode_step_intent,
};

#[derive(Clone, Copy, Debug)]
enum Case {
    Route,
    WrongAction,
    Ambiguous,
    Hidden,
    BlockedLanding,
    Control,
    BusyResume,
    BusyResumeOccupied,
    TimedSwap,
}

#[test]
fn train5_stateless_step_portal_waterfall_route() -> TestResult {
    scenario(Case::Route)
}

#[test]
fn train5_stateless_step_portal_busy_drain_resume_leaves_no_actor_on_the_source() -> TestResult {
    scenario(Case::BusyResume)
}

#[test]
fn train5_stateless_step_portal_busy_resume_returns_onto_an_occupied_splash() -> TestResult {
    scenario(Case::BusyResumeOccupied)
}

/// The real STEP path publishes a callback's timed swap, and its timer reverts it.
#[test]
fn train5_stateless_step_portal_opens_and_reverts_a_timed_swap() -> TestResult {
    scenario(Case::TimedSwap)
}

#[test]
fn train5_stateless_step_portal_rejects_changed_source() -> TestResult {
    for case in [
        Case::WrongAction,
        Case::Ambiguous,
        Case::Hidden,
        Case::BlockedLanding,
        Case::Control,
    ] {
        scenario(case)?;
    }
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("train5-waterfall", move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, "train5_waterfall", false, false)
                .await?;
            let admission = super::prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("generation")?;
            let native = generation.native_gameplay().ok_or("native gameplay")?;
            let world = super::qc_pinned_world::world_near(native, &[(32968, 32626)])?;
            let cliff = source("waterfall-cliff")?;
            let origin = point(cliff.x + 1, cliff.y, cliff.floor);
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let identity = generation.identity();
            let frame = activated.frame_binding().digest();
            let pin = ChannelContentPin::from_activation(
                world_id,
                1,
                identity.server_artifact_digest(),
                identity.client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (origin.x.into(), origin.y.into(), -i16::from(origin.floor)),
            );
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells,
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: origin.x.into(),
                        y: origin.y.into(),
                        floor: -i16::from(origin.floor),
                    },
                )
                .ok_or("Waterfall bundle room")?;
            let mut deps = Dependencies::with_content(
                pin,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            deps.combat_room = Some(room);
            deps.runtime
                .lock()
                .await
                .initialize_pinned_test_position(deps.actor, local(origin))
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            let catalogue =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
            let mut admitted = deps.admitted;
            admitted.first_entry = super::FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence_durable(admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("current fence")?;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            admitted.item_fence = Some(fence.item_fence());
            super::tutorial_vitals_fixture::publish_native_activation(&h, &activated).await?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    identity.server_artifact_digest(),
                    admission.operation(),
                )
                .await
                .map_err(debug)?;
            if matches!(case, Case::Route) {
                h.root
                    .grant_starter_items(
                        &authority,
                        &h.node,
                        &fence.item_fence(),
                        &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                        &crate::durability::starter_grant::StarterTemplate {
                            definition: crate::durability::item_mint::TypedDefinitionRef {
                                family: "Item".into(),
                                production_key: "oteryn:item.tibia.i2854".into(),
                                revision_ref: "definition-r1".into(),
                            },
                            ..crate::durability::starter_grant::StarterTemplate::main()
                        },
                    )
                    .await
                    .map_err(debug)?;
            }
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            owner.admit_quest_session(&admitted).await;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[4, 6, 11, CAPABILITY_PACED_MOVEMENT_V1, 15, 18],
                )
                .ok_or("Waterfall movement and use capabilities")?;
            if matches!(case, Case::Route) {
                journey(&mut owner, &mut admitted, &h).await?;
            } else if matches!(case, Case::BusyResume | Case::BusyResumeOccupied) {
                let occupied = matches!(case, Case::BusyResumeOccupied);
                busy_resume(&mut owner, &mut admitted, deps.actor, occupied).await?;
            } else if matches!(case, Case::TimedSwap) {
                timed_swap(&mut owner, &mut admitted, origin).await?;
            } else {
                reject_changed(&mut owner, &mut admitted, origin, case).await?;
            }
            println!("POSTGRES_CASE_COMPLETED train5_stateless_step_portal {case:?}");
            Ok(())
        })
    })
}

const fn point(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

fn source(name: &str) -> TestResult<Position> {
    callback(name)?
        .selector
        .position
        .ok_or_else(|| format!("{name} source missing").into())
}

fn landing(name: &str) -> TestResult<Position> {
    callback(name)?
        .teleport
        .ok_or_else(|| format!("{name} landing missing").into())
}

fn collision(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pos: Position,
) -> TestResult<CollisionClass> {
    let cells = owner.movement_cells();
    cells
        .index()
        .lookup(
            cells.scope(),
            LogicalCell {
                x: pos.x.into(),
                y: pos.y.into(),
                z: -i32::from(pos.floor),
            },
        )
        .map_err(debug)
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    disposition: StepDisposition,
    destination: Position,
) -> TestResult {
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let before = at(owner, admitted).await?;
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        1,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, false)
            .map_err(debug)?
            .disposition,
        disposition,
        "STEP {direction:?} from {before:?}"
    );
    assert_eq!(
        at(owner, admitted).await?,
        destination,
        "STEP {direction:?} from {before:?}"
    );
    Ok(())
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use StepDirection::{North, South, West};
    let cliff = source("waterfall-cliff")?;
    let cave = source("waterfall-cave-entry")?;
    assert_eq!(collision(owner, cliff)?, CollisionClass::Blocked);
    // Crystal's item collision leaves the cave entry passable (its ground and portal do not block).
    assert_eq!(collision(owner, cave)?, CollisionClass::Walkable);
    step(
        owner,
        admitted,
        West,
        StepDisposition::Moved,
        landing("waterfall-cliff")?,
    )
    .await?;
    for y in 32627..=32629 {
        step(
            owner,
            admitted,
            South,
            StepDisposition::Moved,
            point(32968, y, -5),
        )
        .await?;
    }
    let splash = source("waterfall-splash")?;
    step(owner, admitted, South, StepDisposition::Moved, splash).await?;
    step(owner, admitted, West, StepDisposition::Blocked, splash).await?;
    step(
        owner,
        admitted,
        North,
        StepDisposition::Moved,
        landing("waterfall-cave-entry")?,
    )
    .await?;

    let chest = point(32970, 32646, -8);
    walk_to_adjacent(owner, admitted, local(chest)).await?;
    let map = owner.bundle_map().ok_or("Waterfall map")?;
    let key = placement_key(
        TilePos {
            x: chest.x,
            y: chest.y,
            floor: chest.floor,
        },
        1,
    )
    .ok_or("Waterfall chest placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let reply = wire(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            2,
            encode_use_intent(&target).map_err(debug)?,
        )
        .await?;
        assert_eq!(decode_use_result(&reply).map_err(debug)?, expected);
    }
    let rewards: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT bag.definition_production_key, child.definition_production_key, child.quantity
           FROM game_reward_claim_mint_receipts r
           JOIN game_item_instances bag USING (item_instance_id)
           JOIN game_item_nested_entries e ON e.parent_item_instance_id=bag.item_instance_id
           JOIN game_item_instances child ON child.item_instance_id=e.item_instance_id
          ORDER BY child.definition_production_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        rewards,
        [
            (
                "oteryn:item.tibia.i5926".into(),
                "oteryn:item.tibia.i3097".into(),
                1
            ),
            (
                "oteryn:item.tibia.i5926".into(),
                "oteryn:item.tibia.i6096".into(),
                1
            ),
        ]
    );

    let exit = source("waterfall-cave-exit")?;
    walk_to(owner, admitted, point(exit.x, exit.y + 1, exit.floor)).await?;
    step(
        owner,
        admitted,
        North,
        StepDisposition::Moved,
        landing("waterfall-cave-exit")?,
    )
    .await
}

/// A busy holder taken after the STEP translated defers the cliff callback; the
/// session then loses control and resumes on a new transport before any drain. With
/// `occupied`, a second player stands on the vacated origin when the session resumes.
/// The actor ends back on the origin or at the landing below, never on the blocked source.
async fn busy_resume(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    occupied: bool,
) -> TestResult {
    use crate::gameplay_transport::paced_movement::{STEP_CALLBACK_BARRIER, StepCallback};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::Notify;
    use tokio::time::timeout;

    const BOUND: Duration = Duration::from_secs(30);
    let cliff = source("waterfall-cliff")?;
    let origin = point(cliff.x + 1, cliff.y, cliff.floor);
    assert_eq!(collision(owner, cliff)?, CollisionClass::Blocked);
    let session = admitted.game_session_id;
    assert_eq!(at(owner, admitted).await?, origin);
    owner.clock_origin -= Duration::from_secs(2);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let step = STEP_CALLBACK_BARRIER.scope(
        (StepCallback::Quest, Arc::clone(&barrier)),
        owner.paced_step(actor, session, StepDirection::West),
    );
    tokio::pin!(step);
    tokio::select! {
        () = barrier.0.notified() => {}
        result = &mut step => {
            return Err(format!("STEP ended before its quest callback: {result:?}").into());
        }
        () = tokio::time::sleep(BOUND) => return Err("STEP never reached its quest callback".into()),
    }
    assert_eq!(
        at(owner, admitted).await?,
        cliff,
        "the STEP translated onto the blocked source before its callback"
    );
    // The contention starts only now, after the translation, so STEP's own preflight ran free.
    let holder = timeout(BOUND, owner.root.issue_ready_semantic_pass()).await??;
    barrier.1.notify_one();
    let (outcome, _) = timeout(BOUND, step).await?;
    assert_eq!(outcome.disposition, StepDisposition::Moved);
    assert_eq!(
        at(owner, admitted).await?,
        cliff,
        "the busy holder deferred the callback with the actor on the blocked source"
    );
    assert!(owner.states.step_publications.contains(actor, session));
    owner
        .runtime
        .lock()
        .await
        .record_control_loss(
            actor,
            session,
            crate::foundation::ControlLossMark {
                epoch: 1,
                grace_deadline: i64::MAX,
            },
        )
        .map_err(debug)?;
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(actor, session)
            .map_err(debug)?
            .control_loss
            .is_some(),
        "the session lost control before it resumed"
    );
    timeout(BOUND, holder.run(|_, _| Box::pin(async { Ok(()) }))).await??;
    if occupied {
        let mut runtime = owner.runtime.lock().await;
        let bystander = crate::foundation::GameSessionId::decode(&id(111)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(bystander).map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(other, local(origin))
            .map_err(debug)?;
        assert!(
            runtime
                .position_occupied_by_other(actor, local(origin))
                .map_err(debug)?,
            "a second player stands on the vacated origin"
        );
    }
    let predecessor = owner
        .states
        .spell_states
        .lock()
        .await
        .cooldown_transport_generation(actor, session);
    let mut resumed = *admitted;
    resumed.continuity.connection_generation = predecessor + 1;
    owner
        .restore_committed_resume(
            resumed,
            crate::foundation::ControlLossEpochRefV1::new(1).map_err(debug)?,
            false,
            predecessor,
        )
        .await
        .map_err(debug)?;
    assert_ne!(
        at(owner, admitted).await?,
        cliff,
        "the resumed actor stayed on the blocked source"
    );
    assert!(timeout(BOUND, owner.settle_step_publications(actor, session)).await?);
    let settled = at(owner, admitted).await?;
    assert!(
        settled == origin || settled == landing("waterfall-cliff")?,
        "the settled actor is at {settled:?}"
    );
    assert!(!owner.states.step_publications.contains(actor, session));
    Ok(())
}

async fn reject_changed(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    origin: Position,
    case: Case,
) -> TestResult {
    let mut entry = callback("waterfall-cliff")?;
    let source = entry.selector.position.ok_or("cliff source")?;
    assert_eq!(collision(owner, source)?, CollisionClass::Blocked);
    let nearby = point(origin.x, origin.y - 1, origin.floor);
    assert_eq!(collision(owner, nearby)?, CollisionClass::Blocked);
    step(
        owner,
        admitted,
        StepDirection::North,
        StepDisposition::Blocked,
        origin,
    )
    .await?;
    let overrides = match case {
        Case::WrongAction => {
            entry.selector.action = Some(entry.selector.action.ok_or("cliff action")? + 1);
            vec![entry]
        }
        Case::Ambiguous => {
            let mut duplicate = entry.clone();
            duplicate.key.push_str("-duplicate");
            vec![entry, duplicate]
        }
        Case::Hidden => {
            let map = owner.bundle_map().ok_or("Waterfall map")?;
            let tile = TilePos {
                x: source.x,
                y: source.y,
                floor: source.floor,
            };
            let base = map
                .overlay
                .base()
                .tile(tile.x, tile.y, tile.floor)
                .ok_or("cliff base")?;
            let (key, facts) = base
                .ids()
                .iter()
                .zip(base.depths())
                .filter(|(_, depth)| **depth == 0)
                .enumerate()
                .find_map(|(ordinal, (&id, _))| {
                    let ordinal = u8::try_from(ordinal).ok()?;
                    let key = placement_key(tile, ordinal)?;
                    map.facts
                        .quest_callback_matches(key, None, entry.selector.action, None)
                        .then(|| {
                            map.facts
                                .base_entry(tile, ordinal, id)
                                .map(|facts| (key, facts))
                        })?
                })
                .ok_or("action-bound cliff")?;
            assert!(map.facts.apply_quest_callback(
                key,
                map.facts.object_revision(key),
                facts,
                &[key],
                &[],
                false,
                None
            ));
            assert!(map.facts.base_hidden(key));
            vec![entry]
        }
        Case::BlockedLanding => {
            entry.teleport = Some(nearby);
            vec![entry]
        }
        Case::Control => {
            return step(
                owner,
                admitted,
                StepDirection::West,
                StepDisposition::Moved,
                entry.teleport.ok_or("cliff landing")?,
            )
            .await;
        }
        Case::Route | Case::BusyResume | Case::BusyResumeOccupied | Case::TimedSwap => {
            return Err("expected a changed-source case".into());
        }
    };
    assert!(owner.states.quest_callbacks.fixture.set(overrides).is_ok());
    // Crystal binds the action to the cliff item. Without it only walkable grass is left, so the
    // player walks onto the source tile and the portal does not fire.
    let (disposition, destination) = match case {
        Case::Hidden => (StepDisposition::Moved, source),
        _ => (StepDisposition::Blocked, origin),
    };
    step(
        owner,
        admitted,
        StepDirection::West,
        disposition,
        destination,
    )
    .await
}

async fn timed_swap(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    origin: Position,
) -> TestResult {
    let mut entry = callback("waterfall-cliff")?;
    let cliff = entry.selector.position.ok_or("cliff source")?;
    let landing = entry.teleport.ok_or("cliff landing")?;
    let map = owner.bundle_map().ok_or("Waterfall map")?;
    let at = |pos: Position| TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    let source = at(cliff);
    let (ordinal, id) = map
        .overlay
        .base()
        .tile(source.x, source.y, source.floor)
        .and_then(|tile| tile.ground())
        .ok_or("cliff ground")?;
    let ground = map
        .facts
        .base_entry(source, ordinal, id)
        .ok_or("cliff ground facts")?
        .appearance_id;
    // A blocked neighbour of the source, held closed by the swap.
    let beside = point(origin.x, origin.y - 1, origin.floor);
    entry.effects.timed_swap = Some(oteryn_gameplay_quests::quest::world_callbacks::TimedSwap {
        swap: "t15/step".into(),
        duration_ms: 60_000,
        refuse_while_open: false,
        tiles: vec![oteryn_gameplay_quests::quest::world_callbacks::SwapTile {
            position: beside,
            items: vec![ground],
            blocked: true,
        }],
    });
    assert!(
        owner
            .states
            .quest_callbacks
            .fixture
            .set(vec![entry])
            .is_ok()
    );
    assert!(!map.facts.timed_swap_open("t15/step"));
    step(
        owner,
        admitted,
        StepDirection::West,
        StepDisposition::Moved,
        landing,
    )
    .await?;
    let map = owner.bundle_map().ok_or("Waterfall map")?;
    assert!(map.facts.timed_swap_open("t15/step"));
    assert!(map.facts.expire_movement_items(u64::MAX) >= 1);
    assert!(!map.facts.timed_swap_open("t15/step"));
    Ok(())
}
