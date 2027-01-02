use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{
    HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentRequest,
};
use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::{CommandStatus, house_wrap as wire};

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const POSITION: [i32; 3] = [32310, 32804, 7];
const KIT: &str = "oteryn:item.tibia.i6371";
const OVEN: &str = "oteryn:item.tibia.i6355";
// Crystal 201189f8 data-crystal/scripts/actions/other/construction_kits.lua: the hireling's
// chair kit and Hairycles' statue kit.
const CHAIR_KIT: &str = "oteryn:item.tibia.i2775";
const CHAIR: &str = "oteryn:item.tibia.i2374";
const STATUE_KIT: &str = "oteryn:item.tibia.i5086";
const DECORATION_KIT: &str = "oteryn:item.tibia.i23398";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Place,
    WrongPosition,
    AclLoss,
    Occupied,
    LostAck,
    DestroyFence,
    BoughtChair,
    StoreFurniture,
    ShopFurniture,
}

#[test]
fn ordinary_oven_kit_becomes_one_placed_oven() -> TestResult {
    run_case(Case::Place, "ordinary_oven_kit_becomes_one_placed_oven")
}

#[test]
fn construction_kit_refuses_a_position_outside_the_house() -> TestResult {
    run_case(
        Case::WrongPosition,
        "construction_kit_refuses_a_position_outside_the_house",
    )
}

#[test]
fn construction_kit_remains_carried_when_house_edit_access_is_revoked() -> TestResult {
    run_case(
        Case::AclLoss,
        "construction_kit_remains_carried_when_house_edit_access_is_revoked",
    )
}

#[test]
fn construction_kit_cannot_replace_an_occupied_house_tile() -> TestResult {
    run_case(
        Case::Occupied,
        "construction_kit_cannot_replace_an_occupied_house_tile",
    )
}

#[test]
fn construction_kit_replays_after_lost_ack_with_one_placement() -> TestResult {
    run_case(
        Case::LostAck,
        "construction_kit_replays_after_lost_ack_with_one_placement",
    )
}

#[test]
fn destroy_observed_before_generation_advance_cannot_retire_furniture() -> TestResult {
    run_case(
        Case::DestroyFence,
        "destroy_observed_before_generation_advance_cannot_retire_furniture",
    )
}

#[test]
fn bought_chair_kit_is_placed_once_and_then_needs_its_own_wrap() -> TestResult {
    run_case(
        Case::BoughtChair,
        "bought_chair_kit_is_placed_once_and_then_needs_its_own_wrap",
    )
}

#[test]
fn store_furniture_kit_stays_with_its_buyer_in_the_house() -> TestResult {
    run_case(
        Case::StoreFurniture,
        "store_furniture_kit_stays_with_its_buyer_in_the_house",
    )
}

#[test]
fn shop_furniture_is_bought_as_kits_and_unwraps_in_the_house() -> TestResult {
    run_case(
        Case::ShopFurniture,
        "shop_furniture_is_bought_as_kits_and_unwraps_in_the_house",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "f_i10_kit", true, false).await?;
                let result = Box::pin(scenario(&h, case)).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I10 kit scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    let admission = prepare_owned_session_request(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let base = Dependencies::new()?;
    let world = super::house_wrap_fixtures::walkable_house_bundle(
        base.admitted.world_id,
        base.admitted.channel_id,
    )?;
    let (controller, native_pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            base.admitted.world_id,
            None,
        );
    let active = controller.active().ok_or("active House generation")?;
    let room = native_pin.qualified_room().clone();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &native_pin).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id,revision)
         VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING",
    )
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    let reconnects = case == Case::LostAck;
    if reconnects {
        let (session, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(base.admitted.game_session_id)
            .await?;
        let fence =
            crate::gameplay_transport::item_fence_of(session).ok_or("source equipment fence")?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                active.identity().server_artifact_digest(),
                admission.operation(),
            )
            .await
            .map_err(debug)?;
    }
    let pin = ChannelContentPin::from_activation(
        base.admitted.world_id,
        1,
        active.identity().server_artifact_digest(),
        native_pin.identity().client_artifact_digest(),
        native_pin.frame_binding().digest(),
        if reconnects {
            native_pin.qualified_room().map_revision_digest()
        } else {
            [4; 32]
        },
        (32309, 32805, 7),
    );
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: 4,
            requires: &[6],
        },
        OfferedCapability {
            id: 6,
            requires: &[],
        },
        OfferedCapability {
            id: 49,
            requires: &[],
        },
        OfferedCapability {
            id: 86,
            requires: &[],
        },
        OfferedCapability {
            id: 207,
            requires: &[49],
        },
    ];
    owner.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[], crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id),
            1, "policy-1", OFFERS,
        ).map_err(debug)?;
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 32309,
                    y: 32805,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    let owner_id = if case == Case::AclLoss {
        super::house_transfer_fixtures::create_other_house_owner(h, &authority, &evidence.evidence)
            .await?
    } else {
        id(41)
    };
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(owner_id.as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
    h.root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: HouseId::new(deps.admitted.world_id, HOUSE).ok_or("house")?,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    if case == Case::AclLoss {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id)
             VALUES(encode($1,'hex')::uuid,$2,'subowner',encode($3,'hex')::uuid)",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let role: String = sqlx::query_scalar(
            "SELECT role FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(id(41).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(role, "SUBOWNER");
    }
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 49, 86, 207])
            .ok_or("kit placement capability")?;
    let kits = if case == Case::ShopFurniture {
        buy_shop_furniture(h, &owner, &admitted).await?
    } else {
        Vec::new()
    };
    let mut body = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    body.extend(HOUSE.as_bytes());
    let (inside, _) = owner
        .transfer_house(admitted, 1, &body)
        .await
        .ok_or("House transfer result")?;
    let mut admitted = inside.ok_or("House transfer admission")?;

    let location = POSITION.map(i32::to_be_bytes).concat();
    let proven_kit = matches!(case, Case::Occupied | Case::LostAck);
    let original_position = [POSITION[0] + 1, POSITION[1], POSITION[2]];
    let original_location = original_position.map(i32::to_be_bytes).concat();
    let entries = if proven_kit {
        Vec::new()
    } else if case == Case::DestroyFence {
        vec![("oteryn:item.tibia.i3280", 1)]
    } else if case == Case::BoughtChair {
        vec![(CHAIR_KIT, 1), (STATUE_KIT, 1)]
    } else if case == Case::StoreFurniture {
        vec![(DECORATION_KIT, 1), (DECORATION_KIT, 1)]
    } else {
        vec![(KIT, 1)]
    };
    if case != Case::ShopFurniture {
        super::item_look_fixtures::seed_main_backpack(h, &entries).await?;
    }
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for position in [&location, &original_location] {
        sqlx::query(
            "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(id(42).as_slice()).bind(HOUSE).bind(position)
        .execute(&mut *tx).await?;
    }
    let mut placed = Vec::new();
    if proven_kit {
        placed.push((71, OVEN, &original_location));
    }
    if case == Case::Occupied {
        placed.push((75, OVEN, &location));
    }
    if case == Case::DestroyFence {
        placed.push((75, "oteryn:item.tibia.i2295", &location));
    }
    for (item, definition, position) in placed {
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
              definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($4,'hex')::uuid)",
        ).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(definition)
            .bind(id(item + 1).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(position)
            .bind(id(item + 1).as_slice()).execute(&mut *tx).await?;
        sqlx::query(
            "INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,
                reclaim_subject_character_id,placement_transaction_id,provenance_revision)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)",
        ).bind(id(item).as_slice()).bind(id(42).as_slice()).bind(HOUSE)
            .bind(owner_id.as_slice()).bind(id(item + 1).as_slice()).execute(&mut *tx).await?;
    }
    if case == Case::AclLoss {
        let revoked = sqlx::query(
            "DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid
             AND house_key=$2 AND list_key='subowner' AND character_id=encode($3,'hex')::uuid",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(revoked.rows_affected(), 1);
    }
    tx.commit().await?;

    if case == Case::DestroyFence {
        return destroy_across_generation_advance(h, &owner, admitted).await;
    }
    if case == Case::BoughtChair {
        return place_and_wrap_a_bought_chair(h, &owner, admitted, &location).await;
    }

    if case == Case::StoreFurniture {
        return place_and_wrap_store_furniture(h, &owner, admitted).await;
    }

    if case == Case::ShopFurniture {
        return place_and_wrap_shop_furniture(h, &owner, admitted, &kits).await;
    }

    if proven_kit {
        let wrap = wire::Request {
            action: wire::Action::Wrap,
            item: id(71),
            expected_revision: 1,
            acl_revision: 1,
            position: original_position,
        };
        let rows = super::store_fixtures::serve(
            &owner,
            &mut admitted,
            &[(wire::COMMAND_WRAP, wrap.encode())],
        )
        .await?;
        assert_eq!(
            rows,
            [(CommandStatus::Accepted, wire::Reply::Committed(2).encode())]
        );
        assert_custody(h, None, 2, 1).await?;
    }

    let request = wire::Request {
        action: wire::Action::Unwrap,
        item: id(71),
        expected_revision: 1 + u64::from(proven_kit),
        acl_revision: 1,
        position: if case == Case::WrongPosition {
            [0, 0, 7]
        } else {
            POSITION
        },
    };
    let command = (wire::COMMAND_WRAP, request.encode());
    if case == Case::LostAck {
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::connection::ControlLossResult;
        let reference = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
        );
        let last_sequence = admitted.continuity.server_sequence;
        let (rows, stalled) =
            crate::durability::house_wrap::with_house_wrap_stalled_commit_response(Box::pin(
                super::store_fixtures::serve(&owner, &mut admitted, std::slice::from_ref(&command)),
            ))
            .await;
        assert!(
            stalled,
            "the kit placement must commit before the reply is lost"
        );
        assert!(rows?.is_empty());
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
        assert_custody(h, Some(&location), 3, 2).await?;
        h.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control(admitted, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let (_, reply) = super::item_mutation_receipt::resume_replay_command(
            &owner,
            admitted,
            reference,
            command.0,
            &command.1,
            last_sequence,
        )
        .await?;
        assert_eq!(wire::Reply::decode(&reply), Some(wire::Reply::Committed(3)));
        assert!(
            !owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
        return assert_custody(h, Some(&location), 3, 2).await;
    }

    let rows = super::store_fixtures::serve(&owner, &mut admitted, &[command]).await?;
    let actual: Vec<_> = rows
        .iter()
        .map(|(status, reply)| (*status, wire::Reply::decode(reply)))
        .collect();
    let place = case == Case::Place;
    let expected = if place {
        // Crystal 201189f8 data-crystal/scripts/actions/other/construction_kits.lua:45,68-75
        // gives kit 6371 the oven target after construction on a House tile.
        (CommandStatus::Accepted, Some(wire::Reply::Committed(2)))
    } else {
        let refusal = if case == Case::AclLoss {
            wire::Refusal::NoAccess
        } else {
            wire::Refusal::Blocked
        };
        (CommandStatus::Rejected, Some(wire::Reply::Refused(refusal)))
    };
    assert_eq!(actual, [expected]);
    let changes = u64::from(proven_kit) + u64::from(place);
    assert_custody(
        h,
        place.then_some(location.as_slice()),
        1 + changes,
        changes,
    )
    .await?;
    if case == Case::Occupied {
        let occupant: (String, i16, i64, Vec<u8>) = sqlx::query_as(
            "SELECT definition_production_key,lifecycle,quantity,spatial_position
             FROM game_item_instances JOIN game_item_house_interior_locations USING(item_instance_id)
             WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(id(75).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(occupant, (OVEN.into(), 1, 1, location));
    }
    Ok(())
}

async fn assert_custody(
    h: &Harness,
    position: Option<&[u8]>,
    revision: u64,
    receipts: u64,
) -> TestResult {
    let row: (String,i16,i64,String,Option<Vec<u8>>,bool) = sqlx::query_as(
        "SELECT i.definition_production_key,i.lifecycle,i.quantity,i.state_revision::text,p.spatial_position,
                EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id)
         FROM game_item_instances i LEFT JOIN game_item_house_interior_locations p USING(item_instance_id)
         WHERE i.item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    let placed = position.is_some();
    assert_eq!(
        row,
        (
            if placed { OVEN } else { KIT }.into(),
            1,
            1,
            revision.to_string(),
            position.map(<[u8]>::to_vec),
            !placed,
        )
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_furniture_wrap_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(u64::try_from(count)?, receipts);
    Ok(())
}

/// The first placement needs no earlier wrap; every later one does (migrations 5221 and 5224).
async fn place_and_wrap_a_bought_chair(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    location: &[u8],
) -> TestResult {
    use wire::Action::{Unwrap, Wrap};

    let refused = wire::Reply::Refused(wire::Refusal::NotWrapable);
    let mut act = async |action, item, expected_revision| -> TestResult<wire::Reply> {
        let request = wire::Request {
            action,
            item: id(item),
            expected_revision,
            acl_revision: 1,
            position: POSITION,
        };
        let command = (wire::COMMAND_WRAP, request.encode());
        let rows = super::store_fixtures::serve(owner, &mut admitted, &[command]).await?;
        let [(status, reply)] = rows.as_slice() else {
            return Err(format!("one wrap reply expected, got {}", rows.len()).into());
        };
        let reply = wire::Reply::decode(reply).ok_or("wrap reply")?;
        let accepted = matches!(reply, wire::Reply::Committed(_));
        assert_eq!(*status == CommandStatus::Accepted, accepted);
        Ok(reply)
    };
    // (definition, state revision, position in the House, carried in the backpack)
    let stored = async |item| -> TestResult<(String, String, Option<Vec<u8>>, bool)> {
        Ok(sqlx::query_as(
            "SELECT i.definition_production_key,i.state_revision::text,p.spatial_position,
                    EXISTS(SELECT 1 FROM game_item_container_entries WHERE item_instance_id=i.item_instance_id)
             FROM game_item_instances i LEFT JOIN game_item_house_interior_locations p USING(item_instance_id)
             WHERE i.item_instance_id=encode($1,'hex')::uuid AND i.lifecycle=1 AND i.quantity=1",
        )
        .bind(id(item).as_slice())
        .fetch_one(&h.pool)
        .await?)
    };
    let count = async || -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM game_item_instances")
                .fetch_one(&h.pool)
                .await?,
        )
    };
    let items = count().await?;
    let placed = |revision: &str| {
        (
            CHAIR.to_owned(),
            revision.to_owned(),
            Some(location.to_vec()),
            false,
        )
    };
    let carried = |key: &str, revision: &str| (key.to_owned(), revision.to_owned(), None, true);

    assert_eq!(act(Unwrap, 71, 1).await?, wire::Reply::Committed(2));
    assert_eq!(stored(71).await?, placed("2"));
    // The placed chair is no kit, so it cannot be placed a second time.
    assert_eq!(act(Unwrap, 71, 2).await?, refused);
    // It wraps into the common decoration kit; that wrap is what allows the next placement.
    assert_eq!(act(Wrap, 71, 2).await?, wire::Reply::Committed(3));
    assert_eq!(stored(71).await?, carried(DECORATION_KIT, "3"));
    assert_eq!(act(Unwrap, 71, 3).await?, wire::Reply::Committed(4));
    assert_eq!(stored(71).await?, placed("4"));
    assert_eq!(act(Wrap, 71, 4).await?, wire::Reply::Committed(5));

    // A kit definition with wrap history has no origin of its own any more: the chair kit
    // after its wraps, and a statue kit that was already placed once.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_item_instances SET definition_production_key=$2
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .bind(CHAIR_KIT)
    .execute(&mut *tx)
    .await?;
    let history = sqlx::query(
        "INSERT INTO game_house_furniture_wrap_receipts(transaction_id,game_session_id,command_id,
            character_id,item_instance_id,world_id,house_key,intent,action,before_item,after_key,
            house_location,inventory_location)
         SELECT game_character_uuid_v7(),game_session_id,900,character_id,encode($2,'hex')::uuid,
            world_id,house_key,intent,action,before_item,after_key,house_location,inventory_location
         FROM game_house_furniture_wrap_receipts
         WHERE item_instance_id=encode($1,'hex')::uuid AND action=2
         ORDER BY command_id LIMIT 1",
    )
    .bind(id(71).as_slice())
    .bind(id(72).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(history.rows_affected(), 1);
    tx.commit().await?;
    assert_eq!(act(Unwrap, 71, 5).await?, refused);
    assert_eq!(stored(71).await?, carried(CHAIR_KIT, "5"));
    assert_eq!(act(Unwrap, 72, 1).await?, refused);
    assert_eq!(stored(72).await?, carried(STATUE_KIT, "1"));
    assert_eq!(count().await?, items, "a conversion never adds an item");

    installed_kit_pairs_match_the_catalogue(h).await
}

/// Crystal 201189f8 src/game/game.cpp:4897-5083: a bought kit unwraps into its furniture,
/// wraps back, and serves nobody but its buyer.
async fn place_and_wrap_store_furniture(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use wire::Action::{Unwrap, Wrap};

    // Item 71 was bought by this character, item 72 by somebody else.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, buyer) in [(71, 41), (72, 99)] {
        sqlx::query(
            "INSERT INTO game_item_bindings(item_instance_id,world_id,character_id,cause)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,'STORE_PURCHASE')",
        )
        .bind(id(item).as_slice())
        .bind(id(42).as_slice())
        .bind(id(buyer).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_house_store_kits(item_instance_id,operation_id,target_key)
             VALUES(encode($1,'hex')::uuid,encode($1,'hex')::uuid,$2)",
        )
        .bind(id(item).as_slice())
        .bind(CHAIR)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    let refused = wire::Reply::Refused(wire::Refusal::NotWrapable);
    for (action, item, revision, reply, key) in [
        (Unwrap, 72, 1, refused, DECORATION_KIT),
        (Unwrap, 71, 1, wire::Reply::Committed(2), CHAIR),
        (Wrap, 71, 2, wire::Reply::Committed(3), DECORATION_KIT),
        (Unwrap, 71, 3, wire::Reply::Committed(4), CHAIR),
    ] {
        let request = wire::Request {
            action,
            item: id(item),
            expected_revision: revision,
            acl_revision: 1,
            position: POSITION,
        };
        let command = (wire::COMMAND_WRAP, request.encode());
        let rows = super::store_fixtures::serve(owner, &mut admitted, &[command]).await?;
        let replies: Vec<_> = rows
            .iter()
            .map(|(_, reply)| wire::Reply::decode(reply))
            .collect();
        assert_eq!(replies, [Some(reply)]);
        let stored: String = sqlx::query_scalar(
            "SELECT definition_production_key FROM game_item_instances
             WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
        )
        .bind(id(item).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, key);
    }
    Ok(())
}

/// Crystal 201189f8 src/game/game.cpp:2761-2767: a shop hands over one kit for each unit of
/// furniture. Returns the kits of a purchase of one and of a purchase of three.
async fn buy_shop_furniture(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<Vec<[u8; 16]>> {
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::durability::npc_trade::{
        NpcTradeCause, NpcTradeCoins, NpcTradeError, NpcTradeOutcome, NpcTradeRequest, NpcTradeSide,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};

    const GOLD: &str = "oteryn:item.tibia.i3031";
    let mut entries = vec![(GOLD, 100)];
    entries.extend([("oteryn:item.tibia.i3028", 1); 13]);
    super::item_look_fixtures::seed_main_backpack(h, &entries).await?;

    let native = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .ok_or("native catalogue")?;
    let item = |key: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    };
    let facts = |key: &str| generation_item_facts(native, &item(key)).map_err(debug);
    let fence = admitted.item_fence.ok_or("item fence")?;
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await?
        .ok_or("main backpack")?;
    let backpack = generation_item_facts(native, &backpack.backpack.definition).map_err(debug)?;
    let coins = {
        let runtime = owner.runtime.lock().await;
        let (gold, platinum, crystal) =
            crate::gameplay_transport::npc_command::bank_coin_definitions(owner, &runtime)
                .ok_or("coin definitions")?;
        NpcTradeCoins {
            gold,
            platinum,
            crystal,
        }
    };
    let kit = facts(DECORATION_KIT)?;
    let request = |tag: u8, quantity: u32, unit_price: u64| -> TestResult<NpcTradeRequest> {
        Ok(NpcTradeRequest {
            shopping_bag: None,
            include_equipped: false,
            fluid_subtype: None,
            full_charges: None,
            cause: NpcTradeCause {
                npc_key: "oteryn:npc.john".into(),
                catalogue_revision: 1,
                offer_index: 8,
                side: NpcTradeSide::Buy,
                occurrence: id(tag),
            },
            command: CommandRef::new(
                admitted.game_session_id,
                CommandId::new(u64::from(tag)).map_err(debug)?,
            ),
            quantity,
            unit_price,
            offer_count: 1,
            item: kit.clone(),
            transaction_id: id(tag + 1),
            event_id: id(tag + 2),
            occurred_at_unix_ms: 1_790_000_000_000,
            output_item_instance_ids: [id(tag + 3), id(tag + 4), id(tag + 5)],
            coins: coins.clone(),
            backpack: backpack.clone(),
        })
    };
    let weights = NativeItemWeights(native);
    let buy = async |request: NpcTradeRequest, target: &str| {
        h.root.await_ready().await?;
        TestResult::Ok(
            owner
                .root
                .commit_npc_shop_buy(
                    owner.character,
                    owner.holder,
                    fence,
                    request,
                    &weights,
                    None,
                    None,
                    Some(item(target)),
                )
                .await,
        )
    };
    // (gold, trades, kits, provenance rows)
    let state = async || -> TestResult<(i64, i64, i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT (SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances
                     WHERE lifecycle=1 AND definition_production_key=$1),
                    (SELECT count(*) FROM game_npc_trades),
                    (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$2),
                    (SELECT count(*) FROM game_house_shop_kits)",
        )
        .bind(GOLD)
        .bind(DECORATION_KIT)
        .fetch_one(&h.pool)
        .await?)
    };
    let one = request(100, 1, 10)?;
    let NpcTradeOutcome::Committed(first) = buy(one.clone(), CHAIR).await?.map_err(debug)? else {
        return Err("a first purchase commits".into());
    };
    assert_eq!(state().await?, (90, 1, 1, 1));
    // The same command answers with the same kit; another furniture is another purchase.
    let replay = buy(one.clone(), CHAIR).await?.map_err(debug)?;
    assert_eq!(replay, NpcTradeOutcome::AlreadyCommitted(first.clone()));
    let other = buy(one, "oteryn:item.tibia.i2375").await?;
    assert!(matches!(other, Err(NpcTradeError::ConflictingOccurrence)));
    // The furniture must be wrappable; the proof of the table refuses the whole trade.
    let sword = buy(request(110, 1, 10)?, "oteryn:item.tibia.i3264").await?;
    assert!(matches!(sword, Err(NpcTradeError::Unavailable(_))));
    assert_eq!(state().await?, (90, 1, 1, 1));
    // Six places are left at first and one kit took one: six more kits do not fit.
    let six = buy(request(120, 6, 10)?, CHAIR).await?;
    assert!(matches!(six, Err(NpcTradeError::DoesNotFit)), "{six:?}");
    let poor = buy(request(130, 3, 31)?, CHAIR).await?;
    assert!(
        matches!(poor, Err(NpcTradeError::InsufficientFunds)),
        "{poor:?}"
    );
    assert_eq!(state().await?, (90, 1, 1, 1));
    let NpcTradeOutcome::Committed(second) =
        buy(request(140, 3, 20)?, CHAIR).await?.map_err(debug)?
    else {
        return Err("a purchase of three commits".into());
    };
    assert_eq!(state().await?, (30, 2, 4, 4));
    assert!(
        sqlx::query("UPDATE game_house_shop_kits SET target_key='oteryn:item.tibia.i2375'")
            .execute(&h.pool)
            .await
            .is_err(),
        "the furniture of a kit cannot be replaced"
    );
    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_house_shop_kits k JOIN game_item_instances i USING(item_instance_id)
         WHERE k.target_key=$1 AND k.mint_transaction_id=i.minted_transaction_id AND i.quantity=1",
    )
    .bind(CHAIR)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(rows, 4);
    Ok(first
        .lines
        .iter()
        .chain(&second.lines)
        .filter(|line| line.kind == crate::durability::npc_trade::NpcTradeLineKind::ItemMint)
        .map(|line| line.item_instance_id)
        .collect())
}

/// Two kits of the shop become furniture, and the first one can be wrapped and placed again.
async fn place_and_wrap_shop_furniture(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    kits: &[[u8; 16]],
) -> TestResult {
    use wire::Action::{Unwrap, Wrap};

    let [first, second, ..] = kits else {
        return Err(format!("four kits expected, got {}", kits.len()).into());
    };
    assert_eq!(kits.len(), 4);
    for (action, item, revision, key) in [
        (Unwrap, first, 1, CHAIR),
        (Wrap, first, 2, DECORATION_KIT),
        (Unwrap, second, 1, CHAIR),
        (Wrap, second, 2, DECORATION_KIT),
        (Unwrap, first, 3, CHAIR),
    ] {
        let request = wire::Request {
            action,
            item: *item,
            expected_revision: revision,
            acl_revision: 1,
            position: POSITION,
        };
        let command = (wire::COMMAND_WRAP, request.encode());
        let rows = super::store_fixtures::serve(owner, &mut admitted, &[command]).await?;
        let replies: Vec<_> = rows
            .iter()
            .map(|(_, reply)| wire::Reply::decode(reply))
            .collect();
        assert_eq!(replies, [Some(wire::Reply::Committed(revision + 1))]);
        let stored: String = sqlx::query_scalar(
            "SELECT definition_production_key FROM game_item_instances
             WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1",
        )
        .bind(item.as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stored, key);
    }
    Ok(())
}

/// Every kit that a player can own has its donor pair in the database, and no other target.
async fn installed_kit_pairs_match_the_catalogue(h: &Harness) -> TestResult {
    use crate::gameplay_transport::furniture_catalog::CONSTRUCTION_KITS;
    // No trade, loot or reward gives out these kits. Content that adds one of them must also
    // admit its pair in a migration.
    const NOT_OWNABLE: [u32; 8] = [2778, 2809, 2810, 9061, 10209, 10216, 10288, 14741];

    let mut kits = Vec::new();
    let mut targets = Vec::new();
    for (kit, _) in CONSTRUCTION_KITS {
        for (_, target) in CONSTRUCTION_KITS {
            kits.push(format!("oteryn:item.tibia.i{kit}"));
            targets.push(format!("oteryn:item.tibia.i{target}"));
        }
    }
    let mut admitted: Vec<(String, String)> = sqlx::query_as(
        "SELECT kit,target FROM unnest($1::text[],$2::text[]) AS pair(kit,target)
         WHERE game_house_furniture_wrap_pair(encode($3,'hex')::uuid,kit,target,2::smallint)",
    )
    .bind(&kits)
    .bind(&targets)
    .bind(id(76).as_slice())
    .fetch_all(&h.pool)
    .await?;
    let mut expected: Vec<_> = CONSTRUCTION_KITS
        .iter()
        .filter(|(kit, _)| !NOT_OWNABLE.contains(kit))
        .map(|(kit, target)| {
            (
                format!("oteryn:item.tibia.i{kit}"),
                format!("oteryn:item.tibia.i{target}"),
            )
        })
        .collect();
    admitted.sort();
    expected.sort();
    assert_eq!(admitted, expected);
    Ok(())
}

async fn destroy_across_generation_advance(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    before: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::durability::house_furniture_destroy::HouseDestroyOutcome;
    use crate::gameplay_transport::connection::UseCommand;

    let old_fence = before.item_fence.ok_or("pre-resume House fence")?;
    let actor = before.runtime_actor.ok_or("pre-resume resident actor")?;
    h.root.await_ready().await?;
    let mut candidate = owner
        .observe_house_destroy_impl(
            actor,
            UseCommand {
                game_session_id: before.game_session_id,
                command_id: before.continuity.next_command_id,
                item_fence: Some(old_fence),
            },
            id(71),
            id(75),
        )
        .await
        .ok_or("observed destruction candidate")?
        .command;
    // A winning roll keeps the fence as the deciding condition in the writer.
    assert_eq!(candidate.roll, 1);
    candidate.expected_success = true;
    // Advance only the fixture's durable connection generation after the
    // real observer has captured the old intent and before the real writer.
    let generation: String = sqlx::query_scalar(
        "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
         WHERE game_session_id=encode($1,'hex')::uuid AND current_generation=$2::text::numeric
         RETURNING current_generation::text",
    )
    .bind(before.game_session_id.as_bytes().as_slice())
    .bind(old_fence.connection_generation.get().to_string())
    .fetch_one(&h.pool)
    .await?;
    let generation: u64 = generation.parse()?;
    assert_eq!(generation, old_fence.connection_generation.get() + 1);
    let mut current = old_fence;
    current.connection_generation =
        crate::foundation::ConnectionGeneration::new(generation).map_err(debug)?;

    h.root.await_ready().await?;
    let result = h
        .root
        .destroy_house_furniture(&h.node, old_fence, candidate.clone())
        .await?;
    assert_eq!(result, HouseDestroyOutcome::Stale);
    let state = async || -> TestResult<(i16, i64, bool, i64)> {
        Ok(sqlx::query_as(
        "SELECT i.lifecycle,i.quantity,
                EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE item_instance_id=i.item_instance_id),
                (SELECT count(*) FROM game_house_furniture_destroy_receipts)
         FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(75).as_slice()).fetch_one(&h.pool).await?)
    };
    assert_eq!(state().await?, (1, 1, true, 0));
    h.root.await_ready().await?;
    let result = h
        .root
        .destroy_house_furniture(&h.node, current, candidate)
        .await?;
    assert_eq!(result, HouseDestroyOutcome::Committed);
    assert_eq!(state().await?, (2, 0, false, 1));
    Ok(())
}
