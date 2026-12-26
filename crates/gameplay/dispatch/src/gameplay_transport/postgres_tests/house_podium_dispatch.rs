//! W18: house-podium commands through framed ingress, composed dispatch, and PostgreSQL.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, assert_on_house_entry_threshold, create_other_house_owner,
    prepare_owned_session,
};
use super::{Dependencies, TestResult};
use crate::content::native_gameplay::test_support::cosmetics_fixture::{
    activated_with_optional_cosmetics, cosmetics_test_packet,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{
    HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentRequest,
};
use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelContentPin, CharacterId, CharacterLease, GameSessionId,
    MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt, admit_frame, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::weapon_proficiency_receipt::{
    COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT, Request, Submission,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection,
    StepDisposition, encode_step_intent,
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, ClientCommandValue, CommandStatus, decode_command_result,
    encode_client_bootstrap, encode_client_command, house_podium as wire,
};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[path = "client_e2e/w18.rs"]
mod client_e2e;

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const POSITION: [i32; 3] = [32310, 32804, 7];
const BOSS: &str = "oteryn:creature.ferumbras";
const RAT: &str = "oteryn:creature.rat";

#[derive(Clone, Copy)]
enum Case {
    DoorAcl,
    OpenEntrance,
    BlockedEntrance,
    AclSuccessor,
    Client,
    Roundtrip { boss: bool },
    FullRenown,
    StoreOutfit,
    Refusals,
    MissingCapability,
    Walk,
    WalkReadFailed,
    WalkUnselected,
    WalkTargetUnavailable { successor: bool },
    CancelWalk,
    Malformed,
    Unavailable,
    GuardBusy(u32),
    GuardBusyResume,
    NoPath,
    SetAckLost,
    ReplayWithoutActor,
}

#[test]
fn house_podium_dispatch_query_set_projection_roundtrip_postgres() -> TestResult {
    postgres_case("house_podium_roundtrip", Case::Roundtrip { boss: false })
}

#[test]
fn house_podium_set_replays_before_live_actor_validation_postgres() -> TestResult {
    postgres_case(
        "house_podium_replay_without_actor",
        Case::ReplayWithoutActor,
    )
}

#[test]
fn house_podium_dispatch_vigour_requires_expertise_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_vigour", Case::Roundtrip { boss: true })
}

#[test]
fn house_podium_dispatch_full_renown_roundtrip_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_renown", Case::FullRenown)
}

#[test]
fn house_podium_dispatch_displays_owned_store_outfit_postgres() -> TestResult {
    postgres_case("house_podium_store_outfit", Case::StoreOutfit)
}

#[test]
fn house_podium_dispatch_refusals_leave_display_unchanged_postgres() -> TestResult {
    postgres_case("house_podium_refusals", Case::Refusals)
}

#[test]
fn house_podium_dispatch_without_capability_150_is_rejected_postgres() -> TestResult {
    postgres_case("house_podium_without_capability", Case::MissingCapability)
}

#[test]
fn house_podium_dispatch_walks_before_querying_distant_podium() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_walk", Case::Walk)
}

#[test]
fn house_podium_projection_read_failure_after_walk_rejects_and_allows_resume_postgres() -> TestResult
{
    postgres_case("house_podium_walk_read_failure", Case::WalkReadFailed)
}

#[test]
fn house_podium_dispatch_manual_move_cancels_pending_query() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_cancel_walk", Case::CancelWalk)
}

#[test]
fn house_podium_walk_finishes_before_unselected_successor_and_allows_resume() -> TestResult {
    postgres_case("house_podium_walk_unselected", Case::WalkUnselected)
}

#[test]
fn house_podium_final_target_unavailable_retains_refusal_for_resume() -> TestResult {
    postgres_case(
        "house_podium_walk_target_unavailable",
        Case::WalkTargetUnavailable { successor: false },
    )
}

#[test]
fn house_podium_final_target_unavailable_sequences_a_waiting_successor() -> TestResult {
    postgres_case(
        "house_podium_walk_target_unavailable_successor",
        Case::WalkTargetUnavailable { successor: true },
    )
}

#[test]
fn house_podium_dispatch_malformed_query_closes_connection() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_malformed", Case::Malformed)
}

#[test]
fn house_podium_dispatch_unavailable_target_sequences_refusal_and_successor() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_unavailable", Case::Unavailable)
}

#[test]
fn house_podium_dispatch_busy_query_guard_sequences_refusal_and_successor() -> TestResult {
    postgres_case(
        "house_podium_guard_busy",
        Case::GuardBusy(wire::COMMAND_QUERY),
    )
}

#[test]
fn house_podium_dispatch_busy_projection_guard_sequences_refusal_and_successor() -> TestResult {
    postgres_case(
        "house_podium_projection_guard_busy",
        Case::GuardBusy(wire::COMMAND_PROJECTION),
    )
}

#[test]
fn house_podium_dispatch_busy_guard_allows_same_session_resume() -> TestResult {
    postgres_case("house_podium_guard_resume", Case::GuardBusyResume)
}

#[test]
fn house_podium_lost_set_ack_and_unreadable_receipt_settles_on_resume_postgres() -> TestResult {
    postgres_case("house_podium_set_ack_lost", Case::SetAckLost)
}

#[test]
fn house_podium_dispatch_valid_query_without_path_rejects() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_podium_no_path", Case::NoPath)
}

#[test]
fn house_door_step_respects_guild_rank_acl_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_door_rank_step", Case::DoorAcl)
}

#[test]
fn house_guest_enters_and_crosses_an_authored_open_door_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_guest_open_door", Case::OpenEntrance)
}

#[test]
fn house_entrance_door_acl_cannot_clear_a_wall_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_blocked_entrance", Case::BlockedEntrance)
}

#[test]
fn house_acl_receipt_keeps_original_generation_after_reconnect_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    postgres_case("house_acl_successor_fence", Case::AclSuccessor)
}

fn postgres_case(name: &'static str, case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run(async |admin| {
                let started = std::time::Instant::now();
                let h = if matches!(case, Case::StoreOutfit) {
                    Harness::create_appearance(admin, name).await?
                } else {
                    Harness::create_with_admission_seed(admin, name, true, false).await?
                };
                let result = scenario(&h, case).await;
                h.cleanup().await?;
                result?;
                eprintln!(
                    "POSTGRES_CASE_COMPLETED {name} elapsed={:?}",
                    started.elapsed()
                );
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "house podium dispatch thread panicked")??;
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let base = Dependencies::new()?;
    // The Renown owner must walk off the shared entry tile before the legacy
    // editor can reserve it. Its normal QUERY walk exercises that handoff.
    let walks = matches!(
        case,
        Case::Walk
            | Case::WalkReadFailed
            | Case::WalkUnselected
            | Case::WalkTargetUnavailable { .. }
            | Case::CancelWalk
            | Case::GuardBusyResume
            | Case::FullRenown
    );
    let reconnects_after_set = matches!(case, Case::SetAckLost);
    let reconnects = reconnects_after_set || matches!(case, Case::AclSuccessor);
    let crosses_door = matches!(case, Case::DoorAcl | Case::OpenEntrance);
    // A House step and a House resume both read equipment under the durable
    // content activation and the room of the same native generation.
    let native_content = walks || reconnects || crosses_door;
    let world = if matches!(case, Case::OpenEntrance) {
        super::house_wrap_fixtures::open_house_entrance_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else if matches!(case, Case::BlockedEntrance) {
        super::house_wrap_fixtures::blocked_house_entrance_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else if native_content {
        super::house_wrap_fixtures::walkable_house_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else {
        super::house_wrap_fixtures::wrap_bundle(base.admitted.world_id, base.admitted.channel_id)?
    };
    let mut packet = cosmetics_test_packet();
    packet["authoring"]["document"]["content_revision"] = "content-1".into();
    let full_renown = matches!(case, Case::FullRenown);
    let store_outfit = matches!(case, Case::StoreOutfit);
    let mount_key = "oteryn:content.mount.proposed";
    if full_renown {
        packet = serde_json::from_str(
            &serde_json::to_string(&packet)?
                .replace("oteryn:outfit.proposed", "oteryn:content.outfit.proposed")
                .replace("oteryn:mount.proposed", mount_key),
        )?;
        let mappings = serde_json::json!([
            {"grant_key":"podium-mount", "target":{"kind":"Mount","mount_key":mount_key},
             "compatible_provenance":["content-1"]}
        ]);
        packet["authoring"]["document"]["grant_mappings"] = mappings.clone();
        let promotions = packet["authoring"]["promotions"]
            .as_array_mut()
            .ok_or("cosmetics fixture promotions")?;
        let mut promotion = promotions
            .iter()
            .find(|field| field["path"] == "/mounts/0/key")
            .ok_or("cosmetics fixture mount promotion")?
            .clone();
        promotion["path"] = "/grant_mappings".into();
        promotion["value"] = mappings;
        promotions.push(promotion);
    }
    let outfit_key = packet["authoring"]["document"]["outfits"][0]["key"]
        .as_str()
        .ok_or("cosmetics outfit key")?
        .to_owned();
    let bytes = serde_json::to_vec(&packet)?;
    let (controller, native_pin) = activated_with_optional_cosmetics(
        base.admitted.world_id,
        None,
        (!store_outfit).then_some(bytes.as_slice()),
    );
    let room = if native_content {
        native_pin.qualified_room().clone()
    } else {
        base.room
    };
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let (client_digest, frame_digest) = if reconnects {
        (
            native_pin.identity().client_artifact_digest(),
            native_pin.frame_binding().digest(),
        )
    } else {
        ([2; 32], [3; 32])
    };
    let pin = ChannelContentPin::from_activation(
        base.admitted.world_id,
        1,
        active.identity().server_artifact_digest(),
        client_digest,
        frame_digest,
        [4; 32],
        (32309, 32805, 7),
    );
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    const OFFERS: &[crate::gameplay_transport::capabilities::OfferedCapability] = &[
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 4,
            requires: &[6],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 6,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 49,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 86,
            requires: &[],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 150,
            requires: &[49],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 489,
            requires: &[150],
        },
        crate::gameplay_transport::capabilities::OfferedCapability {
            id: 631,
            requires: &[489],
        },
    ];
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[], crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id), 1, "policy-1", OFFERS,
    ).map_err(debug)?;
    if native_content {
        super::tutorial_vitals_fixture::publish_native_activation(h, &native_pin).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    }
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
    let house_owner = if crosses_door {
        seed_house_door_owner(h).await?;
        id(91)
    } else {
        id(41)
    };
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(house_owner.as_slice())
    .execute(&h.pool)
    .await?;
    if crosses_door {
        seed_house_door_acl(h).await?;
    }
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
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let selected: &[u32] = if matches!(case, Case::MissingCapability) {
        &[4, 6, 49, 86]
    } else if matches!(case, Case::Client) {
        &[6, 49, 86, wire::CAPABILITY_HOUSE_PODIUM_V1]
    } else if full_renown {
        &[4, 6, 49, 86, 150, 489, 631]
    } else {
        &[4, 6, 49, 86, 150]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), selected)
            .ok_or("house podium offer")?;
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend(HOUSE.as_bytes());
    if matches!(case, Case::BlockedEntrance) {
        let command = admitted.continuity.next_command_id;
        let result = exchange(
            &owner,
            &mut admitted,
            command,
            oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &body,
        )
        .await?
        .ok_or("expected House entry refusal")?;
        assert_eq!(result.0, CommandStatus::Rejected);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            MovementLocalPosition {
                x: 32309,
                y: 32805,
                floor: 7
            },
        );
        return Ok(());
    }
    if matches!(case, Case::DoorAcl) {
        let mut outside = admitted;
        let result = exchange(
            &owner,
            &mut outside,
            admitted.continuity.next_command_id,
            oteryn_protocol_oteryn::house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
            &body,
        )
        .await?
        .ok_or("House entry refusal")?;
        assert_eq!(result.0, CommandStatus::Rejected);
        admitted = outside;
        let position = owner
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?;
        assert_eq!(
            position.position(),
            MovementLocalPosition {
                x: 32309,
                y: 32805,
                floor: 7
            }
        );
        set_door_guild_membership(h, true).await?;
    }
    let mut admitted = enter_podium_house(&owner, admitted, 2).await?;
    if matches!(case, Case::AclSuccessor) {
        return verify_receipt_after_reconnect(h, &owner, admitted).await;
    }
    if reconnects_after_set {
        assert_on_house_entry_threshold(&owner, admitted).await?;
    }

    let boss = matches!(case, Case::Roundtrip { boss: true });
    let (item_key, podium_kind, display_key) = if full_renown || store_outfit {
        ("oteryn:item.tibia.i35973", 1, RAT)
    } else if boss {
        ("oteryn:item.tibia.i38707", 2, BOSS)
    } else {
        ("oteryn:item.tibia.i42367", 3, RAT)
    };
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$4,'definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(73).as_slice()).bind(item_key).execute(&mut *tx).await?;
    // The podium has no known collision fact, so it fences its own cell.
    let position = if walks || crosses_door {
        let actor = admitted.runtime_actor.ok_or("house actor")?;
        let state = owner
            .runtime
            .lock()
            .await
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        assert_eq!((state.position.x, state.position.y), (32309, 32804));
        for x in [32310_i32, 32311] {
            let intermediate = [x, 32804, 7].map(i32::to_be_bytes).concat();
            sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
                .bind(id(42).as_slice()).bind(HOUSE).bind(intermediate).execute(&mut *tx).await?;
        }
        [32312, 32804, 7]
    } else if matches!(case, Case::NoPath) {
        [POSITION[0], POSITION[1], POSITION[2] + 1]
    } else {
        POSITION
    };
    let position: Vec<u8> = position
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect();
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    admitted.continuity.next_command_id = 1;

    if matches!(case, Case::DoorAcl) {
        return verify_house_door_steps(h, &owner, &mut admitted).await;
    }
    if matches!(case, Case::OpenEntrance) {
        let actor = admitted.runtime_actor.ok_or("House actor")?;
        for (direction, x) in [(StepDirection::East, 32310), (StepDirection::West, 32309)] {
            let command_id = admitted.continuity.next_command_id;
            assert!(
                exchange(
                    &owner,
                    &mut admitted,
                    command_id,
                    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                    &encode_step_intent(direction),
                )
                .await?
                .is_some()
            );
            let state = owner
                .runtime
                .lock()
                .await
                .house_actor_state(actor, admitted.game_session_id)
                .map_err(debug)?;
            assert_eq!((state.position.x, state.position.y), (x, 32804));
        }
        return Ok(());
    }

    if full_renown {
        return renown_roundtrip(&owner, h, admitted, &outfit_key, mount_key).await;
    }
    if store_outfit {
        return store_outfit_roundtrip(&owner, h, admitted).await;
    }
    let set = wire::SetRequest {
        item: id(71),
        expected_revision: 0,
        display_kind: 3,
        direction: 2,
        key: display_key.into(),
    }
    .encode()
    .ok_or("rat set payload")?;
    if matches!(case, Case::MissingCapability) {
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            exchange(&owner, &mut admitted, command, wire::COMMAND_SET, &set).await?,
            Some((CommandStatus::Rejected, Vec::new()))
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_house_podium_displays")
                .fetch_one(&h.pool)
                .await?,
            0
        );
        return Ok(());
    }

    if matches!(case, Case::Unavailable) {
        // The harness pool connects as the administrative role, so revoking EXECUTE
        // from the runtime role would not make the target unavailable here.
        sqlx::query("ALTER FUNCTION game_house_podium_target_observed(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,UUID) RENAME TO test_unavailable_house_podium_target")
            .execute(&h.pool).await?;
    }
    if matches!(case, Case::WalkReadFailed) {
        sqlx::query(
            "ALTER FUNCTION game_house_podium_load_observed(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT)
             RENAME TO test_unavailable_house_podium_load",
        )
        .execute(&h.pool)
        .await?;
    }
    let item = id(71);
    if matches!(case, Case::GuardBusyResume) {
        let actor = admitted.runtime_actor.ok_or("established House actor")?;
        // Move off the entry threshold without spending the command stream's
        // first-input guard. The contended query must be the first wire command.
        let (step, _) = owner
            .house_paced_step(actor, admitted.game_session_id, StepDirection::East)
            .await;
        assert_eq!(step.disposition, StepDisposition::Moved);
        assert_eq!(admitted.continuity.house_input_pending, Some(true));
        assert!(
            owner
                .validate_house_resume(actor, admitted.game_session_id)
                .await,
            "the fixture must qualify House placement before the guard outage"
        );
    }
    let payload = if matches!(case, Case::Malformed) {
        &item[..15]
    } else {
        &item[..]
    };
    if matches!(
        case,
        Case::Walk
            | Case::WalkReadFailed
            | Case::WalkUnselected
            | Case::WalkTargetUnavailable { .. }
    ) {
        let approach = super::house_transfer_fixtures::with_contended_house_collision(
            h,
            &owner,
            HOUSE,
            owner.plan_house_podium_approach(admitted, id(71)),
        )
        .await?;
        assert!(
            matches!(approach, crate::gameplay_transport::house_podium::Approach::Walk(steps) if !steps.is_empty())
        );
    }
    let command = admitted.continuity.next_command_id;
    let finish = match case {
        Case::WalkTargetUnavailable { successor: true } => {
            FinishConversation::UnselectedBeforeTargetUnavailable
        }
        Case::WalkTargetUnavailable { successor: false } => FinishConversation::TargetUnavailable,
        Case::CancelWalk => FinishConversation::ManualStep,
        Case::WalkUnselected => FinishConversation::UnselectedDuringWalk,
        Case::Unavailable | Case::GuardBusy(_) | Case::GuardBusyResume | Case::WalkReadFailed => {
            FinishConversation::Successor
        }
        _ => FinishConversation::Result,
    };
    let result = conversation(
        &owner,
        &mut admitted,
        command,
        match case {
            Case::GuardBusy(command_type) => command_type,
            _ => wire::COMMAND_QUERY,
        },
        payload,
        finish,
        matches!(
            case,
            Case::GuardBusy(_)
                | Case::GuardBusyResume
                | Case::WalkUnselected
                | Case::WalkTargetUnavailable { .. }
        )
        .then_some(h),
    )
    .await?;
    match case {
        Case::Malformed => {
            assert!(matches!(
                result.end,
                ConnectionEnd::AdmittedThenClosed(
                    _,
                    oteryn_protocol_oteryn::FoundationProtocolError::MalformedEnvelope
                )
            ));
            assert!(result.protocol_error);
            assert!(result.replies.is_empty());
            return Ok(());
        }
        Case::Unavailable
        | Case::GuardBusy(_)
        | Case::GuardBusyResume
        | Case::WalkReadFailed
        | Case::WalkTargetUnavailable { .. }
        | Case::WalkUnselected => {
            if matches!(case, Case::WalkUnselected)
                && let ConnectionEnd::AdmittedThenClosed(_, error) = &result.end
            {
                return Err(
                    format!("House closed after {} walk steps: {error:?}", result.steps).into(),
                );
            }
            assert!(matches!(
                result.end,
                ConnectionEnd::AdmittedThenDisconnected(_)
            ));
            assert!(!result.protocol_error);
            if matches!(case, Case::WalkReadFailed) {
                assert_eq!(
                    result.replies,
                    [
                        (command, CommandStatus::Rejected, Vec::new()),
                        (command + 1, CommandStatus::Rejected, Vec::new())
                    ],
                );
                assert_eq!(
                    result.steps, 2,
                    "the actor must reach the podium before the read fails"
                );
                sqlx::query(
                    "ALTER FUNCTION test_unavailable_house_podium_load(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT)
                     RENAME TO game_house_podium_load_observed",
                )
                .execute(&h.pool)
                .await?;
            } else if matches!(case, Case::WalkUnselected) {
                let projection = wire::Projection::encode(None).ok_or("empty podium projection")?;
                assert_eq!(
                    result.replies,
                    [
                        (command, CommandStatus::Accepted, projection.clone()),
                        (command + 1, CommandStatus::Rejected, Vec::new()),
                        (command + 2, CommandStatus::Accepted, projection),
                    ],
                );
                assert_eq!(result.steps, 2);
            } else if matches!(case, Case::Unavailable | Case::WalkTargetUnavailable { .. }) {
                assert_eq!(
                    result.steps,
                    if matches!(case, Case::Unavailable) {
                        0
                    } else {
                        2
                    }
                );
                let mut replies = vec![(command, CommandStatus::Rejected, Vec::new())];
                if !matches!(case, Case::WalkTargetUnavailable { successor: false }) {
                    replies.push((command + 1, CommandStatus::Rejected, Vec::new()));
                }
                assert_eq!(result.replies, replies);
                if matches!(case, Case::WalkTargetUnavailable { .. }) {
                    sqlx::query(
                        "ALTER FUNCTION test_house_podium_target(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,UUID)
                         RENAME TO game_house_podium_target_observed",
                    )
                    .execute(&h.pool)
                    .await?;
                }
            } else {
                assert!(result.replies.is_empty());
                assert_eq!(result.steps, 0);
            }
            if matches!(
                case,
                Case::GuardBusyResume
                    | Case::WalkReadFailed
                    | Case::WalkUnselected
                    | Case::WalkTargetUnavailable { .. }
            ) {
                let session = admitted.game_session_id;
                let generation = admitted.continuity.connection_generation;
                assert_eq!(
                    owner.lose_control(admitted, Duration::ZERO, None).await,
                    ControlLossResult::Recorded
                );
                let token = RecoverySource::token(94)?;
                let mut resumed = owner
                    .resume(ResumeAttempt {
                        game_session_id: session,
                        recovery_material: token.as_bytes(),
                        transport: AuthenticatedTransportRefV1::decode(&[94; 16]).map_err(debug)?,
                        last_applied_server_sequence: admitted.continuity.server_sequence,
                        supported_capabilities: selected,
                    })
                    .await
                    .map_err(|error| {
                        let streams = &owner.states.command_ingress;
                        let mut recovered = admitted;
                        let can_resume_commands =
                            streams.recover_trade_continuity(&mut recovered).is_some()
                                && streams.resumable(&recovered);
                        format!("same-session resume {error:?}, command continuity ready: {can_resume_commands}")
                    })?;
                assert_eq!(resumed.game_session_id, session);
                assert_eq!(resumed.continuity.connection_generation, generation + 1);
                if matches!(case, Case::WalkUnselected) {
                    assert_eq!(resumed.continuity.next_command_id, command + 3);
                } else if matches!(
                    case,
                    Case::WalkReadFailed | Case::WalkTargetUnavailable { successor: true }
                ) {
                    assert_eq!(resumed.continuity.next_command_id, command + 2);
                }
                if matches!(
                    case,
                    Case::GuardBusyResume | Case::WalkTargetUnavailable { successor: false }
                ) {
                    assert_eq!(resumed.continuity.next_command_id, command + 1);
                    assert_eq!(
                        exchange(&owner, &mut resumed, command, wire::COMMAND_QUERY, payload)
                            .await?,
                        Some((CommandStatus::DuplicateReplay, Vec::new()))
                    );
                }
            }
            return Ok(());
        }
        Case::NoPath => {
            assert_eq!(
                result.replies,
                [(command, CommandStatus::Rejected, Vec::new())]
            );
            assert_eq!(result.steps, 0);
            return Ok(());
        }
        Case::CancelWalk => {
            assert_eq!(result.steps, 2);
            assert!(result.post_move_probe);
            assert_eq!(result.replies.len(), 2);
            assert_eq!(
                result.replies[0],
                (command, CommandStatus::Rejected, Vec::new())
            );
            assert_eq!(
                (result.replies[1].0, result.replies[1].1),
                (command + 1, CommandStatus::Accepted)
            );
            return Ok(());
        }
        _ => {}
    }
    let [(result_id, status, payload)] = result.replies.as_slice() else {
        return Err(format!("Expected one query result, got {result:?}").into());
    };
    assert_eq!((*result_id, *status), (command, CommandStatus::Accepted));
    assert_eq!(wire::Projection::decode(payload), Some(None));
    if walks {
        assert_eq!(result.steps, 2);
        let actor = admitted.runtime_actor.ok_or("house actor")?;
        let house = owner
            .runtime
            .lock()
            .await
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        assert_eq!((house.position.x, house.position.y), (32311, 32804));
        return Ok(());
    }
    let threshold = if boss {
        let rewards = active
            .native_gameplay()
            .ok_or("native podium")?
            .reward_table();
        let category = &rewards
            .boss(BOSS)
            .ok_or("Ferumbras Bosstiary entry")?
            .category;
        let [_, expertise, _] =
            crate::domain::bosstiary::kill_thresholds(category).ok_or("expertise threshold")?;
        i64::try_from(expertise)?
    } else {
        i64::from(
            crate::gameplay_transport::charm_progression::bestiary_race_completion_threshold(RAT)
                .ok_or("Rat completion threshold")?,
        )
    };
    if matches!(case, Case::Roundtrip { .. }) {
        seed_kills(h, display_key, threshold - 1, boss).await?;
        let command = admitted.continuity.next_command_id;
        let (status, payload) = exchange(&owner, &mut admitted, command, wire::COMMAND_SET, &set)
            .await?
            .ok_or("locked display result")?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            wire::SetResult::decode(&payload),
            Some(wire::SetResult::Refused(wire::SetRefusal::NotOwned))
        );
        let displays: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_podium_displays")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(displays, 0);
    }
    seed_kills(h, display_key, threshold, boss).await?;
    if matches!(case, Case::Client) {
        return client_e2e::exercise(h, &owner, admitted, display_key).await;
    }
    let command = admitted.continuity.next_command_id;
    if matches!(case, Case::SetAckLost) {
        return resume_lost_podium_set(h, &owner, admitted, &set).await;
    }
    if matches!(case, Case::ReplayWithoutActor) {
        use crate::durability::command_replay::ReceiptKey;
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::{
            house_podium::Request,
            session_ingress::{CommandAction, SessionCommandStream},
        };
        let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted)
            .ok_or("original podium stream")?;
        assert!(matches!(
            stream.begin(
                command,
                admitted.continuity.connection_generation,
                admitted.continuity.server_sequence,
                false,
            ),
            Ok(CommandAction::Execute)
        ));
        let receipt = ReceiptKey {
            command: CommandRef::new(
                admitted.game_session_id,
                CommandId::new(command).map_err(debug)?,
            ),
            command_type: wire::COMMAND_SET,
            payload: &set,
        };
        let request = || {
            wire::SetRequest::decode(&set)
                .map(Request::Set)
                .ok_or("original SET payload")
        };
        let original = owner
            .house_podium(admitted, request()?, receipt)
            .await
            .ok_or("original podium SET")?;
        assert_eq!(
            wire::SetResult::decode(&original),
            Some(wire::SetResult::Accepted { revision: 1 })
        );
        admitted.runtime_actor = None;
        assert_eq!(
            owner.house_podium(admitted, request()?, receipt).await,
            Some(original)
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_house_podium_set_receipts")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        return Ok(());
    }
    let (status, payload) = exchange(&owner, &mut admitted, command, wire::COMMAND_SET, &set)
        .await?
        .ok_or("set command result")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&payload),
        Some(wire::SetResult::Accepted { revision: 1 })
    );
    let expected = Some(wire::Projection {
        podium_kind,
        display_kind: 3,
        direction: 2,
        revision: 1,
        key: display_key.into(),
    });

    if matches!(case, Case::Roundtrip { .. }) {
        let command = admitted.continuity.next_command_id;
        let result = exchange(
            &owner,
            &mut admitted,
            command,
            wire::COMMAND_PROJECTION,
            &id(71),
        )
        .await?
        .ok_or("projection command result")?;
        assert_eq!(result.0, CommandStatus::Accepted);
        assert_eq!(wire::Projection::decode(&result.1), Some(expected));
        let stored: (String, String) =
            sqlx::query_as("SELECT revision::text,display_key FROM game_house_podium_displays")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(stored, ("1".into(), display_key.into()));
        return Ok(());
    }

    let command = admitted.continuity.next_command_id;
    let (status, payload) = exchange(&owner, &mut admitted, command, wire::COMMAND_SET, &set)
        .await?
        .ok_or("stale set command result")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&payload),
        Some(wire::SetResult::Refused(wire::SetRefusal::Changed))
    );
    let wrong_display = wire::SetRequest {
        item: id(71),
        expected_revision: 1,
        display_kind: 1,
        direction: 2,
        key: outfit_key,
    }
    .encode()
    .ok_or("outfit set payload")?;
    let command = admitted.continuity.next_command_id;
    let (status, payload) = exchange(
        &owner,
        &mut admitted,
        command,
        wire::COMMAND_SET,
        &wrong_display,
    )
    .await?
    .ok_or("wrong-display command result")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&payload),
        Some(wire::SetResult::Refused(wire::SetRefusal::WrongDisplay))
    );
    let command = admitted.continuity.next_command_id;
    let (status, payload) = exchange(
        &owner,
        &mut admitted,
        command,
        wire::COMMAND_PROJECTION,
        &id(71),
    )
    .await?
    .ok_or("unchanged projection result")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(wire::Projection::decode(&payload), Some(expected));
    Ok(())
}

async fn resume_lost_podium_set(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    set: &[u8],
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::house_podium::PODIUM_SET_LOST_RESPONSE;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let command = admitted.continuity.next_command_id;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(command).map_err(debug)?,
    );
    let reached = Arc::new(AtomicBool::new(false));
    let result = PODIUM_SET_LOST_RESPONSE
        .scope(
            Arc::clone(&reached),
            Box::pin(conversation(
                owner,
                &mut admitted,
                command,
                wire::COMMAND_SET,
                set,
                FinishConversation::Result,
                None,
            )),
        )
        .await?;
    assert!(reached.load(Ordering::Acquire), "the SET must reach COMMIT");
    assert!(matches!(
        result.end,
        ConnectionEnd::AdmittedThenDisconnected(_)
    ));
    assert!(result.replies.is_empty());
    let revisions: Vec<String> =
        sqlx::query_scalar("SELECT revision::text FROM game_house_podium_displays")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(revisions, [String::from("1")]);
    h.root.await_ready().await?;
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );

    let read_failed = Arc::new(AtomicBool::new(true));
    assert_eq!(
        crate::durability::with_commit_transport_loss(
            Arc::clone(&read_failed),
            owner.recover_pending_use_receipt(&admitted),
        )
        .await,
        None
    );
    assert!(
        !read_failed.load(Ordering::Acquire),
        "the receipt must reach its read boundary"
    );
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    let (successor, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        admitted,
        reference,
        wire::COMMAND_SET,
        set,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_on_house_entry_threshold(owner, successor).await?;
    assert_eq!(
        wire::SetResult::decode(&reply),
        Some(wire::SetResult::Accepted { revision: 1 })
    );
    assert!(
        !owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    Ok(())
}

async fn renown_roundtrip(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    outfit_key: &str,
    mount_key: &str,
) -> TestResult {
    let flags = wire::DisplayFlags::default();
    let mut appearance = wire::RenownAppearance {
        outfit_sex: Some(wire::OutfitSex::Male),
        addons: 1,
        illuminated: true,
        mount_key: Some(mount_key.into()),
    };
    let mut set = wire::SetRequest {
        item: id(71),
        expected_revision: 0,
        display_kind: 1,
        direction: 2,
        key: outfit_key.into(),
    };
    let command = admitted.continuity.next_command_id;
    let locked = set
        .encode_full(flags, &appearance)
        .ok_or("full podium SET")?;
    let (status, reply) = exchange(owner, &mut admitted, command, wire::COMMAND_SET, &locked)
        .await?
        .ok_or("unowned mount refusal")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&reply),
        Some(wire::SetResult::Refused(wire::SetRefusal::NotOwned))
    );

    sqlx::query("INSERT INTO game_account_appearance_unlock_receipts VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'podium-mount','content-1',encode($3,'hex')::uuid,'quest',$1)")
        .bind(id(70).as_slice()).bind(id(40).as_slice()).bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_account_appearance_unlocks VALUES(encode($1,'hex')::uuid,'podium-mount',encode($2,'hex')::uuid)")
        .bind(id(40).as_slice()).bind(id(70).as_slice()).execute(&h.pool).await?;

    for (sex, illuminated, mounted) in [
        (Some(wire::OutfitSex::Male), true, true),
        (Some(wire::OutfitSex::Female), false, false),
        (None, true, false),
    ] {
        appearance.outfit_sex = sex;
        appearance.addons = u8::from(sex == Some(wire::OutfitSex::Male));
        appearance.illuminated = illuminated;
        appearance.mount_key = mounted.then(|| mount_key.to_owned());
        if sex.is_none() {
            set.display_kind = 2;
            set.key = mount_key.into();
        }
        let command = admitted.continuity.next_command_id;
        let payload = set
            .encode_full(flags, &appearance)
            .ok_or("full podium SET")?;
        let (status, reply) = exchange(owner, &mut admitted, command, wire::COMMAND_SET, &payload)
            .await?
            .ok_or("full podium SET result")?;
        let revision = set.expected_revision + 1;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            wire::SetResult::decode(&reply),
            Some(wire::SetResult::Accepted { revision })
        );
        let projection = wire::Projection {
            podium_kind: 1,
            display_kind: set.display_kind,
            direction: set.direction,
            revision,
            key: set.key.clone(),
        };
        for command_type in [
            wire::COMMAND_QUERY,
            wire::COMMAND_PROJECTION,
            wire::COMMAND_PROJECTION,
        ] {
            let command = admitted.continuity.next_command_id;
            let (status, reply) = exchange(owner, &mut admitted, command, command_type, &set.item)
                .await?
                .ok_or("full podium projection")?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                wire::FullProjection::decode(&reply),
                Some(Some(wire::FullProjection {
                    display: projection.clone(),
                    flags,
                    renown: Some(appearance.clone()),
                }))
            );
        }
        set.expected_revision = revision;
        if mounted {
            set.direction = (set.direction + 1) % 4;
            let mut legacy_session = admit_legacy_podium_editor(owner, h).await?;
            assert_ne!(legacy_session.game_session_id, admitted.game_session_id);
            let command = legacy_session.continuity.next_command_id;
            let legacy = set.encode().ok_or("legacy podium SET")?;
            let (status, reply) = exchange(
                owner,
                &mut legacy_session,
                command,
                wire::COMMAND_SET,
                &legacy,
            )
            .await?
            .ok_or("legacy podium SET result")?;
            set.expected_revision += 1;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                wire::SetResult::decode(&reply),
                Some(wire::SetResult::Accepted {
                    revision: set.expected_revision,
                })
            );
            let command = admitted.continuity.next_command_id;
            let (status, reply) = exchange(
                owner,
                &mut admitted,
                command,
                wire::COMMAND_PROJECTION,
                &set.item,
            )
            .await?
            .ok_or("legacy edit full projection")?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                wire::FullProjection::decode(&reply),
                Some(Some(wire::FullProjection {
                    display: wire::Projection {
                        direction: set.direction,
                        revision: set.expected_revision,
                        ..projection
                    },
                    flags,
                    renown: Some(appearance.clone()),
                }))
            );
        }
    }
    Ok(())
}

async fn admit_legacy_podium_editor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
) -> TestResult<AdmittedSession> {
    struct FreshIds(u8);
    impl ConnectionIdentifiers for FreshIds {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(self.0)).ok()
        }
        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
        }
    }

    let account = id(120);
    let character = create_other_house_owner(h, owner.character, owner.evidence).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_house_acl_entries VALUES(encode($1,'hex')::uuid,$2,'subowner',encode($3,'hex')::uuid)")
        .bind(owner.world_id.as_bytes().as_slice()).bind(HOUSE).bind(character.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_account_appearance_unlock_receipts VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'podium-mount','content-1',encode($3,'hex')::uuid,'quest',$1)")
        .bind(id(72).as_slice()).bind(account.as_slice()).bind(character.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_account_appearance_unlocks VALUES(encode($1,'hex')::uuid,'podium-mount',encode($2,'hex')::uuid)")
        .bind(account.as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let supported_capabilities = &[4, 6, 49, 86, wire::CAPABILITY_HOUSE_PODIUM_V1];
    let token = RecoverySource::fresh_token_for(90, account, character)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&character).map_err(debug)?,
        admission_material: token.as_bytes(),
        client_build_id: "house-podium-editor",
        supported_capabilities,
    })
    .map_err(debug)?;
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    let fresh = admit_frame(&mut server, &frame, owner, &FreshIds(90))
        .await
        .map_err(|error| format!("fresh podium editor admission: {error:?}"))?;
    assert_eq!(
        fresh.continuity.selected_capabilities.as_slice(),
        supported_capabilities
    );
    let mut inside = enter_podium_house(owner, fresh, fresh.continuity.next_command_id).await?;
    inside.continuity.next_command_id = 1;
    Ok(inside)
}

async fn enter_podium_house(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    command: u64,
) -> TestResult<AdmittedSession> {
    let mut body = vec![8, 1, 18, HOUSE.len() as u8];
    body.extend(HOUSE.as_bytes());
    let (next, reply) = owner
        .transfer_house(admitted, command, &body)
        .await
        .ok_or("house transfer outcome")?;
    next.ok_or_else(|| format!("podium editor house transfer refused: {reply:?}").into())
}

async fn store_outfit_roundtrip(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult {
    let offer = crate::content::store_cosmetics::offer("store:outfit:beastmaster")
        .ok_or("Beastmaster Store offer")?;
    let set = wire::SetRequest {
        item: id(71),
        expected_revision: 0,
        display_kind: 1,
        direction: 2,
        key: offer.unlock_key.clone(),
    };
    let bytes = set.encode().ok_or("Store podium SET")?;
    let command = admitted.continuity.next_command_id;
    let (status, reply) = exchange(owner, &mut admitted, command, wire::COMMAND_SET, &bytes)
        .await?
        .ok_or("unowned outfit refusal")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&reply),
        Some(wire::SetResult::Refused(wire::SetRefusal::NotOwned))
    );

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO store_purchase_requests
        (purchase_request_id,account_id,character_id,binding_digest,state,answer)
        VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,decode(repeat('00',32),'hex'),2,decode('01','hex'))")
        .bind(id(80).as_slice()).bind(id(40).as_slice()).bind(id(41).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO store_delivery_receipts
        (operation_id,account_id,character_id,world_id,fulfilment_unit_id,result,recovery_generation,decided_at,receipt,entitlement_key,purchase_request_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,
          'podium-beastmaster','COMMITTED',1,1,decode('01','hex'),'store-cosmetic:'||$5,encode($6,'hex')::uuid)")
        .bind(id(81).as_slice()).bind(id(40).as_slice()).bind(id(41).as_slice()).bind(id(42).as_slice())
        .bind(&offer.key).bind(id(80).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let command = admitted.continuity.next_command_id;
    let (status, reply) = exchange(owner, &mut admitted, command, wire::COMMAND_SET, &bytes)
        .await?
        .ok_or("owned Store outfit SET result")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::SetResult::decode(&reply),
        Some(wire::SetResult::Accepted { revision: 1 })
    );
    let command = admitted.continuity.next_command_id;
    let (status, reply) = exchange(
        owner,
        &mut admitted,
        command,
        wire::COMMAND_PROJECTION,
        &set.item,
    )
    .await?
    .ok_or("Store outfit projection")?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        wire::Projection::decode(&reply),
        Some(Some(wire::Projection {
            podium_kind: 1,
            display_kind: set.display_kind,
            direction: set.direction,
            revision: 1,
            key: set.key,
        }))
    );
    Ok(())
}

async fn seed_kills(h: &Harness, key: &str, kills: i64, boss: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let sql = if boss {
        "INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count)
         VALUES(encode($1,'hex')::uuid,$2,$3)
         ON CONFLICT (character_id,boss_key) DO UPDATE SET kill_count=EXCLUDED.kill_count"
    } else {
        "INSERT INTO game_character_bestiary_progress(character_id,race_key,kill_count,
             committed_character_revision,last_bestiary_occurrence_id)
         VALUES(encode($1,'hex')::uuid,$2,$3,2,'018f0000-0000-7000-8000-000000000001')
         ON CONFLICT (character_id,race_key) DO UPDATE SET kill_count=EXCLUDED.kill_count"
    };
    sqlx::query(sql)
        .bind(id(41).as_slice())
        .bind(key)
        .bind(kills)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_house_door_owner(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name) SELECT encode($1,'hex')::uuid,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,'Door Owner' FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
        .bind(id(91).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn seed_house_door_acl(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Door Guild',2,9999999999999,1,1)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_ranks(guild_id,level,name) VALUES(encode($1,'hex')::uuid,1,'Leader'),(encode($1,'hex')::uuid,2,'Member')")
        .bind(id(90).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_acl_entries VALUES(encode($1,'hex')::uuid,$2,'guest',encode($3,'hex')::uuid)")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    // Isolate movement from the already-covered command 56 writer. Seed the
    // same resolved rank selector on the actual authored door of this House.
    sqlx::query("INSERT INTO game_house_acl_guild_ranks(world_id,house_key,list_key,ownership_generation,acl_revision,previous_acl_revision,connection_generation,rules,last_session_id,last_command_id) SELECT encode($1,'hex')::uuid,$2,'door:32309:32804:-7',1,1,0,1,jsonb_build_array(jsonb_build_object('guild',guild_id,'rank',level,'identity',house_acl_identity)),encode($3,'hex')::uuid,1 FROM game_guild_ranks WHERE guild_id=encode($4,'hex')::uuid AND level=2")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(92).as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn verify_house_door_steps(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    for (direction, expected_x) in [
        (StepDirection::East, 32310),
        (StepDirection::West, 32310),
        (StepDirection::West, 32309),
    ] {
        let command = admitted.continuity.next_command_id;
        let reply = exchange(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            &encode_step_intent(direction),
        )
        .await?
        .ok_or("House step reply")?;
        let state = owner
            .runtime
            .lock()
            .await
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        assert_eq!(
            (state.position.x, state.position.y),
            (expected_x, 32804),
            "{direction:?} {reply:?}"
        );
        if expected_x == 32310 {
            set_door_guild_membership(h, direction == StepDirection::West).await?;
        }
    }
    Ok(())
}

async fn set_door_guild_membership(h: &Harness, member: bool) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let sql = if member {
        "INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,1)"
    } else {
        "DELETE FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid AND guild_id=encode($2,'hex')::uuid"
    };
    sqlx::query(sql)
        .bind(id(41).as_slice())
        .bind(id(90).as_slice())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn reconnect(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    lost: AdmittedSession,
    nonce: u8,
) -> TestResult<AdmittedSession> {
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let credential = RecoverySource::token(nonce)?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: lost.game_session_id,
            recovery_material: credential.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
            last_applied_server_sequence: 0,
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    Ok(resumed)
}

async fn verify_receipt_after_reconnect(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let session = admitted.game_session_id.as_bytes().as_slice();
    let original = admitted.continuity.connection_generation;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let writable: bool = sqlx::query_scalar(
        "SELECT has_column_privilege(current_user,'game_house_management_receipts','connection_generation','INSERT')",
    ).fetch_one(&mut *tx).await?;
    assert!(!writable);
    let stamped: String = sqlx::query_scalar(
        "INSERT INTO game_house_management_receipts(game_session_id,command_id,character_id,world_id,house_key,request_binding,result_revision,action_kind,list_key)
         VALUES(encode($1,'hex')::uuid,10000,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,decode(repeat('01',32),'hex'),2,1,'guest')
         RETURNING connection_generation::text",
    )
    .bind(session).bind(id(41).as_slice()).bind(id(42).as_slice()).bind(HOUSE)
    .fetch_one(&mut *tx).await?;
    assert_eq!(stamped, original.to_string());
    // Exercise the old binary's full insert and four-argument call.
    sqlx::query("SELECT game_house_management_guild_acl_advance(encode($1,'hex')::uuid,10000,$2::text::numeric,'[]'::jsonb)")
        .bind(session).bind(&stamped).execute(&mut *tx).await?;
    tx.commit().await?;

    owner.states.command_ingress.admit(admitted.game_session_id);
    let successor = reconnect(owner, admitted, 94).await?;
    let current = successor.continuity.connection_generation.to_string();
    for legacy in [false, true] {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let call = if legacy {
            sqlx::query("SELECT game_house_management_guild_acl_advance(encode($1,'hex')::uuid,10000,$2::text::numeric,'[]'::jsonb)")
                .bind(session).bind(&current)
        } else {
            sqlx::query("SELECT game_house_management_guild_acl_advance(encode($1,'hex')::uuid,10000,'[]'::jsonb)")
                .bind(session)
        };
        let error = call
            .execute(&mut *tx)
            .await
            .expect_err("the successor cannot advance an older receipt");
        let error = error
            .as_database_error()
            .ok_or("expected database refusal")?;
        assert_eq!(error.code().as_deref(), Some("23514"));
        assert_eq!(
            error.message(),
            "House guild ACL needs its original current session"
        );
        tx.rollback().await?;
    }
    Ok(())
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult<Option<(CommandStatus, Vec<u8>)>> {
    Ok(conversation(
        owner,
        admitted,
        command_id,
        command_type,
        payload,
        FinishConversation::Result,
        None,
    )
    .await?
    .replies
    .pop()
    .map(|(_, status, payload)| (status, payload)))
}

#[derive(Debug)]
struct Conversation {
    end: ConnectionEnd,
    replies: Vec<(u64, CommandStatus, Vec<u8>)>,
    steps: usize,
    protocol_error: bool,
    post_move_probe: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FinishConversation {
    Result,
    ManualStep,
    Successor,
    UnselectedDuringWalk,
    UnselectedBeforeTargetUnavailable,
    TargetUnavailable,
}

async fn conversation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
    finish: FinishConversation,
    fixture: Option<&Harness>,
) -> TestResult<Conversation> {
    let fault_during_walk = matches!(
        finish,
        FinishConversation::UnselectedDuringWalk
            | FinishConversation::UnselectedBeforeTargetUnavailable
            | FinishConversation::TargetUnavailable
    );
    let walk_fixture = fixture.filter(|_| fault_during_walk);
    let guard_fixture = fixture.filter(|_| !fault_during_walk);
    let generation = admitted.continuity.connection_generation;
    let session = admitted.game_session_id;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    if guard_fixture.is_none() {
        write_frame(&mut client, &frame).await?;
    }
    let receive = async move {
        let mut guard_fixture = guard_fixture;
        let mut guard_lock = None;
        let mut replies = Vec::new();
        let mut steps = 0;
        let mut protocol_error = false;
        let mut manual_finished = false;
        let mut post_move_probe = false;
        let mut projection_sent_at = None;
        loop {
            let raw = match read_frame(&mut client).await {
                Ok(raw) => raw,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            };
            let envelope = decode_wire_envelope(&raw).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit if guard_fixture.is_some() => {
                    let h = guard_fixture.take().ok_or("guard fixture")?;
                    // The House must finish admission before the command guard
                    // encounters contention on the same durable relation.
                    let mut tx = h.pool.begin().await?;
                    sqlx::query(
                        "LOCK TABLE game_durability_admission_lifecycle_receipts IN ROW SHARE MODE",
                    )
                    .execute(&mut *tx)
                    .await?;
                    guard_lock = Some(tx);
                    write_frame(&mut client, &frame).await?;
                }
                MessageType::LivenessProbe => {
                    let probe = oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                        .map_err(debug)?;
                    let ack = oteryn_protocol_oteryn::encode_liveness_ack(
                        generation,
                        probe,
                        envelope.server_sequence(),
                    )
                    .map_err(debug)?;
                    write_frame(&mut client, &ack).await?;
                    if manual_finished {
                        post_move_probe = true;
                        client.shutdown().await?;
                    }
                }
                MessageType::StateDelta => {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                        steps += 1;
                        if finish == FinishConversation::ManualStep && steps == 1 {
                            let manual = encode_client_command(
                                generation,
                                &ClientCommandValue {
                                    command_id: command_id + 1,
                                    command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                                    payload: &encode_step_intent(StepDirection::East),
                                },
                            )
                            .map_err(debug)?;
                            write_frame(&mut client, &manual).await?;
                        }
                        if let Some(h) = walk_fixture.filter(|_| steps == 1) {
                            let mut tx = h.pool.begin().await?;
                            sqlx::query(
                                "ALTER FUNCTION game_house_podium_target_observed(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,UUID)
                                 RENAME TO test_house_podium_target",
                            )
                            .execute(&mut *tx)
                            .await?;
                            if finish == FinishConversation::UnselectedDuringWalk {
                                // Only the final target read is delayed. Both successors arrive
                                // while the original query still owns its reservation.
                                sqlx::query(
                                    "CREATE FUNCTION game_house_podium_target_observed(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,UUID)
                                     RETURNS BYTEA LANGUAGE plpgsql AS $$ BEGIN
                                     PERFORM pg_sleep(1.1);
                                     RETURN test_house_podium_target($1,$2,$3,$4,$5,$6,$7,$8,$9,$10);
                                     END $$",
                                )
                                .execute(&mut *tx)
                                .await?;
                            }
                            tx.commit().await?;
                            if finish == FinishConversation::TargetUnavailable {
                                continue;
                            }
                            let payload = Request {
                                actor_placement: id(1),
                                original_session: session,
                                original_command_id: std::num::NonZeroU64::MIN,
                                submission: Submission::Select,
                            }
                            .encode();
                            let successor = encode_client_command(
                                generation,
                                &ClientCommandValue {
                                    command_id: command_id + 1,
                                    command_type: COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT,
                                    payload: &payload,
                                },
                            )
                            .map_err(debug)?;
                            write_frame(&mut client, &successor).await?;
                            if finish == FinishConversation::UnselectedDuringWalk {
                                let projection = encode_client_command(
                                    generation,
                                    &ClientCommandValue {
                                        command_id: command_id + 2,
                                        command_type: wire::COMMAND_PROJECTION,
                                        payload: &id(71),
                                    },
                                )
                                .map_err(debug)?;
                                projection_sent_at = Some(tokio::time::Instant::now());
                                write_frame(&mut client, &projection).await?;
                            }
                        }
                    }
                }
                MessageType::ProtocolError => protocol_error = true,
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    replies.push((result.command_id, result.status, result.payload.to_vec()));
                    if result.command_id == command_id + 2
                        && let Some(sent) = projection_sent_at
                    {
                        assert!(sent.elapsed() > crate::gameplay_transport::COMMAND_HOLDER_WINDOW);
                    }
                    match finish {
                        FinishConversation::Successor if result.command_id == command_id => {
                            if let Some(tx) = guard_lock.take() {
                                tx.rollback().await?;
                            }
                            let successor = encode_client_command(
                                generation,
                                &ClientCommandValue {
                                    command_id: command_id + 1,
                                    command_type: u32::MAX,
                                    payload: &[],
                                },
                            )
                            .map_err(debug)?;
                            write_frame(&mut client, &successor).await?;
                        }
                        FinishConversation::ManualStep if steps != 0 => {
                            if result.command_id == command_id + 1 {
                                // Keep the socket live through the next ready probe, past the
                                // canceled retry, to detect late movement or a second result.
                                manual_finished = true;
                            }
                        }
                        FinishConversation::UnselectedDuringWalk
                            if result.command_id < command_id + 2 => {}
                        FinishConversation::UnselectedBeforeTargetUnavailable
                            if result.command_id == command_id => {}
                        _ => client.shutdown().await?,
                    }
                }
                _ => {}
            }
        }
        assert!(
            guard_fixture.is_none(),
            "the House must finish its initial snapshot"
        );
        if let Some(tx) = guard_lock {
            tx.rollback().await?;
        }
        Ok::<_, Box<dyn std::error::Error>>((replies, steps, protocol_error, post_move_probe))
    };
    let before = *admitted;
    let serve = async move { serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await };
    let (received, end) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(receive, serve)
    })
    .await?;
    let (replies, steps, protocol_error, post_move_probe) = received?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = &end
    {
        *admitted = *current;
    }
    Ok(Conversation {
        end,
        replies,
        steps,
        protocol_error,
        post_move_probe,
    })
}

// These cases drive the real House serve loop with a deterministic owner and framed socket.
mod queue_regressions {
    use super::*;
    use crate::durability::{
        DurabilityError,
        command_replay::{CommandReceipt, ReceiptKey},
        item_transfer::CurrentCharacterItemFence,
    };
    use crate::foundation::{ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration};
    use crate::gameplay_transport::{
        HolderBusy, SessionContinuity,
        capabilities::OfferedCapability,
        connection::{AdmissionRefusal, FreshAdmissionAttempt, LogoutReply, StepOutcome},
        house_podium::{Approach, Request as PodiumRequest},
        park_command,
        session_ingress::SessionCommands,
    };
    use oteryn_protocol_oteryn::{
        ClientCommandView, house_rotation as rotation,
        logout::{CAPABILITY_LOGOUT_V1, COMMAND_TYPE_LOGOUT_INTENT, LogoutResult},
        world_spatial::{ActorPosition, WorldSpatialObservation},
    };
    use std::{
        cell::Cell,
        future::Future,
        io,
        pin::Pin,
        task::{Context, Poll, Waker},
    };
    use tokio::{
        io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf, ReadHalf, WriteHalf},
        sync::Notify,
        time::{Instant, sleep},
    };

    const PACE: Duration = Duration::from_millis(450);
    const LONG_ACK_PREFIX: usize = 96;
    const PREFIX_DELAY: Duration = Duration::from_millis(75);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum QueueCase {
        PacedStep,
        Holder,
        Logout,
        PendingRetry,
        RetainedRetry,
        SlowProbe,
        DueRotation,
        StepSendFailure,
        WaitRetry { holder: bool, due: bool },
        StepAckPrefix { holder: bool },
        SaturatedHolder,
        DuePrefix(DuePrefix),
        RetryFlood,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum DuePrefix {
        Ack,
        Pending,
        Retained,
        ReadError,
        DelayedAck,
        LongAck,
        AckFlood,
        LimitedPending,
        LimitedRetained,
        DelayedReplay,
        HeldReadError,
        PeerEof,
    }

    impl DuePrefix {
        fn limited(self) -> bool {
            matches!(self, Self::LimitedPending | Self::LimitedRetained)
        }

        fn held(self) -> bool {
            matches!(self, Self::HeldReadError | Self::PeerEof)
        }

        fn disconnects(self) -> bool {
            self.held() || self == Self::ReadError
        }
    }

    struct Owner {
        case: QueueCase,
        commands: SessionCommands,
        approach_started: Cell<bool>,
        moves: Cell<usize>,
        busy_once: Cell<bool>,
        final_reads: Cell<usize>,
        projections: Cell<usize>,
        rotation_reads: Cell<usize>,
        rotations: Cell<usize>,
        readable_at: Cell<Option<Instant>>,
        step_committed: Notify,
        peer_dropped: Notify,
    }

    impl FreshAdmissionAuthority for Owner {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        fn session_commands(&self) -> Option<&SessionCommands> {
            Some(&self.commands)
        }

        async fn house_scope_ack(&self, _: AdmittedSession) -> Result<Option<(u64, Vec<u8>)>, ()> {
            Ok(Some((1, vec![1])))
        }

        async fn paced_step(
            &self,
            _: crate::foundation::ExactActorRef,
            _: GameSessionId,
            _: StepDirection,
        ) -> (StepOutcome, Option<Duration>) {
            if matches!(
                self.case,
                QueueCase::Holder
                    | QueueCase::WaitRetry { holder: true, .. }
                    | QueueCase::StepAckPrefix { holder: true }
                    | QueueCase::SaturatedHolder
            ) && !self.busy_once.replace(true)
            {
                if matches!(
                    self.case,
                    QueueCase::WaitRetry {
                        holder: true,
                        due: true
                    } | QueueCase::StepAckPrefix { holder: true }
                        | QueueCase::SaturatedHolder
                ) {
                    self.readable_at.set(Some(
                        Instant::now() + crate::gameplay_transport::HOLDER_RETRY_FLOOR,
                    ));
                }
                park_command(HolderBusy::for_test());
                return (StepOutcome::rejected(), None);
            }
            if self.case == QueueCase::SaturatedHolder {
                use crate::gameplay_transport::{COMMAND_HOLDER_WINDOW, HOLDER_RETRY_FLOOR};
                assert!(
                    self.readable_at.get().is_some_and(|ready| {
                        Instant::now() < ready + COMMAND_HOLDER_WINDOW - HOLDER_RETRY_FLOOR
                    }),
                    "the STEP retry must reach the movement owner within its original window"
                );
            }
            let moves = self.moves.get() + 1;
            self.moves.set(moves);
            if self.case == QueueCase::StepSendFailure {
                self.step_committed.notify_one();
                self.peer_dropped.notified().await;
            }
            (
                StepOutcome {
                    disposition: StepDisposition::Moved,
                    moved_to: Some(WorldSpatialObservation {
                        content_generation: [1; 32],
                        actor_position: ActorPosition {
                            x: 100 + moves as i32,
                            y: 100,
                            floor: 7,
                        },
                    }),
                },
                Some(PACE),
            )
        }

        async fn record_actor_step_deadline(
            &self,
            _: crate::foundation::ExactActorRef,
            _: &std::sync::Arc<()>,
            due: Option<Instant>,
        ) {
            match self.case {
                QueueCase::DuePrefix(prefix)
                    if prefix.disconnects()
                        || matches!(prefix, DuePrefix::LongAck | DuePrefix::AckFlood) =>
                {
                    self.readable_at.set(due);
                }
                QueueCase::DueRotation | QueueCase::DuePrefix(_) => {
                    // A final read adds 400 ms to the pacing turn.
                    self.readable_at
                        .set(due.map(|due| due + Duration::from_millis(400)));
                }
                QueueCase::WaitRetry {
                    holder: false,
                    due: true,
                }
                | QueueCase::StepAckPrefix { holder: false }
                    if self.moves.get() == 1 =>
                {
                    self.readable_at.set(due);
                }
                _ => {}
            }
        }

        fn npc_replies_acknowledged(&self, _: GameSessionId, _: u64) {
            let elapsed = match self.case {
                QueueCase::DuePrefix(DuePrefix::DelayedAck) => PREFIX_DELAY,
                QueueCase::DuePrefix(DuePrefix::AckFlood) => Duration::from_millis(1),
                _ => return,
            };
            // Move the paused clock inside ACK handling, before the next queue poll.
            let now = Instant::now();
            let mut advance = std::pin::pin!(tokio::time::advance(elapsed));
            let _ = advance
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()));
            assert_eq!(now.elapsed(), elapsed);
        }

        async fn logout(&self, _: AdmittedSession) -> LogoutReply {
            assert!(self.case == QueueCase::Logout);
            // A pending owner lets the logout reader prefetch the rest of the batch.
            sleep(Duration::from_millis(20)).await;
            LogoutReply::Result(LogoutResult::Busy)
        }

        async fn house_podium_approach(&self, _: AdmittedSession, _: [u8; 16]) -> Approach {
            if self.approach_started.replace(true) {
                self.final_reads.set(self.final_reads.get() + 1);
                Approach::Ready
            } else if matches!(self.case, QueueCase::DueRotation)
                || matches!(self.case, QueueCase::DuePrefix(prefix) if !prefix.disconnects() && !matches!(prefix, DuePrefix::LongAck | DuePrefix::AckFlood))
            {
                Approach::Walk(vec![StepDirection::East])
            } else {
                Approach::Walk(vec![StepDirection::East; 2])
            }
        }

        async fn house_podium(
            &self,
            _: AdmittedSession,
            request: PodiumRequest,
            _: ReceiptKey<'_>,
        ) -> Option<Vec<u8>> {
            if matches!(request, PodiumRequest::Projection(_)) {
                self.projections.set(self.projections.get() + 1);
            }
            wire::Projection::encode(None)
        }

        async fn replay_or_fence(
            &self,
            _: AdmittedSession,
            command: ClientCommandView<'_>,
        ) -> Result<Option<CommandReceipt>, DurabilityError> {
            assert_eq!(command.command_type, rotation::COMMAND);
            self.rotation_reads.set(self.rotation_reads.get() + 1);
            Ok(None)
        }

        async fn house_rotation(
            &self,
            _: AdmittedSession,
            _: u64,
            _: rotation::Request,
        ) -> Option<rotation::Reply> {
            self.rotations.set(self.rotations.get() + 1);
            Some(rotation::Reply::Applied(
                rotation::UseDisposition::Committed,
            ))
        }

        async fn account_closure_check(&self, _: AdmittedSession) -> bool {
            if self.case == QueueCase::SlowProbe {
                assert_eq!(
                    self.rotation_reads.get(),
                    1,
                    "the probe must follow a receipt miss"
                );
                sleep(
                    crate::gameplay_transport::COMMAND_HOLDER_WINDOW + Duration::from_millis(100),
                )
                .await;
            }
            false
        }
    }

    struct RotationRead<'a> {
        reader: ReadHalf<DuplexStream>,
        owner: &'a Owner,
        skipped_due_poll: bool,
        read_before_gate: Option<usize>,
        repeat: io::Cursor<Vec<u8>>,
        flood_refused: &'a Cell<bool>,
    }

    impl AsyncRead for RotationRead<'_> {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let gated = self.read_before_gate.map_or_else(
                || {
                    self.owner.case == QueueCase::SlowProbe
                        || (matches!(
                            self.owner.case,
                            QueueCase::DueRotation | QueueCase::DuePrefix(_)
                        ) && self.owner.approach_started.get())
                },
                |left| left == 0,
            );
            if gated {
                if self
                    .owner
                    .readable_at
                    .get()
                    .is_none_or(|at| Instant::now() < at)
                {
                    return Poll::Pending;
                }
                if self.read_before_gate.is_none()
                    && self.owner.case != QueueCase::SlowProbe
                    && !self.skipped_due_poll
                {
                    // Complete the buffered frame on the due turn's lookahead.
                    self.skipped_due_poll = true;
                    return Poll::Pending;
                }
            }
            if gated
                && matches!(
                    self.owner.case,
                    QueueCase::DuePrefix(DuePrefix::ReadError | DuePrefix::HeldReadError)
                )
            {
                return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into()));
            }
            let filled = buf.filled().len();
            let read = Pin::new(&mut self.reader).poll_read(cx, buf);
            if let Some(left) = self.read_before_gate.as_mut() {
                *left = left.saturating_sub(buf.filled().len() - filled);
            }
            if read.is_pending()
                && self.owner.case == QueueCase::RetryFlood
                && !self.flood_refused.get()
                && self.owner.approach_started.get()
            {
                if self.repeat.position() == self.repeat.get_ref().len() as u64 {
                    self.repeat.set_position(0);
                }
                return Pin::new(&mut self.repeat).poll_read(cx, buf);
            }
            if gated
                && self.owner.case == QueueCase::DuePrefix(DuePrefix::AckFlood)
                && (self.owner.moves.get() == 1 || self.repeat.position() != 0)
            {
                let read = Pin::new(&mut self.repeat).poll_read(cx, buf);
                if self.repeat.position() == self.repeat.get_ref().len() as u64 {
                    self.repeat.set_position(0);
                }
                return read;
            }
            read
        }
    }

    struct ReplayWriter<'a> {
        writer: WriteHalf<DuplexStream>,
        flood_refused: Option<&'a Cell<bool>>,
        delay_replay: bool,
        delay: Option<Pin<Box<tokio::time::Sleep>>>,
    }

    impl AsyncWrite for ReplayWriter<'_> {
        fn poll_write(
            mut self: Pin<&mut Self>,
            cx: &mut Context<'_>,
            bytes: &[u8],
        ) -> Poll<io::Result<usize>> {
            if self.delay_replay
                && decode_wire_envelope(bytes).is_ok_and(|frame| {
                    frame.message_type() == MessageType::CommandResult
                        && decode_command_result(frame.payload())
                            .is_ok_and(|result| result.status == CommandStatus::DuplicateReplay)
                })
            {
                let delay = self
                    .delay
                    .get_or_insert_with(|| Box::pin(sleep(PREFIX_DELAY)));
                std::task::ready!(delay.as_mut().poll(cx));
                self.delay_replay = false;
            }
            let written = Pin::new(&mut self.writer).poll_write(cx, bytes);
            if let Some(flood_refused) = self.flood_refused
                && matches!(&written, Poll::Ready(Ok(n)) if *n == bytes.len())
                && decode_wire_envelope(bytes).is_ok_and(|frame| {
                    frame.message_type() == MessageType::CommandResult
                        && decode_command_result(frame.payload()).is_ok_and(|result| {
                            result.command_id == 2 && result.status == CommandStatus::Rejected
                        })
                })
            {
                flood_refused.set(true);
            }
            written
        }

        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.writer).poll_flush(cx)
        }

        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Pin::new(&mut self.writer).poll_shutdown(cx)
        }
    }

    fn admitted() -> TestResult<AdmittedSession> {
        let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let channel_id = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let game_session_id = GameSessionId::decode(&id(44)).map_err(debug)?;
        let capabilities = [
            wire::CAPABILITY_HOUSE_PODIUM_V1,
            rotation::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1,
            CAPABILITY_LOGOUT_V1,
        ];
        let offers = capabilities.map(|id| OfferedCapability { id, requires: &[] });
        Ok(AdmittedSession {
            game_session_id,
            world_id,
            channel_id,
            runtime_actor: Some(crate::foundation::ExactActorRef::transport_fixture(
                world_id, channel_id,
            )),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            item_fence: Some(CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?,
                game_session_id,
                connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
                character_lease_generation: 1,
                runtime_scope: RuntimeScopeRefV1::instance(world_id, id(45)).map_err(debug)?,
                scope_ownership_generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
            }),
            continuity: SessionContinuity {
                selected_capabilities: SelectedCapabilities::select(&offers, &capabilities)
                    .ok_or("test capabilities")?,
                ..SessionContinuity::FRESH
            },
        })
    }

    async fn framed(
        owner: &Owner,
        admitted: AdmittedSession,
        commands: &[(u64, u32, &[u8])],
        expected: &[(u64, CommandStatus)],
    ) -> TestResult<AdmittedSession> {
        let (server, mut client) = tokio::io::duplex(65536);
        let (reader, writer) = tokio::io::split(server);
        let flood_refused = Cell::new(false);
        let mut repeat = Vec::new();
        let generation = admitted.continuity.connection_generation;
        let flood_frame = match owner.case {
            QueueCase::RetryFlood => Some(
                encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id: 1,
                        command_type: wire::COMMAND_QUERY,
                        payload: &id(71),
                    },
                )
                .map_err(debug)?,
            ),
            QueueCase::DuePrefix(DuePrefix::AckFlood) => {
                Some(oteryn_protocol_oteryn::encode_liveness_ack(generation, 1, 0).map_err(debug)?)
            }
            _ => None,
        };
        if let Some(frame) = flood_frame {
            repeat.extend_from_slice(&(frame.len() as u32).to_be_bytes());
            repeat.extend_from_slice(&frame);
        }
        let gate_after = match owner.case {
            QueueCase::WaitRetry { due: true, .. } | QueueCase::StepAckPrefix { .. } => Some(2),
            QueueCase::SaturatedHolder => Some(100),
            QueueCase::DuePrefix(prefix) if prefix.held() => Some(2),
            _ => None,
        };
        let encode = |(command_id, command_type, payload)| {
            if command_id == 0 {
                return oteryn_protocol_oteryn::encode_liveness_ack(generation, 1, 0);
            }
            encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id,
                    command_type,
                    payload,
                },
            )
        };
        let frames = commands
            .iter()
            .copied()
            .map(encode)
            .collect::<Result<Vec<_>, _>>()
            .map_err(debug)?;
        let read_before_gate =
            gate_after.map(|count| frames.iter().take(count).map(|frame| 4 + frame.len()).sum());
        let mut server = tokio::io::join(
            RotationRead {
                reader,
                owner,
                skipped_due_poll: false,
                read_before_gate,
                repeat: io::Cursor::new(repeat),
                flood_refused: &flood_refused,
            },
            ReplayWriter {
                writer,
                flood_refused: (owner.case == QueueCase::RetryFlood).then_some(&flood_refused),
                delay_replay: owner.case == QueueCase::DuePrefix(DuePrefix::DelayedReplay),
                delay: None,
            },
        );
        let client_side = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            if owner.case == QueueCase::SlowProbe {
                owner
                    .readable_at
                    .set(Some(Instant::now() + IDLE_LIVENESS.interval));
            }
            if matches!(
                owner.case,
                QueueCase::DuePrefix(
                    DuePrefix::Ack
                        | DuePrefix::DelayedAck
                        | DuePrefix::LongAck
                        | DuePrefix::AckFlood
                ) | QueueCase::StepAckPrefix { .. }
            ) {
                loop {
                    let frame = read_frame(&mut client).await?;
                    if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                        == MessageType::LivenessProbe
                    {
                        break;
                    }
                }
            }
            if matches!(owner.case, QueueCase::DuePrefix(prefix) if prefix.limited()) {
                // Put the integrity wake between service ticks so it reaches due arbitration.
                tokio::time::advance(Duration::from_millis(200)).await;
            }
            for frame in &frames {
                write_frame(&mut client, frame).await?;
            }
            if owner.case == QueueCase::DuePrefix(DuePrefix::PeerEof) {
                client.shutdown().await?;
            }
            if owner.case == QueueCase::StepSendFailure && generation == 1 {
                owner.step_committed.notified().await;
            }
            for &reply in expected {
                loop {
                    let frame = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    match envelope.message_type() {
                        MessageType::CommandResult => {
                            let result =
                                decode_command_result(envelope.payload()).map_err(debug)?;
                            assert_eq!((result.command_id, result.status), reply);
                            break;
                        }
                        MessageType::ProtocolError => {
                            return Err(format!("unexpected protocol error: {frame:?}").into());
                        }
                        _ => {}
                    }
                }
            }
            if matches!(owner.case, QueueCase::DuePrefix(prefix) if prefix.disconnects()) {
                // Keep reading until the server observes the read error or half-close.
                while read_frame(&mut client).await.is_ok() {}
            }
            drop(client);
            owner.peer_dropped.notify_one();
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let server_side = async {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let (client_result, end) = tokio::time::timeout(Duration::from_secs(12), async {
            tokio::join!(client_side, server_side)
        })
        .await?;
        client_result?;
        let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
            return Err(format!("unexpected House end: {end:?}").into());
        };
        Ok(ended)
    }

    async fn scenario(case: QueueCase) -> TestResult {
        use CommandStatus::{Accepted, DuplicateReplay, Rejected};
        const STEP: u32 = COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT;
        const UNSELECTED: u32 = COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT;
        let admitted = admitted()?;
        let owner = Owner {
            case,
            commands: SessionCommands::default(),
            approach_started: Cell::new(false),
            moves: Cell::new(0),
            busy_once: Cell::new(false),
            final_reads: Cell::new(0),
            projections: Cell::new(0),
            rotation_reads: Cell::new(0),
            rotations: Cell::new(0),
            readable_at: Cell::new(None),
            step_committed: Notify::new(),
            peer_dropped: Notify::new(),
        };
        let item = id(71);
        let step = encode_step_intent(StepDirection::East);
        let rotation = rotation::Request::Rotate(rotation::Target::Base(
            oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement: [&[1; 32][..], &1_u64.to_be_bytes()].concat(),
                expected_revision: 0,
            },
        ))
        .encode()
        .ok_or("rotation request")?;
        let mut commands: Vec<(u64, u32, &[u8])> = Vec::new();
        let mut expected = Vec::new();
        match case {
            QueueCase::PacedStep
            | QueueCase::Holder
            | QueueCase::Logout
            | QueueCase::PendingRetry
            | QueueCase::RetainedRetry => {
                match case {
                    QueueCase::PacedStep => {
                        commands.extend([(1, STEP, step.as_slice()), (2, STEP, step.as_slice())]);
                        expected.extend([(1, Accepted), (2, Accepted)]);
                    }
                    QueueCase::Holder => {
                        commands.push((1, STEP, &step));
                        expected.push((1, Accepted));
                    }
                    QueueCase::Logout => {
                        commands.push((1, COMMAND_TYPE_LOGOUT_INTENT, &[]));
                        expected.push((1, Rejected));
                    }
                    _ => {
                        commands.push((1, UNSELECTED, &[]));
                        expected.push((1, Rejected));
                    }
                }
                let query = commands.len() as u64 + 1;
                commands.extend([
                    (query, wire::COMMAND_QUERY, item.as_slice()),
                    (query + 1, UNSELECTED, &[]),
                ]);
                if case == QueueCase::PendingRetry {
                    commands.push((query, wire::COMMAND_QUERY, &item));
                } else if case == QueueCase::RetainedRetry {
                    commands.push((query - 1, UNSELECTED, &[]));
                    expected.push((query - 1, DuplicateReplay));
                }
                commands.push((query + 2, wire::COMMAND_PROJECTION, &item));
                expected.extend([
                    (query, Accepted),
                    (query + 1, Rejected),
                    (query + 2, Accepted),
                ]);
                framed(&owner, admitted, &commands, &expected).await?;
                assert_eq!(owner.projections.get(), 1);
            }
            QueueCase::SlowProbe | QueueCase::DueRotation => {
                if case == QueueCase::DueRotation {
                    commands.push((1, wire::COMMAND_QUERY, &item));
                    expected.push((1, Rejected));
                }
                let successor = commands.len() as u64 + 1;
                commands.push((successor, rotation::COMMAND, &rotation));
                expected.push((successor, Accepted));
                framed(&owner, admitted, &commands, &expected).await?;
                assert_eq!(owner.rotations.get(), 1);
            }
            QueueCase::WaitRetry { holder, .. } | QueueCase::StepAckPrefix { holder } => {
                let (prior_type, prior_payload, prior_status) = if holder {
                    (UNSELECTED, &[][..], Rejected)
                } else {
                    (STEP, step.as_slice(), Accepted)
                };
                commands.extend([(1, prior_type, prior_payload), (2, STEP, step.as_slice())]);
                if matches!(case, QueueCase::StepAckPrefix { .. }) {
                    commands.extend(std::iter::repeat_n((0, 0, &[][..]), LONG_ACK_PREFIX));
                }
                commands.extend([
                    (1, prior_type, prior_payload),
                    (3, wire::COMMAND_PROJECTION, &item),
                ]);
                framed(
                    &owner,
                    admitted,
                    &commands,
                    &[
                        (1, prior_status),
                        (1, DuplicateReplay),
                        (2, Accepted),
                        (3, Accepted),
                    ],
                )
                .await?;
                assert_eq!(owner.moves.get(), if holder { 1 } else { 2 });
                assert_eq!(owner.projections.get(), 1);
            }
            QueueCase::SaturatedHolder => {
                // STEP fills the integrity window, parks, then wakes with its retained predecessor ready.
                for id in 1..100 {
                    commands.push((id, UNSELECTED, &[]));
                    expected.push((id, Rejected));
                }
                commands.extend([(100, STEP, step.as_slice()), (99, UNSELECTED, &[])]);
                expected.extend([(99, DuplicateReplay), (100, Accepted)]);
                framed(&owner, admitted, &commands, &expected).await?;
                assert_eq!(owner.moves.get(), 1);
            }
            QueueCase::DuePrefix(DuePrefix::AckFlood) => {
                framed(
                    &owner,
                    admitted,
                    &[(1, wire::COMMAND_QUERY, &item)],
                    &[(1, Accepted)],
                )
                .await?;
                assert_eq!(owner.moves.get(), 2);
                assert_eq!(owner.final_reads.get(), 1);
            }
            QueueCase::DuePrefix(prefix) => {
                let prior = if prefix.limited() {
                    // Fill the 100-command integrity window with the query at slot 100.
                    99
                } else {
                    u64::from(matches!(
                        prefix,
                        DuePrefix::Retained | DuePrefix::DelayedReplay
                    ))
                };
                for id in 1..=prior {
                    commands.push((id, UNSELECTED, &[]));
                    expected.push((id, Rejected));
                }
                let query = prior + 1;
                commands.push((query, wire::COMMAND_QUERY, &item));
                match prefix {
                    DuePrefix::Ack | DuePrefix::DelayedAck => commands.push((0, 0, &[])),
                    DuePrefix::LongAck => {
                        commands.extend(std::iter::repeat_n((0, 0, &[][..]), LONG_ACK_PREFIX));
                    }
                    DuePrefix::Pending | DuePrefix::LimitedPending => {
                        commands.push((query, wire::COMMAND_QUERY, &item));
                    }
                    DuePrefix::Retained | DuePrefix::LimitedRetained | DuePrefix::DelayedReplay => {
                        commands.push((prior, UNSELECTED, &[]));
                        expected.push((prior, DuplicateReplay));
                    }
                    DuePrefix::HeldReadError | DuePrefix::PeerEof => {
                        commands.push((query + 1, UNSELECTED, &[]));
                    }
                    DuePrefix::ReadError | DuePrefix::AckFlood => {}
                }
                if !prefix.disconnects() {
                    commands.push((query + 1, rotation::COMMAND, &rotation));
                    expected.extend([(query, Rejected), (query + 1, Accepted)]);
                }
                framed(&owner, admitted, &commands, &expected).await?;
                assert_eq!(owner.moves.get(), 1);
                assert_eq!(owner.final_reads.get(), 0);
                assert_eq!(owner.rotations.get(), usize::from(!prefix.disconnects()));
            }
            QueueCase::RetryFlood => {
                framed(
                    &owner,
                    admitted,
                    &[(1, wire::COMMAND_QUERY, &item), (2, UNSELECTED, &[])],
                    &[(1, Accepted), (2, Rejected)],
                )
                .await?;
                assert_eq!(owner.moves.get(), 2);
                assert_eq!(owner.final_reads.get(), 1);
            }
            QueueCase::StepSendFailure => {
                let query = [(1, wire::COMMAND_QUERY, item.as_slice())];
                let mut ended = framed(&owner, admitted, &query, &[]).await?;
                assert_eq!(owner.moves.get(), 1);
                owner
                    .commands
                    .recover_trade_continuity(&mut ended)
                    .ok_or("recover podium continuity")?;
                assert!(
                    owner.commands.resumable(&ended),
                    "the failed STEP write stranded the query"
                );
                assert_eq!(ended.continuity.next_command_id, 2);
                ended.continuity.connection_generation = 2;
                ended
                    .item_fence
                    .as_mut()
                    .ok_or("House fence")?
                    .connection_generation = ConnectionGeneration::new(2).map_err(debug)?;
                framed(&owner, ended, &query, &[(1, DuplicateReplay)]).await?;
                assert_eq!(owner.moves.get(), 1);
            }
        }
        Ok(())
    }

    fn run_case(case: QueueCase) -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .start_paused(true)
                    .build()
                    .map_err(|error| error.to_string())?
                    .block_on(scenario(case))
                    .map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "House podium queue scenario panicked")??;
        Ok(())
    }

    #[test]
    fn paced_step_prefetch_reaches_podium_projection() -> TestResult {
        run_case(QueueCase::PacedStep)
    }

    #[test]
    fn holder_retry_prefetch_reaches_podium_projection() -> TestResult {
        run_case(QueueCase::Holder)
    }

    #[test]
    fn refused_logout_prefetch_reaches_podium_projection() -> TestResult {
        run_case(QueueCase::Logout)
    }

    #[test]
    fn pending_retry_during_podium_hold_keeps_projection_dispatchable() -> TestResult {
        run_case(QueueCase::PendingRetry)
    }

    #[test]
    fn retained_retry_during_podium_hold_replays_before_projection() -> TestResult {
        run_case(QueueCase::RetainedRetry)
    }

    #[test]
    fn rotation_receipt_miss_then_slow_probe_keeps_execution_budget() -> TestResult {
        run_case(QueueCase::SlowProbe)
    }

    #[test]
    fn fresh_rotation_at_final_podium_turn_cancels_query() -> TestResult {
        run_case(QueueCase::DueRotation)
    }

    #[test]
    fn house_queue_paced_step_replays_retained_retry_before_completion() -> TestResult {
        run_case(QueueCase::WaitRetry {
            holder: false,
            due: false,
        })
    }

    #[test]
    fn house_queue_holder_wait_replays_retained_retry_before_completion() -> TestResult {
        run_case(QueueCase::WaitRetry {
            holder: true,
            due: false,
        })
    }

    #[test]
    fn house_queue_due_turn_checks_for_successor_after_ack() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::Ack))
    }

    #[test]
    fn house_queue_due_turn_checks_for_successor_after_pending_retry() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::Pending))
    }

    #[test]
    fn house_queue_due_turn_checks_for_successor_after_retained_retry() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::Retained))
    }

    #[test]
    fn house_queue_due_turn_stops_on_read_error() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::ReadError))
    }

    #[test]
    fn house_queue_unselected_successor_and_pending_retry_flood_allow_progress() -> TestResult {
        run_case(QueueCase::RetryFlood)
    }

    #[test]
    fn house_queue_due_regression_paced_step_replays_ready_retry() -> TestResult {
        run_case(QueueCase::WaitRetry {
            holder: false,
            due: true,
        })
    }

    #[test]
    fn house_queue_due_regression_holder_turn_replays_ready_retry() -> TestResult {
        run_case(QueueCase::WaitRetry {
            holder: true,
            due: true,
        })
    }

    #[test]
    fn house_queue_due_turn_progresses_during_continuously_readable_acks() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::AckFlood))
    }

    #[test]
    fn house_queue_due_long_ack_prefix_reaches_selected_successor_before_step() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::LongAck))
    }

    #[test]
    fn house_queue_due_long_ack_prefix_replays_predecessor_before_paced_step() -> TestResult {
        run_case(QueueCase::StepAckPrefix { holder: false })
    }

    #[test]
    fn house_queue_due_long_ack_prefix_replays_predecessor_before_holder_step() -> TestResult {
        run_case(QueueCase::StepAckPrefix { holder: true })
    }

    #[test]
    fn house_queue_due_saturated_retry_preserves_ready_holder_step() -> TestResult {
        run_case(QueueCase::SaturatedHolder)
    }

    #[test]
    fn house_queue_due_regression_delayed_ack_checks_successor() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::DelayedAck))
    }

    #[test]
    fn house_queue_due_regression_limited_pending_retry_checks_successor() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::LimitedPending))
    }

    #[test]
    fn house_queue_due_regression_limited_retained_retry_checks_successor() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::LimitedRetained))
    }

    #[test]
    fn house_queue_due_regression_delayed_replay_checks_successor() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::DelayedReplay))
    }

    #[test]
    fn house_queue_due_regression_held_successor_read_error_stops_walk() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::HeldReadError))
    }

    #[test]
    fn house_queue_due_regression_held_successor_peer_eof_stops_walk() -> TestResult {
        run_case(QueueCase::DuePrefix(DuePrefix::PeerEof))
    }

    #[test]
    fn failed_automatic_step_write_allows_same_session_resume() -> TestResult {
        run_case(QueueCase::StepSendFailure)
    }
}
