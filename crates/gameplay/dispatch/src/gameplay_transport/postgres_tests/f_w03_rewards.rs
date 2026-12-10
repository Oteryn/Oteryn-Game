use super::boss_rewards_fixtures::{exchange, privacy::admit_peer};
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::boss_encounter::reward_chest::{
    BossRewardChestPlan, BossRewardContributor, BossRewardDeath, BossRewardItem,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::runtime_actor_spell_types::{
    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CharacterId, CharacterLease, CommandId, CommandRef,
    MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, ControllerBinding, FirstEntryOutcome,
    FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, admit_frame, serve_admitted,
};
use crate::gameplay_transport::guild_intent::GuildReply;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_batch_kills};
use crate::gameplay_transport::tcp_tls::{FAIL_FRAME_WRITE, read_frame, write_frame};
use crate::gameplay_transport::{ComposedFreshAdmission, SecureIdentifiers, item_fence_of};
use oteryn_gameplay_encounters::bosses::reward_chest::{
    FrozenBossContribution, PersonalRewardChest, RewardParticipation, contribution_loot_factors,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::boss_rewards::*;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::time::Duration;

#[test]
fn malformed_and_unknown_reward_selections_leave_the_live_entitlement_intact() -> TestResult {
    run_case(
        "malformed_and_unknown_reward_selections_leave_the_live_entitlement_intact",
        Case::Refusals,
    )
}

#[test]
fn lost_take_acknowledgement_replays_after_reconnect_and_fences_the_old_writer() -> TestResult {
    run_case(
        "lost_take_acknowledgement_replays_after_reconnect_and_fences_the_old_writer",
        Case::LostAcknowledgement,
    )
}

#[test]
fn native_reward_settlement_preserves_crystal_shares_draw_order_and_expiry() -> TestResult {
    run_case(
        "native_reward_settlement_preserves_crystal_shares_draw_order_and_expiry",
        Case::Parity,
    )
}

enum Case {
    Refusals,
    LostAcknowledgement,
    Parity,
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W03 reward case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, "f_w03_rewards", true, false).await?;
        let recovery = RecoverySource::start(&h).await?;
        if matches!(case, Case::LostAcknowledgement) {
            prepare_owned_session(&h).await?;
        } else {
            prepare_current_session(&h).await?;
        };
        let seal = h
            .recovery
            .seal_current()
            .map_err(|error| format!("W03 fixture recovery seal: {error:?}"))?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|error| format!("W03 fixture Character authority: {error:?}"))?;
        let mut deps = Dependencies::new()
            .map_err(|error| format!("W03 fixture native dependencies: {error:?}"))?;
        use crate::content::native_gameplay::test_support::{
            activated_nested_reward_boss_fixture, activated_with_loot_tables,
        };
        let (controller, pin) = if matches!(case, Case::Parity) {
            activated_nested_reward_boss_fixture(deps.admitted.world_id)
        } else {
            activated_with_loot_tables(deps.admitted.world_id, None)
        };
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("Item index")?;
        let reference = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or_else(|| format!("W03 fixture Item index lacks {key}@definition-r1"))
        };
        let reward_chest = "oteryn:item.tibia.i19250";
        let gold = "oteryn:item.tibia.i3031";
        let (bytes, pins) = reward_chest_bundle(
            (reward_chest, reference(reward_chest)?.get() - 1),
            (gold, reference(gold)?.get() - 1),
        )?;
        let base = crate::map::load(&bytes, &pins)
            .map_err(|error| format!("W03 fixture bundle load: {error:?}"))?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                if key == reward_chest {
                    // Crystal201189f data/items/items.xml:39545-39552 identifies
                    // i19250 as the immovable, non-pickupable reward chest. The
                    // production Item index resolves it, but current native Item
                    // profiles do not contain its physical policy. This test map
                    // explicitly authors an obstructing static chest at x=6; it
                    // supplies no production policy fallback or custody admission.
                    return Some(crate::map::facts::ItemDefinition {
                        reference: reference(key).ok()?,
                        solid: Some(true),
                        blocks_projectile: true,
                        pickupable: false,
                        door: false,
                    });
                }
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key).ok()?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(|error| {
            format!("W03 fixture physical bundle boot: {error:?}; palette={reward_chest},{gold}")
        })?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(|error| format!("W03 fixture bundle movement binding: {error:?}"))?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (7, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            3,
            content_pin,
        )
        .map_err(|error| format!("W03 fixture Channel runtime: {error:?}"))?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(|error| format!("W03 fixture actor position: {error:?}"))?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = item_fence_of(current).ok_or("current item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        // ITEM_VIEW_MOVE_V1 (4) requires WORLD_SPATIAL_ENTITIES (6). Omitting 6
        // legitimately prunes both 4 and its dependent BOSS_REWARDS_V1 (224).
        let supported = [4, 6, 117, CAPABILITY_BOSS_REWARDS_V1];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &supported)
                .ok_or("boss rewards offered capability closure")?;
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            supported.as_slice(),
            "the physical reward fixture must negotiate every required capability"
        );
        let result = if matches!(case, Case::Parity) {
            let peer = admitted_peer(&h, &deps, &owner, admitted).await?;
            parity(&h, &owner, &mut admitted, peer, index, reference(gold)?).await
        } else {
            let death = id(94);
            seed_entitlement(&h, &owner, admitted, index, reference(gold)?, death, 0).await?;
            match case {
                Case::Refusals => {
                    let mut peer = admitted_peer(&h, &deps, &owner, admitted).await?;
                    refusals(&h, &owner, &mut admitted, &mut peer, death).await
                }
                Case::LostAcknowledgement => lost_ack(&h, &owner, admitted, death).await,
                Case::Parity => Err("native case already selected".into()),
            }
        };
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        result
    })
}

fn reward_chest_bundle(
    chest: (&str, u32),
    gold: (&str, u32),
) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(chest, gold);
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    let sector = bundle
        .sectors
        .iter_mut()
        .find(|sector| sector.floor == -7 && sector.sx == 0 && sector.sy == 0)
        .ok_or("reward chest sector")?;
    let mut ground = sector
        .tiles
        .iter()
        .find(|tile| tile.x == 2 && tile.y == 0)
        .cloned()
        .ok_or("walkable tile template")?;
    // Extend the base row beside the chest with a peer tile and an out-of-reach tile.
    ground.x = 7;
    for y in [1, 2] {
        assert!(!sector.tiles.iter().any(|tile| tile.x == 7 && tile.y == y));
        ground.y = y;
        sector.tiles.push(ground.clone());
    }
    sector.tiles.sort_by_key(|tile| (tile.y, tile.x));
    let bytes = oteryn_world_bundle::writer::write_with_npcs(
        &bundle.manifest,
        &bundle.sectors,
        &bundle.spawns,
        &bundle.npcs,
    )
    .map_err(debug)?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    Ok((bytes, pins))
}

async fn walk_chest_corridor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    ys: [i32; 3],
) -> TestResult {
    let _permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("current movement lane")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("current movement actor")?;
    let position = |y| MovementLocalPosition { x: 7, y, floor: 7 };
    let [start, middle, end] = ys.map(position);
    let mut current = runtime
        .borrow_movement_position()
        .read(actor)
        .map_err(debug)?;
    assert_eq!(current.position(), start);
    for next in [middle, end] {
        assert_eq!(
            owner.movement_cells().index().lookup(
                owner.movement_cells().scope(),
                crate::content::LogicalCell {
                    x: next.x,
                    y: next.y,
                    z: i32::from(next.floor)
                },
            ),
            Ok(crate::content::CollisionClass::Walkable),
        );
        assert!(
            !runtime
                .position_occupied_by_other(actor, next)
                .map_err(debug)?
        );
        current = runtime
            .borrow_movement_position()
            .commit_cardinal(current, next)
            .map_err(debug)?;
        assert_eq!(current.position(), next);
    }
    Ok(())
}

async fn seed_entitlement(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    gold: std::num::NonZeroU32,
    death: [u8; 16],
    age: u64,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("recipient fence")?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
            .fetch_one(&h.pool)
            .await?;

    let definition = crate::gameplay_transport::item_look::typed_definition(index, gold)
        .ok_or("gold definition")?;
    let contribution = RewardParticipation {
        damage_dealt: 100,
        damage_received: 0,
        healing_others: 0,
    };
    let plan = BossRewardDeath {
        death,
        boss_key: "oteryn:boss.reward_fixture".into(),
        minted_at_unix_ms: u64::try_from(now)?
            .checked_sub(age)
            .ok_or("fixture mint time")?,
        contributors: vec![BossRewardContributor {
            character_id: fence.character_id,
            session_id: fence.game_session_id,
            lease_generation: fence.character_lease_generation,
            contribution,
        }],
        chests: vec![BossRewardChestPlan {
            character_id: fence.character_id,
            session_id: fence.game_session_id,
            lease_generation: fence.character_lease_generation,
            contribution,
            items: vec![
                BossRewardItem {
                    definition,
                    quantity: 1,
                    parent_ordinal: None,
                };
                3
            ],
        }],
    };
    assert!(
        h.root
            .settle_boss_reward_chests(
                owner.character,
                &h.node,
                fence.runtime_scope,
                fence.scope_ownership_generation,
                plan
            )
            .await?
    );
    Ok(())
}

async fn refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    peer: &mut AdmittedSession,
    death: [u8; 16],
) -> TestResult {
    let browse = encode_browse_request(&BrowseRequest {
        death,
        after_ordinal: 0,
    })
    .map_err(debug)?;
    let (_, initial) =
        exchange(owner, admitted, 1, COMMAND_TYPE_BOSS_REWARD_BROWSE, &browse).await?;
    let initial = decode_browse_reply(&initial).map_err(debug)?;
    assert_eq!(initial.status, BossRewardStatus::Ok);
    assert_eq!(initial.rows.len(), 3);
    let before = custody(h).await?;
    let take = encode_take_request(&TakeRequest {
        death,
        ordinal: initial.rows[0].ordinal,
    })
    .map_err(debug)?;
    let mut zero = take.clone();
    zero[17..].copy_from_slice(&0_u16.to_le_bytes());
    let malformed: [(u32, &[u8]); 3] = [
        (COMMAND_TYPE_BOSS_REWARD_BROWSE, &browse[..18]),
        (COMMAND_TYPE_BOSS_REWARD_TAKE, &take[..18]),
        (COMMAND_TYPE_BOSS_REWARD_TAKE, &zero),
    ];
    for (kind, payload) in malformed {
        assert_rejected(owner, admitted, kind, payload).await?;
    }

    let missing = id(95);
    let missing_browse = encode_browse_request(&BrowseRequest {
        death: missing,
        after_ordinal: 0,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (status, bytes) = exchange(
        owner,
        admitted,
        command,
        COMMAND_TYPE_BOSS_REWARD_BROWSE,
        &missing_browse,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_browse_reply(&bytes).map_err(debug)?,
        BrowseReply {
            death: missing,
            status: BossRewardStatus::Empty,
            expires_at_unix_ms: 0,
            rows: vec![],
            more: false,
        }
    );

    for selection in [
        TakeRequest { death, ordinal: 4 },
        TakeRequest {
            death: missing,
            ordinal: 1,
        },
    ] {
        let payload = encode_take_request(&selection).map_err(debug)?;
        let command = admitted.continuity.next_command_id;
        let (status, bytes) = exchange(
            owner,
            admitted,
            command,
            COMMAND_TYPE_BOSS_REWARD_TAKE,
            &payload,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_collect_reply(&bytes).map_err(debug)?,
            CollectReply {
                status: BossRewardStatus::Empty,
                moved: 0,
                remaining: 0,
            },
            "{selection:?}"
        );
    }
    let (status, bytes) =
        exchange(owner, peer, 1, COMMAND_TYPE_BOSS_REWARD_BROWSE, &browse).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_browse_reply(&bytes).map_err(debug)?,
        BrowseReply {
            death,
            status: BossRewardStatus::Empty,
            expires_at_unix_ms: 0,
            rows: vec![],
            more: false,
        }
    );
    let (status, bytes) = exchange(owner, peer, 2, COMMAND_TYPE_BOSS_REWARD_TAKE, &take).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_collect_reply(&bytes).map_err(debug)?,
        CollectReply {
            status: BossRewardStatus::Empty,
            moved: 0,
            remaining: 0,
        }
    );
    let command = admitted.continuity.next_command_id;
    let (_, after) = exchange(
        owner,
        admitted,
        command,
        COMMAND_TYPE_BOSS_REWARD_BROWSE,
        &browse,
    )
    .await?;
    assert_eq!(decode_browse_reply(&after).map_err(debug)?, initial);
    assert_eq!(custody(h).await?, before);
    Ok(())
}

async fn admitted_peer(
    h: &Harness,
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    recipient: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let session = admit_peer(h, owner.evidence, 1).await?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(session)
        .await?
        .0;
    let fence = item_fence_of(current).ok_or("peer item fence")?;
    assert_ne!(
        fence.character_id,
        recipient
            .item_fence
            .ok_or("recipient item fence")?
            .character_id
    );
    let actor = {
        let _permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("current channel lane")?;
        let mut runtime = owner.runtime.lock().await;
        assert_eq!(runtime.binding().runtime_scope(), fence.runtime_scope);
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                MovementLocalPosition {
                    x: 7,
                    y: 1,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        actor
    };
    deps.initialize_player(owner, actor, session).await;
    Ok(AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("live peer transport")?,
            account_id: id(121),
        }),
        continuity: SessionContinuity {
            selected_capabilities: recipient.continuity.selected_capabilities,
            ..SessionContinuity::FRESH
        },
        item_fence: Some(fence),
        ..recipient
    })
}

type Custody = (serde_json::Value, serde_json::Value, i64, i64, i64);

async fn custody(h: &Harness) -> TestResult<Custody> {
    Ok(sqlx::query_as(
        "SELECT (SELECT to_jsonb(c) FROM game_character_boss_reward_chests c),
                (SELECT jsonb_agg(to_jsonb(i) ORDER BY item_ordinal) FROM game_boss_reward_items i),
                (SELECT count(*) FROM game_boss_reward_item_collections),
                (SELECT count(*) FROM game_item_instances),
                (SELECT count(*) FROM game_item_audit_outbox)",
    )
    .fetch_one(&h.pool)
    .await?)
}

// The existing exchange helper accepts only Accepted and DuplicateReplay.
async fn assert_rejected(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    let before = *admitted;
    let id = before.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(4096);
    let serving = async { serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await };
    let driving = async {
        wait_for_snapshot(&mut client).await?;
        let frame = encode_client_command(
            before.continuity.connection_generation,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, id);
                assert_eq!(
                    reply.status,
                    CommandStatus::Rejected,
                    "kind {kind}, payload {payload:?}"
                );
                assert!(reply.payload.is_empty());
                break;
            }
        }
        drop(client);
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (ended, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;
    match ended {
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) => *admitted = current,
        _ => return Err(format!("malformed command closed unexpectedly: {ended:?}").into()),
    }
    Ok(())
}

async fn lost_ack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    death: [u8; 16],
) -> TestResult {
    let browse = encode_browse_request(&BrowseRequest {
        death,
        after_ordinal: 0,
    })
    .map_err(debug)?;
    let (_, initial) = exchange(
        owner,
        &mut admitted,
        1,
        COMMAND_TYPE_BOSS_REWARD_BROWSE,
        &browse,
    )
    .await?;
    let initial_page = decode_browse_reply(&initial).map_err(debug)?;
    assert_eq!(initial_page.status, BossRewardStatus::Ok);
    assert_eq!(initial_page.rows.len(), 3);
    let before = custody(h).await?;
    let take = encode_take_request(&TakeRequest {
        death,
        ordinal: initial_page.rows[0].ordinal,
    })
    .map_err(debug)?;

    // The transport fails as the production connection attempts the command result.
    // The client sends an intent and observes EOF without ever receiving its result.
    let (mut server, mut client) = tokio::io::duplex(4096);
    let serving = async {
        let ended = FAIL_FRAME_WRITE
            .scope(
                |frame| {
                    decode_wire_envelope(frame)
                        .is_ok_and(|envelope| envelope.message_type() == MessageType::CommandResult)
                },
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await;
        drop(server);
        ended
    };
    let driving = async {
        let mut last_applied = wait_for_snapshot(&mut client).await?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: 2,
                command_type: COMMAND_TYPE_BOSS_REWARD_TAKE,
                payload: &take,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(envelope.message_type(), MessageType::CommandResult);
                    last_applied = last_applied.max(envelope.server_sequence());
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<u64, Box<dyn std::error::Error>>(last_applied)
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    let last_applied = result?;
    let lost = match end {
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) => current,
        _ => return Err(format!("reward result write ended with {end:?}").into()),
    };
    assert_eq!(lost.continuity.next_command_id, 3);
    assert!(last_applied < lost.continuity.server_sequence);
    let settled = custody(h).await?;
    assert_eq!(settled.2, before.2 + 1);
    assert_eq!(settled.3, before.3 + 1);
    assert_eq!(settled.4, before.4 + 1);
    assert_eq!(settled.0["item_count"], 2);
    let placement: (i32, i64, String, i64) = sqlx::query_as(
        "SELECT c.item_ordinal, c.command_id::bigint, i.definition_production_key, i.quantity
         FROM game_boss_reward_item_collections c
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_item_container_entries e USING(item_instance_id)
         WHERE i.lifecycle=1 AND e.parent_item_instance_id=c.parent_item_instance_id",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(placement, (1, 2, "oteryn:item.tibia.i3031".into(), 1));
    super::maintain_ready(&h.root).await?;
    assert_eq!(
        owner.lose_control(lost, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );

    let token = RecoverySource::token(72)?;
    let resume = oteryn_protocol_oteryn::recovery::encode_client_resume(
        &oteryn_protocol_oteryn::recovery::ClientResumeValue {
            game_session_id: lost.game_session_id,
            reconnect_material: token.as_bytes(),
            last_applied_server_sequence: last_applied,
            schema_revision: 1,
            client_build_id: "w03-lost-ack",
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(4096);
    let mut resumed = admit_frame(&mut server, &resume, owner, &SecureIdentifiers)
        .await
        .map_err(debug)?;
    assert_eq!(resumed.game_session_id, lost.game_session_id);
    assert_eq!(resumed.runtime_actor, lost.runtime_actor);
    assert_eq!(
        resumed.continuity.connection_generation,
        lost.continuity.connection_generation + 1
    );
    assert_eq!(resumed.continuity.next_command_id, 3);
    let frame = read_frame(&mut client).await?;
    assert_eq!(
        decode_wire_envelope(&frame).map_err(debug)?.message_type(),
        MessageType::ServerResumeAccepted
    );

    let (status, receipt) =
        exchange(owner, &mut resumed, 2, COMMAND_TYPE_BOSS_REWARD_TAKE, &take).await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(
        decode_collect_reply(&receipt).map_err(debug)?,
        CollectReply {
            status: BossRewardStatus::Ok,
            moved: 1,
            remaining: 0
        }
    );
    walk_chest_corridor(owner, resumed, [0, 1, 2]).await?;
    let GuildReply::Payload(durable) = owner
        .boss_rewards_command(resumed, 2, COMMAND_TYPE_BOSS_REWARD_TAKE, &take)
        .await
    else {
        return Err("current generation must be able to read the durable receipt".into());
    };
    assert_eq!(durable, receipt);

    let old_take = encode_take_request(&TakeRequest {
        death,
        ordinal: initial_page.rows[1].ordinal,
    })
    .map_err(debug)?;
    let GuildReply::Payload(refused) = owner
        .boss_rewards_command(lost, 3, COMMAND_TYPE_BOSS_REWARD_TAKE, &old_take)
        .await
    else {
        return Err("old writer must receive the fenced refusal".into());
    };
    assert_eq!(
        decode_collect_reply(&refused).map_err(debug)?,
        CollectReply {
            status: BossRewardStatus::Rejected,
            moved: 0,
            remaining: 0
        }
    );

    walk_chest_corridor(owner, resumed, [2, 1, 0]).await?;
    let (_, remainder) = exchange(
        owner,
        &mut resumed,
        3,
        COMMAND_TYPE_BOSS_REWARD_BROWSE,
        &browse,
    )
    .await?;
    let expected = BrowseReply {
        rows: initial_page.rows[1..].to_vec(),
        ..initial_page
    };
    assert_eq!(decode_browse_reply(&remainder).map_err(debug)?, expected);
    assert_eq!(custody(h).await?, settled);
    eprintln!(
        "W03_WIRE initial={initial:?} take={take:?} receipt={receipt:?} remainder={remainder:?}"
    );
    Ok(())
}

async fn wait_for_snapshot(client: &mut tokio::io::DuplexStream) -> TestResult<u64> {
    let mut target_sequence = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotBegin => {
                target_sequence = Some(
                    oteryn_protocol_oteryn::decode_snapshot_begin(envelope.payload())
                        .map_err(debug)?
                        .target_server_sequence,
                );
            }
            MessageType::SnapshotCommit => {
                return target_sequence.ok_or_else(|| "snapshot commit without begin".into());
            }
            _ => {}
        }
    }
}

async fn parity(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    peer: AdmittedSession,
    index: &crate::content::item_ref::ItemDefinitionIndex,
    gold: std::num::NonZeroU32,
) -> TestResult {
    const BOSS: &str = "oteryn:creature.rat";
    const SEVEN_DAYS_MS: u64 = 7 * 24 * 60 * 60 * 1_000;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("active native gameplay")?;
    let policy = native
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.definition_key == BOSS && policy.reward_boss == Some(true))
        .ok_or("qualified reward rat policy")?;
    let fence = admitted.item_fence.ok_or("recipient fence")?;
    let character = CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?;
    let actor = admitted.runtime_actor.ok_or("recipient actor")?;
    let peer_actor = peer.runtime_actor.ok_or("peer actor")?;
    let now = owner.owner_now();
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                admitted.game_session_id,
                CharacterLease::new(character, fence.character_lease_generation).map_err(debug)?,
            )
            .map_err(debug)?;
        let pin = runtime.content_pin().clone();
        let boss = runtime
            .realize_native_qualification_spawn(
                pin,
                BOSS,
                MovementLocalPosition {
                    x: 3,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?
            .actor;
        let attack = owner.states.attack.lock().await;
        let queue = attack.kills();
        queue.boss_damage_received(&runtime, boss, actor, admitted.game_session_id, 100, 1);
        queue.boss_damage_received(&runtime, boss, peer_actor, peer.game_session_id, 10, 1);
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: character,
            current_lease_generation: fence.character_lease_generation,
            command: CommandRef::new(admitted.game_session_id, CommandId::new(91).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "w03:reward-rat-lethal".into(),
                revisions: ["r1"; 5].map(str::to_owned),
            },
            binding: b"w03-reward-rat-lethal".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1_000,
            effects: vec![OwnerCombatEffect {
                target: boss,
                sub_ordinal: 0,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(boss).map_err(debug)?,
                    magnitude: policy.maximum_health,
                },
            }],
            deferred: None,
        };
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert!(receipt.applied);
        record_batch_kills(
            &mut runtime,
            KillSink {
                prey: None,
                activity: &[],
                queue,
                rewards: native.reward_table(),
                charms: None,
            },
            &receipt,
            batch.now_ms,
        );
        assert!(queue.has_session(admitted.game_session_id));
    }
    assert_eq!(
        owner.drain_kill_rewards(admitted.game_session_id).await,
        DrainOutcome::Drained
    );

    let (id_bytes, minted, deadline): (Vec<u8>, i64, i64) = sqlx::query_as(
        "SELECT uuid_send(death_id), minted_at, expires_at FROM game_boss_reward_deaths",
    )
    .fetch_one(&h.pool)
    .await?;
    let death: [u8; 16] = id_bytes.try_into().map_err(|_| "native death UUID")?;
    // Crystal 201189f8 src/io/iologindata_save_player.cpp:625 fixes the seven-day lifetime.
    assert_eq!(u64::try_from(deadline - minted)?, SEVEN_DAYS_MS);

    type CensusRow = (Vec<u8>, i64, i64, i64, bool, i32);
    let census: Vec<CensusRow> = sqlx::query_as(
        "SELECT uuid_send(character_id), damage_dealt::bigint, damage_received::bigint,
                healing_others::bigint, eligible, item_count
         FROM game_boss_reward_contributors ORDER BY character_id",
    )
    .fetch_all(&h.pool)
    .await?;
    let health = policy.maximum_health;
    // Crystal 201189f8 data/scripts/systems/reward_chest.lua:28-83 normalizes the
    // three dimensions with totals seeded at 0.1 and counts every nonzero score.
    // Ordinary boss eligibility follows Oteryn's boss-rewards-v1 damage guard.
    assert_eq!(
        census,
        [
            (
                fence.character_id.as_bytes().to_vec(),
                health,
                100,
                0,
                true,
                2
            ),
            (
                peer.item_fence
                    .ok_or("peer fence")?
                    .character_id
                    .as_bytes()
                    .to_vec(),
                0,
                10,
                0,
                false,
                0
            ),
        ]
    );
    let participants = [
        FrozenBossContribution {
            character: *fence.character_id.as_bytes(),
            contribution: RewardParticipation {
                damage_dealt: u64::try_from(health)?,
                damage_received: 100,
                healing_others: 0,
            },
        },
        FrozenBossContribution {
            character: *peer.item_fence.ok_or("peer fence")?.character_id.as_bytes(),
            contribution: RewardParticipation {
                damage_dealt: 0,
                damage_received: 10,
                healing_others: 0,
            },
        },
    ];
    let base = 2_f64.powf(-1.0 / 3.0);
    let scores = [
        (health as f64 / (health as f64 + 0.1) + 100.0 / 110.1) / 3.0,
        (10.0 / 110.1) / 3.0,
    ];
    let expected = scores.map(|score| base * (1.0 + base).powf(score * 2.0));
    let factors = contribution_loot_factors(&participants);
    assert_eq!(factors.len(), expected.len());
    for (actual, expected) in factors.iter().zip(expected) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected Crystal factor {expected}, got {actual}"
        );
    }
    assert!(
        expected[0] * 0.95 > 1.0,
        "both fixture entries succeed at minimum Crystal jitter"
    );

    // Crystal 201189f8 data/libs/functions/monstertype.lua:18-23 and
    // data/libs/systems/reward_boss.lua:24-46 traverse the bag before its child.
    let bag = index
        .definition_ref("Item", "oteryn:item.tibia.i2863", "definition-r1")
        .ok_or("fixture bag")?;
    let browse = encode_browse_request(&BrowseRequest {
        death,
        after_ordinal: 0,
    })
    .map_err(debug)?;
    let (_, bytes) = exchange(owner, admitted, 1, COMMAND_TYPE_BOSS_REWARD_BROWSE, &browse).await?;
    assert_eq!(
        decode_browse_reply(&bytes).map_err(debug)?,
        BrowseReply {
            death,
            status: BossRewardStatus::Ok,
            expires_at_unix_ms: u64::try_from(deadline)?,
            rows: vec![RewardRow {
                ordinal: 1,
                definition_reference: bag.get(),
                quantity: 1
            }],
            more: false,
        }
    );
    let take = encode_take_request(&TakeRequest { death, ordinal: 1 }).map_err(debug)?;
    let (_, bytes) = exchange(owner, admitted, 2, COMMAND_TYPE_BOSS_REWARD_TAKE, &take).await?;
    assert_eq!(
        decode_collect_reply(&bytes).map_err(debug)?,
        CollectReply {
            status: BossRewardStatus::Ok,
            moved: 2,
            remaining: 0
        }
    );
    let (_, bytes) = exchange(owner, admitted, 3, COMMAND_TYPE_BOSS_REWARD_BROWSE, &browse).await?;
    assert_eq!(
        decode_browse_reply(&bytes).map_err(debug)?,
        BrowseReply {
            death,
            status: BossRewardStatus::Empty,
            expires_at_unix_ms: u64::try_from(deadline)?,
            rows: vec![],
            more: false,
        }
    );
    let retained: Vec<(i32, Option<i32>, String, bool, bool)> = sqlx::query_as(
        "SELECT item_ordinal, parent_item_ordinal, definition_production_key,
                collected_transaction_id IS NOT NULL, expired
         FROM game_boss_reward_items ORDER BY item_ordinal",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        retained,
        [
            (1, None, "oteryn:item.tibia.i2863".into(), true, false),
            (2, Some(1), "oteryn:item.tibia.i3031".into(), true, false),
        ]
    );

    let mut chest = PersonalRewardChest::reopen(
        BOSS.to_owned(),
        death,
        u64::try_from(minted)?,
        participants[0],
        vec![gold],
    )
    .ok_or("retained expiry")?;
    let deadline = u64::try_from(deadline)?;
    assert!(!chest.expire(deadline - 1));
    assert_eq!(chest.items(), &[gold]);
    assert!(chest.expire(deadline));
    assert!(chest.items().is_empty());

    let expired = id(96);
    seed_entitlement(h, owner, *admitted, index, gold, expired, SEVEN_DAYS_MS).await?;
    let take = encode_take_request(&TakeRequest {
        death: expired,
        ordinal: 1,
    })
    .map_err(debug)?;
    let (_, bytes) = exchange(owner, admitted, 4, COMMAND_TYPE_BOSS_REWARD_TAKE, &take).await?;
    assert_eq!(
        decode_collect_reply(&bytes).map_err(debug)?,
        CollectReply {
            status: BossRewardStatus::Expired,
            moved: 0,
            remaining: 0
        }
    );
    let rows: Vec<(i32, bool, bool)> = sqlx::query_as(
        "SELECT item_ordinal, expired, collected_transaction_id IS NOT NULL
         FROM game_boss_reward_items WHERE death_id=encode($1,'hex')::uuid ORDER BY item_ordinal",
    )
    .bind(expired.as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(rows, [(1, true, false), (2, true, false), (3, true, false)]);
    Ok(())
}
