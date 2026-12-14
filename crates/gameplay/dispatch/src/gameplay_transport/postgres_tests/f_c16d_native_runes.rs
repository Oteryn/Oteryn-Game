use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, join_two, run};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::rune_use_bridge_fixtures::install_source_rune_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::actor_spell::NativeCastDispatch;
use crate::gameplay_transport::capabilities::{RUNE_USE_OFFERED, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, UseCommand,
    serve_admitted,
};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::rune_use_bridge::LegacyRuneUse;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::{SpellCastIntent, SpellTarget, SpellTargetPosition};
use oteryn_protocol_oteryn::actor_spell_item_v2::{ItemSpellCastIntent, TargetItemInstance};
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};
use tokio::io::AsyncWriteExt;

use crate::gameplay_transport::rune_use_bridge::test_faults::{self, Point};
use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
use tokio::io::DuplexStream;

#[path = "client_e2e/c16d.rs"]
mod c16d;

const GROUND_STACK_LIMIT: usize = crate::durability::ground_cell_limit::GROUND_CELL_ROOT_LIMIT;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Acknowledged,
    LostAck,
    StaleTransport,
    StaleTarget,
    Obstructed,
    UniqueItem,
    ClaimedCorpse,
    TopItem,
    RemovalLimit,
}

#[test]
fn chameleon_aimed_cast_consumes_one_rune_and_replays_the_installed_item_look() -> TestResult {
    run_case(
        3178,
        Delivery::Acknowledged,
        "chameleon_aimed_cast_consumes_one_rune_and_replays_the_installed_item_look",
    )
}

#[test]
fn disintegrate_aimed_cast_retires_a_whole_stack_and_replays_one_debit() -> TestResult {
    run_case(
        3197,
        Delivery::Acknowledged,
        "disintegrate_aimed_cast_retires_a_whole_stack_and_replays_one_debit",
    )
}

#[test]
fn chameleon_lost_ack_replays_one_charge_and_keeps_original_item_look_deadline() -> TestResult {
    run_case(
        3178,
        Delivery::LostAck,
        "chameleon_lost_ack_replays_one_charge_and_keeps_original_item_look_deadline",
    )
}

#[test]
fn disintegrate_lost_ack_replays_one_charge_and_one_stack_retirement() -> TestResult {
    run_case(
        3197,
        Delivery::LostAck,
        "disintegrate_lost_ack_replays_one_charge_and_one_stack_retirement",
    )
}

#[test]
fn chameleon_old_transport_cannot_spend_a_rune_or_install_a_look() -> TestResult {
    run_case(
        3178,
        Delivery::StaleTransport,
        "chameleon_old_transport_cannot_spend_a_rune_or_install_a_look",
    )
}

#[test]
fn disintegrate_old_transport_cannot_spend_a_rune_or_retire_ground_items() -> TestResult {
    run_case(
        3197,
        Delivery::StaleTransport,
        "disintegrate_old_transport_cannot_spend_a_rune_or_retire_ground_items",
    )
}

#[test]
fn chameleon_rejects_a_stale_ground_item_locator_without_spending() -> TestResult {
    run_case(
        3178,
        Delivery::StaleTarget,
        "chameleon_rejects_a_stale_ground_item_locator_without_spending",
    )
}

#[test]
fn chameleon_selects_the_top_item_in_a_mixed_stack() -> TestResult {
    run_case(
        3178,
        Delivery::TopItem,
        "chameleon_selects_the_top_item_in_a_mixed_stack",
    )
}

#[test]
fn disintegrate_retires_only_eligible_stacks_on_a_full_ground_tile() -> TestResult {
    run_case(
        3197,
        Delivery::RemovalLimit,
        "disintegrate_retires_only_eligible_stacks_on_a_full_ground_tile",
    )
}

#[test]
fn chameleon_refuses_a_target_behind_a_wall_without_changing_its_stack() -> TestResult {
    run_case(
        3178,
        Delivery::Obstructed,
        "chameleon_refuses_a_target_behind_a_wall_without_changing_its_stack",
    )
}

#[test]
fn chameleon_copies_a_movable_unique_map_item_and_spends_one_charge() -> TestResult {
    run_case(
        3178,
        Delivery::UniqueItem,
        "chameleon_copies_a_movable_unique_map_item_and_spends_one_charge",
    )
}

#[test]
fn disintegrate_removes_eligible_ground_and_preserves_donor_excluded_corpse() -> TestResult {
    run_case(
        3197,
        Delivery::ClaimedCorpse,
        "disintegrate_removes_eligible_ground_and_preserves_donor_excluded_corpse",
    )
}

fn run_case(rune: u32, delivery: Delivery, name: &'static str) -> TestResult {
    run_case_with_client(rune, delivery, name, false)
}

fn run_case_with_client(rune: u32, delivery: Delivery, name: &'static str, client: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "f_c16d", true, false).await?;
                harness
                    .run_clean(async |harness| {
                        tokio::time::timeout(
                            std::time::Duration::from_secs(240),
                            scenario(harness, rune, delivery, client),
                        )
                        .await?
                    })
                    .await?;
                println!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "C16d dispatch case thread panicked")?
        .map_err(Into::into)
}

async fn scenario(harness: &Harness, rune: u32, delivery: Delivery, client: bool) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
    let recovery = if delivery == Delivery::LostAck {
        let recovery = RecoverySource::start(harness).await?;
        prepare_owned_session(harness).await?;
        Some(recovery)
    } else {
        prepare_current_session(harness).await?;
        None
    };
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let source = include_bytes!(
        "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
    );
    let (controller, pin) = production_generation_with_source(world, "content-1", Some(source))?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let cells = room.movement_cells();
    let (start, target) = match delivery {
        Delivery::Obstructed => ((9, 8), (12, 11)),
        _ => ((13, 11), (12, 11)),
    };
    let start = MovementLocalPosition {
        x: start.0,
        y: start.1,
        floor: -7,
    };
    let target = MovementLocalPosition {
        x: target.0,
        y: target.1,
        floor: -7,
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies =
        Dependencies::with_content(channel_pin, room.clone(), native.spell_book().clone())?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    {
        let mut runtime = dependencies.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                    2,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
    }
    let mut owner = dependencies.owner(harness, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
        owner.states.test_owner_time.store(10_000_001, std::sync::atomic::Ordering::Relaxed);
    }
    install_source_rune_rooms(&mut owner, &room);
    owner.movement_cells = cells.into();
    let wire_target = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .and_then(|frame| {
                frame.project(MovementLocalPosition {
                    x: target.x,
                    y: target.y,
                    floor: target.floor,
                })
            })
            .ok_or("project utility-rune item target")?
    };

    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: druid.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // Use the real build writer and reload its durable magic level before USE.
    let trained =
        DurableBuildState::new(druid.vocation(), (10, 0), druid.skills()).map_err(debug)?;
    harness
        .root
        .commit_character_build(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                cause: BuildCause::Training,
                before: druid,
                after: trained.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    {
        let runtime = dependencies.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(
                    &runtime,
                    actor,
                    session,
                    CharacterCastFacts {
                        level: 50,
                        magic_level: 10,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &trained));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;

    let rune_key = format!("oteryn:item.tibia.i{rune}");
    seed_main_backpack(harness, &[(&rune_key, 3)]).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(RUNE_USE_OFFERED, &[4, 6, 15, 22])
            .ok_or("rune capabilities")?;
    assert!(owner.ensure_source_map_initialized().await);
    let ground_target = {
        let runtime = dependencies.runtime.lock().await;
        crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
            &room,
            &runtime,
            MovementLocalPosition {
                x: target.x,
                y: target.y,
                floor: target.floor,
            },
        )
        .map_err(debug)?
    };

    let mut excluded_corpse = None;
    match delivery {
        Delivery::RemovalLimit => {
            clone_ground_stacks(&harness.pool, &ground_target.spatial_position, delivery).await?;
            tag_oldest_ground_stack(&harness.pool, &ground_target.spatial_position).await?;
        }
        Delivery::TopItem => {
            clone_ground_stacks(&harness.pool, &ground_target.spatial_position, delivery).await?;
        }
        Delivery::UniqueItem => {
            tag_unique_ground_stack(&harness.pool, &ground_target.spatial_position).await?;
        }
        Delivery::ClaimedCorpse => {
            harness.seed_pvp_target().await?;
            // Crystal's item ID allow/deny rule is independent of the claimant.
            excluded_corpse =
                Some(mint_claimed_corpse(&harness.pool, &owner, &ground_target, 4240).await?);
            mint_claimed_corpse(&harness.pool, &owner, &ground_target, 3994).await?;
        }
        _ => {}
    }
    let before = tile_items(&harness.pool, &ground_target.spatial_position).await?;
    match delivery {
        Delivery::TopItem => assert_eq!(before.len(), 2),
        Delivery::ClaimedCorpse => assert_eq!(before.len(), 3),
        Delivery::RemovalLimit => assert_eq!(before.len(), GROUND_STACK_LIMIT),
        _ => {
            assert_eq!(before.len(), 1);
            assert_eq!(before[0].1, 100);
        }
    }

    let expected_survivors = if delivery == Delivery::RemovalLimit {
        let removable: Vec<String> = sqlx::query_scalar(
            "SELECT item_instance_id::text FROM (
                SELECT item_instance_id,row_number() OVER (ORDER BY stack_ordinal DESC) AS rank
                FROM game_item_ground_locations WHERE spatial_position=$1
             ) AS ranked WHERE rank IN (1,$2)",
        )
        .bind(&ground_target.spatial_position)
        .bind(i64::try_from(GROUND_STACK_LIMIT - 1)?)
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(removable.len(), 2);
        before
            .iter()
            .filter(|(id, _)| !removable.contains(id))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    let command = UseCommand {
        game_session_id: session,
        command_id: admitted.continuity.next_command_id,
        item_fence: admitted.item_fence,
    };
    let target = SpellTargetPosition {
        x: wire_target.x,
        y: wire_target.y,
        floor: wire_target.floor,
    };
    if delivery == Delivery::StaleTarget {
        let (bytes, revision): (Vec<u8>, String) = sqlx::query_as(
            "SELECT uuid_send(i.item_instance_id),i.state_revision::text
             FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id)
             WHERE i.definition_production_key='oteryn:item.tibia.i3447'
               AND g.spatial_position<>$1 ORDER BY g.stack_ordinal LIMIT 1",
        )
        .bind(&ground_target.spatial_position)
        .fetch_one(&harness.pool)
        .await?;
        let spell = native
            .spell_book()
            .spells
            .iter()
            .position(|spell| {
                matches!(
                    spell.carrier,
                    crate::spell::Carrier::Rune { item: 3178, .. }
                )
            })
            .ok_or("Chameleon spell index")?;
        let command_target = SpellTargetPosition {
            x: target.x,
            y: target.y,
            floor: -7,
        };
        let access = owner.refresh_and_apply_spell_access(actor, session).await;
        let outcome = owner
            .cast_rune_item(
                actor,
                session,
                command.command_id,
                &ItemSpellCastIntent {
                    intent: SpellCastIntent {
                        spell: std::num::NonZeroU32::new(u32::try_from(spell)? + 1)
                            .ok_or("spell index")?,
                        target: SpellTarget::Position(command_target),
                        aim_at_target: false,
                    },
                    rune_item_instance: id(71),
                    expected_state_revision: 1,
                    target_item: Some(TargetItemInstance {
                        item_instance: bytes.as_slice().try_into()?,
                        expected_state_revision: revision.parse()?,
                    }),
                },
                LegacyRuneUse {
                    original: UseIntent {
                        target: UseTarget::Item(std::num::NonZeroU64::MIN),
                        use_with: None,
                        use_with_map_item: None,
                        use_with_position: Some(target),
                    },
                    creature: None,
                    fence: command.item_fence.ok_or("stale target fixture fence")?,
                },
                &access,
            )
            .await;
        assert!(
            matches!(
                outcome,
                NativeCastDispatch::RuneRefused(UseDisposition::TargetIllegal)
            ),
            "{outcome:?}"
        );
        assert_debit(&harness.pool, false).await?;
        assert_eq!(
            tile_items(&harness.pool, &ground_target.spatial_position).await?,
            before
        );
        assert_eq!(
            appearance_started(&owner, &dependencies, "oteryn:item.tibia.i3446").await?,
            None
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    if delivery == Delivery::StaleTransport {
        let changed = sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET
               current_transport_ref=$1,current_generation=current_generation+1
             WHERE game_session_id=encode($2,'hex')::uuid",
        )
        .bind([11_u8; 16].as_slice())
        .bind(session.as_bytes().as_slice())
        .execute(&harness.pool)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        let refused = owner
            .use_rune(
                actor,
                command,
                UseIntent {
                    target: UseTarget::Item(std::num::NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: Some(target),
                },
                Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                    71,
                ))),
                true,
                false,
            )
            .await
            .ok_or("stale transport refusal")?;
        assert_eq!(refused.disposition, UseDisposition::Rejected);
        assert_debit(&harness.pool, false).await?;
        assert_eq!(
            tile_items(&harness.pool, &ground_target.spatial_position).await?,
            before
        );
        assert_eq!(
            appearance_started(&owner, &dependencies, "oteryn:item.tibia.i3446").await?,
            None
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    let expected_refusal = match delivery {
        Delivery::Obstructed => Some(UseDisposition::TargetIllegal),
        _ => None,
    };
    if client {
        let blocked = expected_refusal.is_some();
        c16d::exercise(&owner, admitted, wire_target, blocked).await?;
        assert_debit(&harness.pool, !blocked).await?;
        let after = tile_items(&harness.pool, &ground_target.spatial_position).await?;
        if blocked {
            assert_eq!(after, before);
        } else {
            assert!(after.is_empty());
            assert_retired(&harness.pool, &[before[0].0.as_str()]).await?;
        }
        return Ok(());
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        match end {
            ConnectionEnd::AdmittedThenDisconnected(session) => {
                Ok::<_, Box<dyn std::error::Error>>(session)
            }
            other => Err(format!("unexpected connection end: {other:?}").into()),
        }
    };
    let casting = async {
        let intent = UseIntent {
            target: UseTarget::Item(inventory_handle(&mut client).await?),
            use_with: None,
            use_with_map_item: None,
            use_with_position: Some(target),
        };
        if delivery == Delivery::LostAck {
            test_faults::arm(Point::AfterCommit);
        }
        send_use(
            &mut client,
            admitted.continuity.connection_generation,
            command.command_id,
            &intent,
        )
        .await?;
        if delivery == Delivery::LostAck {
            assert_no_ack(&mut client).await?;
        } else if let Some(disposition) = expected_refusal {
            expect_reply(
                &mut client,
                command.command_id,
                if disposition == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                },
                disposition,
            )
            .await?;
            client.shutdown().await?;
        } else {
            expect_reply(
                &mut client,
                command.command_id,
                CommandStatus::Accepted,
                UseDisposition::Committed,
            )
            .await?;
            send_use(
                &mut client,
                admitted.continuity.connection_generation,
                command.command_id,
                &intent,
            )
            .await?;
            expect_reply(
                &mut client,
                command.command_id,
                CommandStatus::DuplicateReplay,
                UseDisposition::Committed,
            )
            .await?;
            client.shutdown().await?;
        }
        Ok::<_, Box<dyn std::error::Error>>(intent)
    };
    let (resumed, intent) = join_two(serving, casting).await;
    let resumed = resumed?;
    let intent = intent?;
    if expected_refusal.is_some() {
        assert_debit(&harness.pool, false).await?;
        assert_eq!(
            tile_items(&harness.pool, &ground_target.spatial_position).await?,
            before
        );
        assert_eq!(
            appearance_started(&owner, &dependencies, "oteryn:item.tibia.i3446").await?,
            None
        );
        drop(owner);
        drop(authority);
        drop(seal);
        return Ok(());
    }
    assert_eq!(resumed.continuity.next_command_id, command.command_id + 1);
    assert_eq!(
        owner.states.command_ingress.resumable(&resumed),
        delivery != Delivery::LostAck
    );
    assert_debit(&harness.pool, true).await?;
    let committed_ground = tile_items(&harness.pool, &ground_target.spatial_position).await?;
    if delivery == Delivery::RemovalLimit {
        assert_eq!(committed_ground, expected_survivors);
    } else if let Some(corpse) = excluded_corpse {
        assert_eq!(committed_ground, [(corpse, 1)]);
    } else if rune == 3197 {
        assert!(
            committed_ground.is_empty(),
            "the 100-arrow stack is retired at commit"
        );
    } else {
        assert_eq!(committed_ground, before);
    }

    let retired: Vec<_> = before
        .iter()
        .filter(|stack| !committed_ground.contains(stack))
        .map(|(id, _)| id.as_str())
        .collect();
    assert_retired(&harness.pool, &retired).await?;

    let committed_at = owner.owner_now().get();
    // Crystal 201189f8, data/scripts/runes/chameleon.lua:4,19.
    let look = if delivery == Delivery::TopItem {
        "oteryn:item.tibia.i3447"
    } else {
        "oteryn:item.tibia.i3446"
    };
    let original_look = appearance_started(&owner, &dependencies, look).await?;
    if delivery == Delivery::LostAck {
        assert_eq!(original_look, None);
    } else if rune == 3178 {
        assert!(original_look.is_some());
    }

    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    let mut resumed = resumed;
    let retained_look = if delivery == Delivery::LostAck {
        use crate::gameplay_transport::connection::{ControlLossResult, ResumeAttempt};
        owner.states.test_owner_time.fetch_add(3_000_000, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            owner
                .lose_control(resumed, std::time::Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );
        let mut settled = resumed;
        owner
            .states
            .command_ingress
            .recover_trade_continuity(&mut settled)
            .ok_or("retained rune command continuity")?;
        assert!(
            owner.states.command_ingress.resumable(&settled),
            "control loss settles the original rune command"
        );
        let token = RecoverySource::token(71)?;
        let successor = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: crate::foundation::AuthenticatedTransportRefV1::decode(&[71; 16])
                    .map_err(debug)?,
                last_applied_server_sequence: resumed.continuity.server_sequence,
                supported_capabilities: resumed.continuity.selected_capabilities.as_slice(),
            })
            .await
            .map_err(|error| format!("resume after rune acknowledgement loss: {error:?}"))?;
        assert_eq!(
            successor.continuity.connection_generation,
            resumed.continuity.connection_generation + 1
        );
        assert_eq!(successor.continuity.next_command_id, command.command_id + 1);
        assert!(owner.states.command_ingress.resumable(&successor));
        resumed = successor;
        let started = appearance_started(&owner, &dependencies, look).await?;
        if rune == 3178 {
            assert_eq!(started, Some(committed_at));
        } else {
            assert_eq!(started, None);
        }
        let access = owner.refresh_spell_access(actor, session).await;
        assert!(
            owner
                .reconcile_pending_native_for_control_loss(actor, session, &access)
                .await
                .is_none()
        );
        assert_eq!(
            appearance_started(&owner, &dependencies, look).await?,
            started
        );
        started
    } else {
        original_look
    };

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    send_use(
        &mut client,
        resumed.continuity.connection_generation,
        command.command_id,
        &intent,
    )
    .await?;
    let serving = async {
        let end = serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS).await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(server);
    };
    let replaying = async {
        expect_reply(
            &mut client,
            command.command_id,
            CommandStatus::DuplicateReplay,
            UseDisposition::Committed,
        )
        .await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let ((), replayed) = join_two(serving, replaying).await;
    replayed?;
    assert_eq!(
        appearance_started(&owner, &dependencies, look).await?,
        retained_look
    );
    assert_debit(&harness.pool, true).await?;
    assert_eq!(
        tile_items(&harness.pool, &ground_target.spatial_position).await?,
        committed_ground
    );
    assert_retired(&harness.pool, &retired).await?;
    drop(owner);
    drop(authority);
    drop(seal);
    Ok(())
}

async fn tag_oldest_ground_stack(pool: &sqlx::PgPool, position: &[u8]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_native_map_item_receipts SET source_attributes=source_attributes || jsonb_build_object('4',42)
         WHERE item_instance_id=(SELECT item_instance_id FROM game_item_ground_locations
                                 WHERE spatial_position=$1 ORDER BY stack_ordinal LIMIT 1)"
    ).bind(position).execute(&mut *tx).await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn tag_unique_ground_stack(pool: &sqlx::PgPool, position: &[u8]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let changed = sqlx::query(
        "UPDATE game_native_map_item_receipts n
         SET source_attributes=n.source_attributes || jsonb_build_object('5',49152)
         FROM game_item_ground_locations g
         WHERE g.item_instance_id=n.item_instance_id AND g.spatial_position=$1",
    )
    .bind(position)
    .execute(&mut *tx)
    .await?;
    assert_eq!(changed.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn mint_claimed_corpse(
    pool: &sqlx::PgPool,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    target: &crate::durability::native_world_items::SpellGroundTarget,
    item_id: u32,
) -> TestResult<String> {
    use crate::durability::item_mint::{
        CORPSE_MATERIALIZATION_PURPOSE_KEY, ItemMintCause, ItemMintOutcome, ItemMintRequest,
        TypedDefinitionRef,
    };
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: format!("oteryn:item.tibia.i{item_id}"),
        revision_ref: "definition-r1".into(),
    };
    let cause = ItemMintCause::for_test(
        owner.world_id,
        owner.channel_id,
        crate::foundation::ScopeOwnershipGeneration::new(1).map_err(debug)?,
        item_id,
        1,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    );
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition,
                quantity: 1,
                ground: target.placement(id(if item_id == 4240 { 182 } else { 183 }).to_vec()),
                content_revision: target.content_revision.clone(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = candidate.fresh_death_lane_permit().await;
    let ItemMintOutcome::Committed(corpse) = owner
        .root
        .commit_corpse_mint(
            &permit,
            owner.character,
            owner.holder,
            &mut candidate,
            id(101),
        )
        .await
        .map_err(debug)?
    else {
        return Err("fixture corpse did not materialize".into());
    };
    let instance = sqlx::query_scalar(
        "SELECT item_instance_id::text FROM game_item_mint_receipts
         WHERE item_instance_id=encode($1,'hex')::uuid
           AND corpse_top_damage_character_id=encode($2,'hex')::uuid",
    )
    .bind(corpse.item_instance_id.as_slice())
    .bind(id(101).as_slice())
    .fetch_one(pool)
    .await?;
    Ok(instance)
}

async fn clone_ground_stacks(
    pool: &sqlx::PgPool,
    position: &[u8],
    delivery: Delivery,
) -> TestResult {
    // Crystal 201189f8, data/scripts/runes/desintegrate_rune.lua:3,13.
    // Use a full Oteryn tile. The two untagged clones are removable.
    // All other clones and the original stack are protected.
    let (key, count) = match delivery {
        Delivery::RemovalLimit => ("oteryn:item.tibia.i3446", GROUND_STACK_LIMIT - 1),
        Delivery::TopItem => ("oteryn:item.tibia.i3447", 1),
        _ => return Err("unexpected case for cloned ground stacks".into()),
    };
    let source: String = sqlx::query_scalar(
        "SELECT i.item_instance_id::text FROM game_item_instances i
         JOIN game_item_ground_locations g USING(item_instance_id)
         WHERE i.definition_production_key=$1
         ORDER BY (g.spatial_position=$2) DESC,g.stack_ordinal LIMIT 1",
    )
    .bind(key)
    .bind(position)
    .fetch_one(pool)
    .await?;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "CREATE TEMP TABLE c16d_stack_clones ON COMMIT DROP AS
         SELECT ordinal,game_character_uuid_v7() AS id
         FROM generate_series(1,$1::integer) AS ordinal",
    )
    .bind(i32::try_from(count)?)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_instances
         SELECT (jsonb_populate_record(NULL::game_item_instances, to_jsonb(i) ||
                 jsonb_build_object('item_instance_id',c.id,'minted_transaction_id',c.id))).*
         FROM game_item_instances i CROSS JOIN c16d_stack_clones c WHERE i.item_instance_id=$1::text::uuid"
    ).bind(&source).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_ground_locations
         SELECT (jsonb_populate_record(NULL::game_item_ground_locations, to_jsonb(g) ||
                 jsonb_build_object('item_instance_id',c.id,'spatial_position',$2::bytea,
                                    'stack_ordinal',(SELECT max(stack_ordinal) FROM game_item_ground_locations)+c.ordinal))).*
         FROM game_item_ground_locations g CROSS JOIN c16d_stack_clones c WHERE g.item_instance_id=$1::text::uuid"
    ).bind(&source).bind(position).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_native_map_item_receipts
         SELECT (jsonb_populate_record(NULL::game_native_map_item_receipts, to_jsonb(n) ||
                 jsonb_build_object('item_instance_id',c.id,'transaction_id',c.id,'event_id',c.id,
                   'placement_key','c16d:imported-stack:' || c.ordinal,'spatial_position',$3::bytea,
                   'source_attributes', CASE WHEN c.ordinal IN (1,$2) THEN n.source_attributes
                         ELSE n.source_attributes || jsonb_build_object('4',42) END))).*
         FROM game_native_map_item_receipts n CROSS JOIN c16d_stack_clones c WHERE n.item_instance_id=$1::text::uuid"
    ).bind(&source).bind(i32::try_from(count)?).bind(position).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_native_map_item_audit
         SELECT (jsonb_populate_record(NULL::game_native_map_item_audit, to_jsonb(a) ||
                 jsonb_build_object('item_instance_id',c.id,'transaction_id',c.id,'event_id',c.id))).*
         FROM game_native_map_item_audit a CROSS JOIN c16d_stack_clones c WHERE a.item_instance_id=$1::text::uuid"
    ).bind(&source).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn appearance_started(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    dependencies: &Dependencies,
    expected_item: &str,
) -> TestResult<Option<u64>> {
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let runtime = dependencies.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let conditions = states
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .owned_conditions();
    let Some(condition) = conditions
        .instances()
        .iter()
        .find(|condition| condition.definition().source_item_appearance().is_some())
    else {
        return Ok(None);
    };
    // Crystal 201189f8, data/scripts/runes/chameleon.lua:4,19.
    let started = condition.started_at();
    let end = started + 200_000_000;
    let Some(TemporaryDisplayedAppearance::Item(item)) =
        conditions.displayed_temporary_appearance_at(end - 1)
    else {
        return Err("item look missing before expiry".into());
    };
    assert_eq!(item.definition_key(), expected_item);
    assert_eq!(item.revision_ref(), "definition-r1");
    assert_eq!(conditions.displayed_temporary_appearance_at(end), None);
    Ok(Some(started))
}
async fn expect_reply(
    client: &mut DuplexStream,
    command: u64,
    status: CommandStatus,
    disposition: UseDisposition,
) -> TestResult {
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                (
                    result.command_id,
                    result.status,
                    decode_use_result(result.payload).map_err(debug)?
                ),
                (command, status, disposition)
            );
            return Ok(());
        }
    }
}

async fn tile_items(pool: &sqlx::PgPool, position: &[u8]) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.item_instance_id::text,i.quantity FROM game_item_ground_locations g
         JOIN game_item_instances i USING(item_instance_id)
         WHERE g.spatial_position=$1 AND i.lifecycle=1 ORDER BY i.item_instance_id",
    )
    .bind(position)
    .fetch_all(pool)
    .await?)
}

async fn assert_retired(pool: &sqlx::PgPool, retired: &[&str]) -> TestResult {
    for id in retired {
        let state: (i16, i64, String) = sqlx::query_as(
            "SELECT lifecycle,quantity,state_revision::text FROM game_item_instances
             WHERE item_instance_id=$1::text::uuid",
        )
        .bind(id)
        .fetch_one(pool)
        .await?;
        assert_eq!(
            state,
            (2, 0, "2".to_owned()),
            "whole stack retired exactly once"
        );
    }
    Ok(())
}

async fn assert_debit(pool: &sqlx::PgPool, committed: bool) -> TestResult {
    let current: (i64, String, i64) = sqlx::query_as(
        "SELECT quantity,state_revision::text,
           (SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($2,'hex')::uuid)
         FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid"
    ).bind(id(71).as_slice()).bind(id(50).as_slice()).fetch_one(pool).await?;
    assert_eq!(
        current,
        if committed {
            (2, "2".to_owned(), 1)
        } else {
            (3, "1".to_owned(), 0)
        }
    );
    Ok(())
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    command: u64,
    intent: &UseIntent,
) -> TestResult {
    let payload = encode_item_use_intent(intent).map_err(debug)?;
    let bytes = oteryn_protocol_oteryn::encode_client_command(
        generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: command,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    client.write_u32(u32::try_from(bytes.len())?).await?;
    client.write_all(&bytes).await?;
    Ok(())
}

async fn inventory_handle(client: &mut DuplexStream) -> TestResult<std::num::NonZeroU64> {
    let mut handle = None;
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    handle = decode_character_inventory(domain.payload)
                        .map_err(debug)?
                        .entries
                        .first()
                        .map(|e| e.handle);
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }

    handle.ok_or_else(|| "rune handle missing from initial snapshot".into())
}

async fn assert_no_ack(client: &mut DuplexStream) -> TestResult {
    loop {
        match read_frame(client).await {
            Ok(bytes) => {
                let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
                assert_ne!(envelope.message_type(), MessageType::CommandResult);
            }
            Err(error) => {
                assert_eq!(
                    error
                        .downcast_ref::<std::io::Error>()
                        .map(std::io::Error::kind),
                    Some(std::io::ErrorKind::UnexpectedEof)
                );
                return Ok(());
            }
        }
    }
}
