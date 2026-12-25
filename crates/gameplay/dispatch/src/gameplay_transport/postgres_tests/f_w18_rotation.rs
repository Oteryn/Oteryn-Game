use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, initialize_transfer_source,
    prepare_owned_session, prepare_transfer_scene,
};
use super::{TestResult, item_look_fixtures::seed_main_backpack};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::house_rotation::execute;
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::house::CAPABILITY_HOUSE_V1;
use oteryn_protocol_oteryn::house_rotation::{self as wire, Reply, Request, Target};
use oteryn_protocol_oteryn::house_transfer::{
    CAPABILITY_HOUSE_TRANSFER_V1, decode_house_transfer_refusal,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::{CommandStatus, house_podium as podium};

#[test]
fn f_w18_house_decorations_keep_custody_through_rotation_refusal_and_resume() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(
        "f_w18_house_decorations_keep_custody_through_rotation_refusal_and_resume",
        || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "f_w18_rotation", true, false)
                    .await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result?;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED f_w18_house_decorations_keep_custody_through_rotation_refusal_and_resume"
                );
                Ok(())
            })
        },
    )
}

async fn scenario(h: &Harness) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let active = controller.active().ok_or("active generation")?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: CAPABILITY_HOUSE_V1,
            requires: &[],
        },
        OfferedCapability {
            id: CAPABILITY_HOUSE_TRANSFER_V1,
            requires: &[],
        },
        OfferedCapability {
            id: podium::CAPABILITY_HOUSE_PODIUM_V1,
            requires: &[CAPABILITY_HOUSE_V1],
        },
        OfferedCapability {
            id: wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
            requires: &[CAPABILITY_HOUSE_V1],
        },
    ];
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        crate::foundation::RuntimeScopeRefV1::channel(
            deps.admitted.world_id,
            deps.admitted.channel_id,
        ),
        1,
        "policy-1",
        OFFERS,
    )
    .map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    source.continuity.selected_capabilities = SelectedCapabilities::select(
        OFFERS,
        &[
            CAPABILITY_HOUSE_V1,
            CAPABILITY_HOUSE_TRANSFER_V1,
            podium::CAPABILITY_HOUSE_PODIUM_V1,
            wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
        ],
    )
    .ok_or("House rotation capabilities")?;
    let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    transfer.extend(HOUSE.as_bytes());
    let (inside, transfer_reply) = owner
        .transfer_house(source, 1, &transfer)
        .await
        .ok_or("House transfer")?;
    let admitted = inside.ok_or_else(|| {
        format!(
            "House admission: {:?}",
            decode_house_transfer_refusal(&transfer_reply)
        )
    })?;

    let position = {
        let runtime = owner.runtime.lock().await;
        runtime
            .house_actor_state(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id,
            )
            .map_err(debug)?
            .position
    };
    assert_rotations(
        h,
        &owner,
        admitted,
        [position.x, position.y, i32::from(position.floor)],
    )
    .await
}

async fn assert_rotations(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    position: [i32; 3],
) -> TestResult {
    // Crystal 201189f8 data/items/items.xml:4704-4719 (chair), :4975-4982
    // (standing mirror), :60735-60744 and :60932-60941 (blue headboard),
    // :6460-6475 (piano), and :70957-70963 (Zaoan cabinet).
    let cycles: [(u8, &[u32]); 5] = [
        (71, &[2358, 2359, 2360, 2361, 2358]),
        (72, &[2453, 2454, 2453]),
        (73, &[32473, 32491, 32473]),
        (82, &[2959, 2962, 2960, 2961, 2959]),
        (83, &[37783, 37782]),
    ];
    // Crystal 201189f8 data/items/items.xml:51370, :65377, :70954 and
    // src/game/game.cpp:3054-3057 keep the source for unavailable targets.
    let unavailable = [(26099, 23397), (34276, 34277), (37782, 37883)];
    let keys = [
        2358, 2453, 32473, 34278, 26099, 34276, 37782, 2854, 17358, 2854, 42367, 2959, 37783,
    ]
    .map(key);
    let entries = keys.each_ref().map(|key| (key.as_str(), 1));
    seed_main_backpack(h, &entries).await?;
    place_furniture(h, position).await?;
    // Item 78 is the child of the cupboard, and item 80 stays carried.
    assert_eq!(
        move_child(owner, admitted).await?,
        LoopMoveResult::Committed
    );
    // The setup move uses a container at the actor's tile. Place the now
    // occupied fixture on the adjacent tile before testing controller recovery.
    let [x, y, floor] = position;
    let adjacent: Vec<_> = [x + 1, y, floor]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let moved = sqlx::query(
        "UPDATE game_item_house_interior_locations SET spatial_position=$1
        WHERE item_instance_id=encode($2,'hex')::uuid",
    )
    .bind(&adjacent)
    .bind(id(74).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(moved.rows_affected(), 1);
    tx.commit().await?;
    let footprint = footprint(h).await?;
    assert_eq!(footprint.len(), 11);
    let contents = contents(h).await?;
    assert_eq!(contents.len(), 1);
    let Reply::Catalogue(catalogue) = rotate_wire(owner, &mut admitted, &Request::Query(0)).await?
    else {
        return Err("initial rotation catalogue".into());
    };
    let mut instances = catalogue
        .entries
        .into_iter()
        .filter_map(|entry| match entry.target {
            Target::Item {
                item,
                expected_revision,
            } => Some((item, expected_revision)),
            Target::Base(_) => None,
        })
        .collect::<Vec<_>>();
    instances.sort_unstable();
    // The drawer (79) may rotate into its wardrobe in place (items.xml:35424-35427).
    let mut expected = (71..=77)
        .chain([79, 82, 83])
        .map(|item| (id(item), 1))
        .collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(instances, expected);
    assert!(!catalogue.more);

    for (item, cycle) in cycles {
        for (revision, pair) in (1..).zip(cycle.windows(2)) {
            assert_eq!(item_state(h, item).await?, (key(pair[0]), revision));
            let target = Target::Item {
                item: id(item),
                expected_revision: revision,
            };
            let Reply::Catalogue(catalogue) =
                rotate_wire(owner, &mut admitted, &Request::Query(0)).await?
            else {
                return Err("rotation catalogue".into());
            };
            assert!(
                catalogue.entries.iter().any(|entry| entry.target == target),
                "{target:?}"
            );
            assert_eq!(
                rotate_wire(owner, &mut admitted, &Request::Rotate(target)).await?,
                Reply::Applied(UseDisposition::Committed),
                "{pair:?}"
            );
            assert_eq!(item_state(h, item).await?, (key(pair[1]), revision + 1));
        }
    }
    for (item, (source, absent)) in (75..).zip(unavailable) {
        let native = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("native gameplay")?;
        assert!(native.item_policy(&key(absent), "definition-r1").is_none());
        let target = Target::Item {
            item: id(item),
            expected_revision: 1,
        };
        assert_eq!(
            rotate_wire(owner, &mut admitted, &Request::Rotate(target)).await?,
            Reply::Applied(UseDisposition::Committed)
        );
        assert_eq!(item_state(h, item).await?, (key(source), 1));
    }
    assert_podium_refusals(h, owner, &mut admitted).await?;
    assert_cupboard_resume(h, owner, admitted).await?;
    assert_eq!(self::footprint(h).await?, footprint);
    assert_eq!(self::contents(h).await?, contents);
    let receipts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(receipts, 15, "fourteen turns and one cupboard write");
    for (item, expected) in [
        (71, (2358, 5)),
        (72, (2453, 3)),
        (73, (32473, 3)),
        (82, (2959, 5)),
        (83, (37782, 2)),
    ] {
        assert_eq!(item_state(h, item).await?, (key(expected.0), expected.1));
    }
    Ok(())
}

async fn assert_podium_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    const RAT: &str = "oteryn:creature.rat";
    let kills =
        crate::gameplay_transport::charm_progression::bestiary_race_completion_threshold(RAT)
            .ok_or("Rat bestiary threshold")?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_bestiary_progress(character_id,race_key,kill_count,
             committed_character_revision,last_bestiary_occurrence_id)
         VALUES(encode($1,'hex')::uuid,$2,$3,2,'018f0000-0000-7000-8000-000000000001')",
    )
    .bind(id(41).as_slice())
    .bind(RAT)
    .bind(i64::from(kills))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut set = podium::SetRequest {
        item: id(81),
        expected_revision: 0,
        display_kind: 3,
        direction: 1,
        key: RAT.into(),
    };
    assert_eq!(
        set_podium(owner, admitted, &set).await?,
        (
            CommandStatus::Accepted,
            podium::SetResult::Accepted { revision: 1 }.encode()
        )
    );
    let stored = podium_row(h).await?;
    assert_eq!(stored["revision"], 1);
    assert_eq!(stored["display_key"], RAT);
    assert_eq!(stored["display_variant"]["direction"], 1);
    let instance = item_state(h, 81).await?;
    let matrix = [
        (0, 3, 1, RAT, Some(podium::SetRefusal::Changed)),
        (
            1,
            3,
            1,
            "oteryn:creature.w18_missing",
            Some(podium::SetRefusal::UnknownContent),
        ),
        (1, 1, 1, RAT, Some(podium::SetRefusal::WrongDisplay)),
        (1, 3, 4, RAT, None),
        (1, 4, 1, RAT, None),
    ];
    for (revision, kind, direction, key, refusal) in matrix {
        set.expected_revision = revision;
        set.display_kind = kind;
        set.direction = direction;
        set.key = key.into();
        let expected = refusal.map_or((CommandStatus::Rejected, vec![]), |refusal| {
            (
                CommandStatus::Accepted,
                podium::SetResult::Refused(refusal).encode(),
            )
        });
        assert_eq!(
            set_podium(owner, admitted, &set).await?,
            expected,
            "{set:?}"
        );
        assert_eq!(podium_row(h).await?, stored);
        assert_eq!(item_state(h, 81).await?, instance);
    }
    // Set the access fixture without running a production House move-out.
    let fence_house =
        async |operation: Option<&str>| -> TestResult {
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
            "UPDATE game_house_properties SET content_fence_operation=$1::uuid WHERE house_key=$2",
        )
        .bind(operation).bind(HOUSE).execute(&mut *tx).await?;
            tx.commit().await?;
            Ok(())
        };
    fence_house(Some("018f0000-0000-7000-8000-000000000001")).await?;
    set.display_kind = 3;
    let refused = set_podium(owner, admitted, &set).await;
    fence_house(None).await?;
    assert_eq!(
        refused?,
        (
            CommandStatus::Accepted,
            podium::SetResult::Refused(podium::SetRefusal::NoAccess).encode()
        )
    );
    assert_eq!(podium_row(h).await?, stored);
    assert_eq!(item_state(h, 81).await?, instance);
    Ok(())
}

async fn podium_row(h: &Harness) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT to_jsonb(p) FROM game_house_podium_displays p
        WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(81).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn set_podium(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    set: &podium::SetRequest,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    // The encoder refuses a display kind or direction out of range, so those two bytes are
    // written behind it: the refusal under test is the server's.
    let mut payload = podium::SetRequest {
        display_kind: 1,
        direction: 0,
        ..set.clone()
    }
    .encode()
    .ok_or("podium SET payload")?;
    payload[24..26].copy_from_slice(&[set.display_kind, set.direction]);
    let id = admitted.continuity.next_command_id;
    super::guild_wire_fixtures::exchange(owner, admitted, id, podium::COMMAND_SET, &payload).await
}

async fn assert_cupboard_resume(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    assert!(
        owner
            .read_house_resume(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id
            )
            .await?,
        "the resident's tile permits resume"
    );
    // Crystal 201189f8 data/items/items.xml:65380 maps the occupied cupboard to 34276.
    let cupboard = Request::Rotate(Target::Item {
        item: id(74),
        expected_revision: 1,
    });
    let payload = cupboard.encode().ok_or("cupboard intent")?;
    let (stream, reference) = super::item_mutation_receipt::reserve(owner, &admitted, &payload)?;
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            admitted.runtime_actor.ok_or("House actor")?,
            admitted.game_session_id,
            admitted.item_fence.ok_or("House fence")?,
        )
        .map_err(debug)?
    }
    .with_rotation(1);
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let intent = wire::COMMAND
        .to_be_bytes()
        .into_iter()
        .chain(payload.iter().copied())
        .collect();
    let request = crate::durability::consume_transform::ConsumeTransformRequest {
        command: reference,
        source: id(74),
        target: None,
        intent,
    };
    owner.mark_item_mutation(
        reference,
        crate::gameplay_transport::session_ingress::ItemMutationReceipt::HouseItemRotation {
            house: context.house().clone(),
            request: request.clone(),
            reply: crate::gameplay_transport::session_ingress::RotationReply::House,
        },
    );
    // Arm the durable writer so the fault cannot land on ingress's read-only receipt probe.
    let (result, committed) = crate::durability::with_stalled_commit_response(
        h.root
            .consume_transform_in_house(owner.holder, context, request, native),
    )
    .await;
    assert!(committed, "cupboard rotation reached COMMIT");
    assert!(
        matches!(
            result,
            Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
        ),
        "{result:?}"
    );
    owner.states.command_ingress.wait_for_use_receipt(reference);
    drop(stream);
    assert_eq!(item_state(h, 74).await?, (key(34276), 2));
    h.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control(admitted, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let (mut successor, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        admitted,
        reference,
        wire::COMMAND,
        &payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        Reply::decode(&reply),
        Some(Reply::Applied(UseDisposition::Committed))
    );
    assert_eq!(item_state(h, 74).await?, (key(34276), 2));
    let mut stale = successor;
    stale.item_fence = admitted.item_fence;
    let current = Request::Rotate(Target::Item {
        item: id(74),
        expected_revision: 2,
    });
    assert_eq!(
        execute(owner, stale, successor.continuity.next_command_id, current).await,
        Some(Reply::Applied(UseDisposition::StaleState))
    );
    assert_eq!(
        rotate_wire(owner, &mut successor, &cupboard).await?,
        Reply::Applied(UseDisposition::StaleState)
    );
    // The placed drawer turns into its wardrobe (items.xml:35424-35427).
    let request = Request::Rotate(Target::Item {
        item: id(79),
        expected_revision: 1,
    });
    assert_eq!(
        rotate_wire(owner, &mut successor, &request).await?,
        Reply::Applied(UseDisposition::Committed),
        "item 79"
    );
    assert_eq!(item_state(h, 79).await?, (key(17356), 2));
    // The carried backpack has no House placement.
    let before = item_state(h, 80).await?;
    let request = Request::Rotate(Target::Item {
        item: id(80),
        expected_revision: 1,
    });
    assert_eq!(
        rotate_wire(owner, &mut successor, &request).await?,
        Reply::Applied(UseDisposition::NotPossible),
        "item 80"
    );
    assert_eq!(item_state(h, 80).await?, before);
    let command = successor.continuity.next_command_id;
    let (status, projection) = super::guild_wire_fixtures::exchange(
        owner,
        &mut successor,
        command,
        podium::COMMAND_PROJECTION,
        &id(81),
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        podium::Projection::decode(&projection),
        Some(Some(podium::Projection {
            podium_kind: 3,
            display_kind: 3,
            direction: 1,
            revision: 1,
            key: "oteryn:creature.rat".into(),
        }))
    );
    assert_eq!(item_state(h, 74).await?, (key(34276), 2));
    Ok(())
}

async fn rotate_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    request: &Request,
) -> TestResult<Reply> {
    let payload = request.encode().ok_or("rotation intent")?;
    let id = admitted.continuity.next_command_id;
    let (status, payload) =
        super::guild_wire_fixtures::exchange(owner, admitted, id, wire::COMMAND, &payload).await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    Reply::decode(&payload).ok_or_else(|| "rotation reply".into())
}

fn key(item: u32) -> String {
    format!("oteryn:item.tibia.i{item}")
}

async fn move_child(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<LoopMoveResult> {
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    Ok(owner
        .move_loop_item(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 500,
                item_fence: admitted.item_fence,
            },
            LoopMove {
                item: ItemKey::Instance(id(78)),
                count: None,
                target: LoopTarget::Container(ItemKey::Instance(id(74))),
                slot: None,
            },
        )
        .await)
}

async fn footprint(h: &Harness) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "SELECT to_jsonb(l) FROM game_item_house_interior_locations l ORDER BY item_instance_id",
    )
    .fetch_all(&h.pool)
    .await?)
}

async fn contents(h: &Harness) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_array(to_jsonb(n), to_jsonb(i), to_jsonb(p)) FROM game_item_nested_entries n
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_house_nested_reclaim_provenance p USING (item_instance_id)
         WHERE n.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY n.placement_ordinal")
        .bind(id(74).as_slice()).fetch_all(&h.pool).await?)
}

async fn place_furniture(h: &Harness, position: [i32; 3]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id IN (SELECT encode(ids,'hex')::uuid FROM unnest($1::bytea[]) AS ids)")
        .bind((71..=83).filter(|item| ![78, 80].contains(item)).map(|n| id(n).to_vec()).collect::<Vec<_>>()).execute(&mut *tx).await?;
    let position_bytes = |position: [i32; 3]| {
        position
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect::<Vec<_>>()
    };
    let [x, y, floor] = position;
    let main = position_bytes(position);
    let adjacent = position_bytes([x + 1, y, floor]);
    for location in [&main, &adjacent] {
        sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
            .bind(id(42).as_slice()).bind(HOUSE).bind(location).execute(&mut *tx).await?;
    }
    for item in (71..=83).filter(|item| ![78, 80].contains(item)) {
        let location = if item == 74 { &main } else { &adjacent };
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,encode($1,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(location)
            .bind(i64::from(item - 70)).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($1,'hex')::uuid,1)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn item_state(h: &Harness, item: u8) -> TestResult<(String, u64)> {
    let (key, revision): (String, String) = sqlx::query_as(
        "SELECT definition_production_key, state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(item).as_slice()).fetch_one(&h.pool).await?;
    Ok((key, revision.parse()?))
}
