//! Composed PostgreSQL setup shared across the W15d scenario shards.
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::m07_dreamer_levers_fixtures::{DREAD_LORD_START, dread_lord_world};
use super::quest_world_callbacks_fixtures::{callback, literal_uses, local, offering, wire};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, CharacterId, CharacterLease, NodeId};
use crate::gameplay_transport::connection::{
    ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, WorldObjectTarget, decode_use_result,
    encode_use_intent,
};

#[derive(PartialEq, Eq)]
pub(super) enum Case {
    MissingOffering,
    StaleOverlay,
    LostAck,
    CompetingPull,
    CrossActorStaleGeneration,
    Hoard(i64),
    OccupiedHoard,
    WrongHoardTool,
}

pub(super) fn run(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w15d_dread_lord", false, false).await?;
        let fresh = prepare_current_session(&h).await?;
        let recovery = if matches!(
            case,
            Case::LostAck | Case::CompetingPull | Case::CrossActorStaleGeneration
        ) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let (route, world, start) = if matches!(
            case,
            Case::Hoard(_) | Case::OccupiedHoard | Case::WrongHoardTool
        ) {
            let route = callback("qc-twenty-miles-hoard-4-reentry")?;
            let source = route.selector.position.ok_or("hoard selector")?;
            let world =
                super::quest_world_callbacks_fixtures::world_ordinal(&route, source, 21750, 1)?;
            let start = oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: source.x - 1,
                ..source
            };
            (route, world, start)
        } else {
            let route = callback("dreamer-dread-lord-scroll")?;
            let world = dread_lord_world(native, &route)?;
            (route, world, DREAD_LORD_START)
        };
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let origin = local(start);
        let using_source_crop = !matches!(
            case,
            Case::Hoard(_) | Case::OccupiedHoard | Case::WrongHoardTool
        );
        let frame_binding = if using_source_crop {
            world.frame_binding_digest(deps.admitted.world_id)
        } else {
            activated.frame_binding().digest()
        };
        let room = activated
            .qualified_room()
            .bundle_view(
                cells.clone(),
                frame_binding,
                world.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: origin.x,
                    y: origin.y,
                    floor: origin.floor,
                },
            )
            .ok_or("qualified quest room")?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame_binding,
            world.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let reserved = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);

        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        super::quest_world_callbacks_fixtures::scenario::install_rooms(
            &mut owner,
            &room,
            using_source_crop,
        );
        owner.quest_catalogue = Some(std::sync::Arc::new(
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?
                .catalogue()
                .clone(),
        ));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "quest fence")?
            .ok_or("quest fence")?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice()).execute(&h.pool).await?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let starter = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &starter,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;

        if let Case::Hoard(_) | Case::OccupiedHoard | Case::WrongHoardTool = case {
            exercise_hoard(&h, &owner, &mut admitted, &route, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            return Ok(());
        }

        if matches!(case, Case::CompetingPull | Case::CrossActorStaleGeneration) {
            exercise_competing_pull(
                &h,
                &mut owner,
                &mut admitted,
                &route,
                case == Case::CrossActorStaleGeneration,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            return Ok(());
        }

        let [rank, claim] = route.storage.as_slice() else {
            return Err("expected Dread Lord rank and claim guards".into());
        };
        let [diamond] = route.offerings.as_slice() else {
            return Err("expected exactly one offering".into());
        };
        // Crystal 201189f8, data-global/scripts/quests/dreamers_challenge_quest/
        // actions_lever_brotherhood.lua:4,55-71.
        assert_eq!((rank.minimum, claim.set), (4, 1));
        assert_eq!(
            (diamond.item.as_str(), diamond.count),
            ("oteryn:item.tibia.i3028", 1)
        );
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            &h,
            &owner,
            &admitted,
            &[(rank.track.clone(), rank.minimum)],
            152,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        if case != Case::MissingOffering {
            offering(&owner, fence.item_fence(), diamond, 90001).await?;
        }
        let before = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(before.tracks().get(&rank.track), Some(&4));
        let counts = || async {
            sqlx::query_as::<_, (i64, i64, i64)>(
                "SELECT (SELECT count(*) FROM game_character_quest_receipts), \
                 (SELECT count(*) FROM game_quest_callback_consumptions), \
                 (SELECT count(*) FROM game_quest_reward_sources)",
            )
            .fetch_one(&h.pool)
            .await
        };
        let before_counts = counts().await?;
        let native = route.selector.native.as_ref().ok_or("native lever")?;
        let position = crate::map::overlay::TilePos {
            x: native.position.x,
            y: native.position.y,
            floor: native.position.floor,
        };
        let key = placement_key(position, native.ordinal).ok_or("lever key")?;
        let map = owner.bundle_map().ok_or("bundle map")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let current_revision = map.facts.object_revision(key);
        assert_eq!(current_revision, 0);
        let stale = case == Case::StaleOverlay;
        let mut target = WorldObjectTarget {
            placement,
            expected_revision: u64::from(stale),
        };
        if case == Case::LostAck {
            let command_id = admitted.continuity.next_command_id;
            let payload = encode_use_intent(&target).map_err(debug)?;
            owner
                .states
                .quest_callbacks
                .interrupt_after_commit
                .store(true, std::sync::atomic::Ordering::Release);
            assert!(
                wire(
                    &owner,
                    &mut admitted,
                    command_id,
                    COMMAND_TYPE_USE_INTENT,
                    payload.clone()
                )
                .await
                .is_err()
            );
            assert!(owner.has_pending_quest_callback(admitted.game_session_id));
            assert_eq!(map.facts.object_revision(key), current_revision);
            assert_eq!(
                counts().await?,
                (before_counts.0 + 1, before_counts.1 + 1, before_counts.2)
            );
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
            let mut resumed = super::house_transfer_fixtures::resume_same_session(
                &owner,
                admitted.game_session_id,
                &token,
                81,
                admitted.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(resumed.runtime_actor, admitted.runtime_actor);
            assert_eq!(
                resumed.continuity.connection_generation,
                admitted.continuity.connection_generation + 1,
            );
            assert_eq!(resumed.continuity.next_command_id, command_id + 1);
            let replay = wire(
                &owner,
                &mut resumed,
                command_id,
                COMMAND_TYPE_USE_INTENT,
                payload,
            )
            .await?;
            assert_eq!(resumed.continuity.next_command_id, command_id + 1);
            assert_eq!(
                decode_use_result(&replay).map_err(debug)?,
                UseDisposition::Committed
            );
            assert!(!owner.has_pending_quest_callback(resumed.game_session_id));
        } else {
            let refused = use_lever(&owner, &mut admitted, &target).await?;
            assert_eq!(
                refused,
                if stale {
                    UseDisposition::StaleState
                } else {
                    UseDisposition::Rejected
                }
            );
            assert_eq!(map.facts.object_revision(key), current_revision);
            assert_eq!(counts().await?, before_counts);
            assert_eq!(
                h.root
                    .read_character_quest_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?,
                before
            );
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                origin
            );

            // Positive control with the current overlay and the source's exact offering.
            if case == Case::MissingOffering {
                offering(&owner, fence.item_fence(), diamond, 90001).await?;
            }
            target.expected_revision = current_revision;
            // Age the action clock to let the real reuse gate admit the next intent.
            owner.clock_origin -= std::time::Duration::from_secs(1);
            assert_eq!(
                use_lever(&owner, &mut admitted, &target).await?,
                UseDisposition::Committed
            );
        }
        assert_eq!(
            counts().await?,
            (before_counts.0 + 1, before_counts.1 + 1, before_counts.2)
        );
        let after = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(after.tracks().get(&claim.track), Some(&1));
        assert_eq!(after.tracks().get(&rank.track), Some(&4));
        let map = owner.bundle_map().ok_or("bundle map")?;
        assert!(
            !map.facts
                .movement_item_entries()
                .iter()
                .any(|(_, entry)| entry.facts.appearance_id == 769)
        );
        let scrolls = super::m07_dreamer_levers_fixtures::documents(
            &h,
            oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: 32781,
                y: 32226,
                floor: -14,
            },
            769,
        )
        .await?;
        assert_eq!(scrolls, 1);

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn use_lever(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: &WorldObjectTarget,
) -> TestResult<UseDisposition> {
    let id = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        id,
        COMMAND_TYPE_USE_INTENT,
        encode_use_intent(target).map_err(debug)?,
    )
    .await?;
    decode_use_result(&reply).map_err(debug)
}

async fn exercise_hoard(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    route: &Callback,
    case: Case,
) -> TestResult {
    let stage = match case {
        Case::Hoard(stage) => stage,
        Case::OccupiedHoard => 5,
        Case::WrongHoardTool => 3,
        _ => return Err("expected a hoard test case".into()),
    };
    let occupied = case == Case::OccupiedHoard;
    let wrong_tool = case == Case::WrongHoardTool;
    // https://tibia.fandom.com/wiki/Twenty_Miles_Beneath_the_Sea_Quest/Spoiler
    // The cursed-gold offering precedes access to Brandon's ring chamber.
    let source = literal_uses::position((33424, 31894, -15));
    let destination = literal_uses::position((33422, 31897, -15));
    assert_eq!(route.selector.position, Some(source));
    assert_eq!(route.teleport, Some(destination));
    let [guard] = route.storage.as_slice() else {
        return Err("expected one hoard passage guard".into());
    };
    assert_eq!((guard.minimum, guard.maximum), (4, 5));
    assert!(route.is_read_only());
    const REFUSAL: &str = "You need cursed gold.";
    assert_eq!(route.failure_message.as_deref(), Some(REFUSAL));
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(guard.track.clone(), stage)],
        152,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Traveller", owner.owner_now());
    let fence = admitted.item_fence.ok_or("hoard item fence")?;
    let actor = admitted.runtime_actor.ok_or("hoard actor")?;
    let position = || async {
        Ok::<_, Box<dyn std::error::Error>>(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
        )
    };
    let origin = local(literal_uses::position((33423, 31894, -15)));
    assert_eq!(position().await?, origin);
    if occupied {
        use crate::gameplay_transport::capabilities::SelectedCapabilities;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("World Interaction capabilities")?;
        assert!(
            admitted.continuity.selected_capabilities.contains(
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            )
        );
        let mut runtime = owner.runtime.lock().await;
        let session = crate::foundation::GameSessionId::decode(&id(77)).map_err(debug)?;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        let occupant = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(occupant, local(destination))
            .map_err(debug)?;
        assert!(
            runtime
                .position_occupied_by_other(actor, local(destination))
                .map_err(debug)?
        );
    }
    let read_quest = || async {
        owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)
    };
    let before = read_quest().await?;
    let counts = || async {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM game_character_quest_receipts), \
             (SELECT count(*) FROM game_quest_callback_consumptions)",
        )
        .fetch_one(&h.pool)
        .await
    };
    let before_counts = counts().await?;
    let key = placement_key(
        crate::map::overlay::TilePos {
            x: source.x,
            y: source.y,
            floor: source.floor,
        },
        1,
    )
    .ok_or("hoard placement")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("hoard map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());

    let target = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };
    let result = if wrong_tool {
        use_wrong_hoard_tool(h, owner, admitted, source, target).await?
    } else {
        use_lever(owner, admitted, &target).await?
    };
    let entered = stage == 5 && !occupied;
    assert_eq!(
        result,
        if wrong_tool {
            UseDisposition::NothingToUse
        } else if occupied {
            UseDisposition::NotPossible
        } else if entered {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        }
    );
    assert_eq!(
        position().await?,
        if entered { local(destination) } else { origin }
    );
    assert_eq!(read_quest().await?, before);
    assert_eq!(counts().await?, before_counts);
    let feedback = owner.states.chat.drain(admitted.game_session_id);
    assert_eq!(feedback.iter().filter(|line| matches!(
        line, oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == REFUSAL
    )).count(), usize::from(stage == 3 && !wrong_tool));
    Ok(())
}

async fn use_wrong_hoard_tool(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    source: oteryn_gameplay_quests::quest::world_callbacks::Position,
    target: WorldObjectTarget,
) -> TestResult<UseDisposition> {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };

    const DIAMOND: &str = "oteryn:item.tibia.i3028";
    let paid_route = callback("qc-twenty-miles-hoard-4")?;
    let tool = paid_route
        .item_on_target
        .as_ref()
        .ok_or("paid hoard tool")?;
    // https://tibia.fandom.com/wiki/Twenty_Miles_Beneath_the_Sea_Quest/Spoiler
    assert_eq!(
        (tool.item.as_str(), tool.count),
        ("oteryn:item.tibia.i21746", 1)
    );

    let fence = admitted.item_fence.ok_or("item fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence,
        &Offering {
            position: source,
            item: DIAMOND.into(),
            count: 1,
        },
        90002,
        true,
    )
    .await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("item USE capabilities")?;
    let carried_diamond = || async {
        sqlx::query_scalar::<_, sqlx::types::Uuid>(
            "SELECT item_instance_id FROM game_item_instances \
             JOIN game_item_container_entries USING (item_instance_id) \
             WHERE definition_production_key=$1 AND lifecycle=1 AND quantity=1",
        )
        .bind(DIAMOND)
        .fetch_one(&h.pool)
        .await
    };
    let before = carried_diamond().await?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", DIAMOND, "definition-r1"))
        .ok_or("native diamond definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_eq!(carried_diamond().await?, before);
    Ok(disposition)
}

async fn exercise_competing_pull(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    first: &mut AdmittedSession,
    route: &Callback,
    check_stale_generation: bool,
) -> TestResult {
    use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
    use crate::gameplay_transport::connection::{ControllerBinding, SessionContinuity};
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player_from_source_owned,
    };

    let timestamp: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let (second_current, _) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        timestamp,
        Some("platform-test"),
    )
    .await?;
    let second_fence = crate::gameplay_transport::item_fence_of(second_current)
        .ok_or("second player item fence")?;
    let second_session = second_fence.game_session_id;
    let second_actor = {
        let mut runtime = owner.runtime.lock().await;
        let slot = runtime
            .reserve_fresh_session(second_session)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(slot).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                second_session,
                second_current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_pinned_test_position(actor, local(DREAD_LORD_START))
            .map_err(debug)?;
        actor
    };
    let mut second = AdmittedSession {
        game_session_id: second_session,
        runtime_actor: Some(second_actor),
        controller: Some(ControllerBinding {
            transport: second_current
                .current_transport()
                .ok_or("second player transport")?,
            account_id: id(63),
        }),
        continuity: SessionContinuity::FRESH,
        item_fence: Some(second_fence),
        ..*first
    };
    owner.admit_progression_session(&mut second).await;
    let [rank, claim] = route.storage.as_slice() else {
        return Err("expected Brotherhood rank and claim guards".into());
    };
    let [diamond] = route.offerings.as_slice() else {
        return Err("expected one diamond offering".into());
    };
    // Crystal 201189f8, data-global/scripts/quests/dreamers_challenge_quest/
    // actions_lever_brotherhood.lua:4,55-71. One diamond buys one claim and a 4s reset.
    assert_eq!(
        (rank.minimum, diamond.count, route.effects.reset_after_ms),
        (4, 1, Some(4000))
    );
    let prerequisites = [(rank.track.clone(), rank.minimum)];
    seed_quest_prerequisites(h, owner, first, &prerequisites, 152).await?;
    seed_quest_prerequisites(h, owner, &second, &prerequisites, 153).await?;
    owner
        .refresh_quest_session(first.game_session_id, false)
        .await;
    owner
        .refresh_quest_session(second.game_session_id, false)
        .await;

    let read_claims = || async {
        sqlx::query_as::<_, (String, i64)>(
            "SELECT character_id::text, value FROM game_character_quest_tracks \
             WHERE track_key=$1 ORDER BY character_id",
        )
        .bind(&claim.track)
        .fetch_all(&h.pool)
        .await
    };
    let debit_count = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1",
        )
        .bind(&route.key)
        .fetch_one(&h.pool)
        .await
    };
    let first_fence = first.item_fence.ok_or("first player item fence")?;
    let first_character =
        crate::gameplay_transport::canonical_uuid(first_fence.character_id.as_bytes());
    let second_character =
        crate::gameplay_transport::canonical_uuid(second_fence.character_id.as_bytes());
    assert!(read_claims().await?.is_empty());
    assert_eq!(debit_count().await?, 0);

    let lever = route
        .selector
        .native
        .as_ref()
        .ok_or("Dread Lord lever selector")?;
    let at = crate::map::overlay::TilePos {
        x: lever.position.x,
        y: lever.position.y,
        floor: lever.position.floor,
    };
    let key = placement_key(at, lever.ordinal).ok_or("lever placement")?;
    let map = owner.bundle_map().ok_or("lever bundle map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let mut target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    offering(owner, first_fence, diamond, 90001).await?;
    let activation_started = owner.owner_now().get();
    owner
        .states
        .quest_callbacks
        .interrupt_after_commit
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(use_lever(owner, first, &target).await.is_err());
    assert!(owner.has_pending_quest_callback(first.game_session_id));
    assert_eq!(read_claims().await?, [(first_character.clone(), 1)]);
    assert_eq!(debit_count().await?, 1);

    offering(owner, first_fence, diamond, 90004).await?;
    assert_eq!(
        use_lever(owner, &mut second, &target).await?,
        UseDisposition::Rejected
    );
    assert_eq!(read_claims().await?, [(first_character.clone(), 1)]);
    assert_eq!(debit_count().await?, 1);

    let original_generation = first.continuity.connection_generation;
    if check_stale_generation {
        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(*first, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
        *first = super::house_transfer_fixtures::resume_same_session(
            owner,
            first.game_session_id,
            &token,
            81,
            first.continuity.selected_capabilities.as_slice(),
        )
        .await?;
        assert_eq!(
            first.continuity.connection_generation,
            original_generation + 1
        );
    } else {
        assert!(owner.reconcile_quest_callbacks(first.game_session_id).await);
    }
    assert!(!owner.has_pending_quest_callback(first.game_session_id));
    let timer = map
        .facts
        .next_movement_decay_time()
        .ok_or("Dread Lord reset deadline")?;
    assert!(
        (activation_started + 4_000_000..=owner.owner_now().get() + 4_000_000).contains(&timer)
    );
    assert_eq!(map.facts.object_revision(key), target.expected_revision + 1);
    assert_eq!(map.facts.expire_movement_items(timer - 1), 0);
    assert_eq!(map.facts.expire_movement_items(timer), 1);
    assert_eq!(map.facts.object_revision(key), target.expected_revision + 2);

    target.expected_revision = map.facts.object_revision(key);
    owner.clock_origin -= std::time::Duration::from_secs(1);
    if check_stale_generation {
        let second_command = second.continuity.next_command_id;
        assert_eq!(first.continuity.next_command_id, second_command);
        owner
            .states
            .quest_callbacks
            .interrupt_after_commit
            .store(true, std::sync::atomic::Ordering::Release);
        assert!(use_lever(owner, &mut second, &target).await.is_err());
        assert!(owner.has_pending_quest_callback(second.game_session_id));
        assert_eq!(debit_count().await?, 2);
        reject_foreign_use_with_stale_generation(
            owner,
            *first,
            second.game_session_id,
            original_generation,
            second_command,
            &target,
        )
        .await?;
        assert!(owner.has_pending_quest_callback(second.game_session_id));
        assert!(!owner.has_pending_quest_callback(first.game_session_id));
        assert_eq!(debit_count().await?, 2);
        assert!(
            owner
                .reconcile_quest_callbacks(second.game_session_id)
                .await
        );
        assert!(!owner.has_pending_quest_callback(second.game_session_id));
    } else {
        assert_eq!(
            use_lever(owner, &mut second, &target).await?,
            UseDisposition::Committed
        );
    }
    let mut expected = [(first_character, 1), (second_character, 1)];
    expected.sort_unstable();
    assert_eq!(read_claims().await?, expected);
    assert_eq!(debit_count().await?, 2);
    Ok(())
}

async fn reject_foreign_use_with_stale_generation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    current: AdmittedSession,
    other_session: crate::foundation::GameSessionId,
    old_generation: u64,
    command_id: u64,
    target: &WorldObjectTarget,
) -> TestResult {
    use crate::gameplay_transport::connection::ConnectionEnd;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, FoundationProtocolError, MessageType, decode_protocol_error,
        decode_wire_envelope, encode_client_command_for_session,
    };
    let payload = encode_use_intent(target).map_err(debug)?;
    let frame = encode_client_command_for_session(
        old_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
        other_session.as_bytes(),
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        super::quest_world_callbacks_fixtures::boxed_quest_connection(&mut server, current, owner)
            .await
    };
    let driving = async {
        write_frame(&mut client, &frame).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::ProtocolError => {
                    let error = decode_protocol_error(envelope.payload()).map_err(debug)?;
                    return Ok::<_, Box<dyn std::error::Error>>(error.error_code);
                }
                MessageType::CommandResult => {
                    return Err("stale transport received a command result".into());
                }
                _ => {}
            }
        }
    };
    let (end, error) = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    assert_eq!(
        error?,
        FoundationProtocolError::StaleConnectionGeneration as u32
    );
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(after, FoundationProtocolError::StaleConnectionGeneration)
                if after.continuity.next_command_id == current.continuity.next_command_id
        ),
        "stale command ended with {end:?}"
    );
    Ok(())
}
