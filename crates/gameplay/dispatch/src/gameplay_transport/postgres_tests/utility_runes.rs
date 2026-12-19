//! PKG-P1/C16c: admitted USE must reach the durable companion owner.
// Global library text: docs/reference/spells/r21-local-candidate/bundles/rune-convince_creature_rune/spell.json:10
// Convince charges creature-dependent mana in addition to rune creation.
// docs/reference/spells/r21-local-candidate/bundles/rune-animate_dead_rune/spell.json:10
// Animate produces an owned undead from a body; :29 has no rune-use mana cost.
// Creation fees are separate: docs/reference/spells/r22-audit/tibiopedia/tibiopedia-spell-facts-2026-10-02.json:928
// (Convince) and :1988 (Animate). Source-qualified profiles retain the two-summon
// cap (both spell.json:75) and movable real-corpse rules (Animate spell.json:89).
use super::death_ml_loss_composed_fixtures::{
    current_fence, production_generation_with_pin, production_generation_with_source,
};
use super::fixture::{Harness, debug, id, join_two, run};
use super::item_look_fixtures::{large_stack, read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, DurableBuildState,
    convert_vocation,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelContentPin, CharacterLease, MessageType, MovementLocalPosition, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, RUNE_USE_OFFERED, SelectedCapabilities, test_command,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use crate::gameplay_transport::{AdmissionRetryBudget, SeamRooms, item_fence_of};
use crate::map::spell_tiles::tests::movement_arena;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_snapshot_chunk};
use tokio::io::AsyncWriteExt;

use crate::gameplay_transport::rune_use_bridge::test_faults::{Read, pause_after};

const CASTER: MovementLocalPosition = MovementLocalPosition {
    x: 100,
    y: 100,
    floor: 7,
};
const VICTIM: MovementLocalPosition = MovementLocalPosition {
    x: 101,
    y: 100,
    floor: 7,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    Convince,
    NotConvinceable,
    SummonLimit,
    Animate,
    AnimateInProtectionZone,
    AnimateRat,
    AnimateRatDragged,
    AnimateRatSuccessor,
    AnimateBlackSkull,
    NonCorpse,
    ReadRace(Read),
    LockedRows,
}

#[test]
fn utility_runes_convince_real_dispatch_assigns_master_and_charges_creature_mana() -> TestResult {
    scenario(Case::Convince)
}
#[test]
fn utility_runes_convince_real_dispatch_refuses_non_convinceable() -> TestResult {
    scenario(Case::NotConvinceable)
}
#[test]
fn utility_runes_convince_real_dispatch_refuses_summon_limit() -> TestResult {
    scenario(Case::SummonLimit)
}
#[test]
fn utility_runes_animate_real_dispatch_owns_skeleton_and_consumes_corpse() -> TestResult {
    scenario(Case::Animate)
}
#[test]
fn utility_runes_animate_real_dispatch_allows_protection_zone() -> TestResult {
    scenario(Case::AnimateInProtectionZone)
}
#[test]
fn utility_runes_animate_dead_rat_use_summons_skeleton_and_consumes_corpse() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(Case::AnimateRat)
}
#[test]
fn utility_runes_animate_dragged_rat_at_destination_consumes_that_corpse() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(Case::AnimateRatDragged)
}

#[test]
fn utility_runes_successor_animates_dragged_rat() -> TestResult {
    scenario(Case::AnimateRatSuccessor)
}

#[test]
fn utility_runes_animate_real_dispatch_refuses_non_corpse() -> TestResult {
    scenario(Case::NonCorpse)
}

#[test]
fn utility_runes_animate_real_dispatch_refuses_black_skull() -> TestResult {
    scenario(Case::AnimateBlackSkull)
}

#[test]
fn runtime_sql_animate_group_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Group))
}

#[test]
fn runtime_sql_animate_corpse_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Corpse))
}

#[test]
fn runtime_sql_animate_reconnect_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Reconnect))
}

#[test]
fn runtime_sql_animate_tile_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Tile))
}

#[test]
fn runtime_sql_animate_rune_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Rune))
}

#[test]
fn runtime_sql_expert_publication_state_change_is_retryable() -> TestResult {
    scenario(Case::ReadRace(Read::Expert))
}

#[test]
fn runtime_sql_locked_animate_items_allow_other_player_to_move() -> TestResult {
    scenario(Case::LockedRows)
}

fn scenario(case: Case) -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(if matches!(case, Case::ReadRace(_) | Case::LockedRows) {
            64 << 20
        } else {
            128 << 20
        })
        .spawn(move || {
            run(async move |admin| run_case(admin, case).await).map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "utility rune scenario panicked")?
        .map_err(Into::into)
}

async fn run_case(admin: String, case: Case) -> TestResult {
    let rat = matches!(
        case,
        Case::AnimateRat | Case::AnimateRatDragged | Case::AnimateRatSuccessor
    );
    let animate = matches!(
        case,
        Case::Animate
            | Case::AnimateInProtectionZone
            | Case::AnimateRat
            | Case::AnimateRatDragged
            | Case::AnimateRatSuccessor
            | Case::AnimateBlackSkull
            | Case::NonCorpse
            | Case::ReadRace(_)
            | Case::LockedRows
    );
    let committed = matches!(
        case,
        Case::Convince | Case::Animate | Case::AnimateInProtectionZone
    ) || rat;
    let harness = Harness::create_with_admission_seed(admin, "utility_runes", !rat, false).await?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let level = if rat { 27 } else { 50 };
    if rat {
        // The native cast reads both the durable progression and live spell state.
        let progression = native
            .progression()
            .ok_or("progression")?
            .policy_for("profile-1", "ruleset-1", "content-1")
            .map_err(debug)?;
        let xp = progression
            .thresholds
            .iter()
            .find(|row| row.level == level)
            .ok_or("Animate Dead level threshold")?
            .minimum_experience
            .get();
        sqlx::query(
            "INSERT INTO game_character_progression_state VALUES
             (encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)",
        )
        .bind(id(41).as_slice())
        .bind(i32::try_from(level)?)
        .bind(xp)
        .bind(&progression.context.simulation)
        .bind(&progression.context.evidence)
        .bind(&progression.context.declaration)
        .bind(&progression.policy_revision)
        .bind(&progression.reward_revision)
        .execute(&harness.pool)
        .await?;
    }
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let entry_room = pin.qualified_room();
    let map = if case == Case::AnimateInProtectionZone {
        let caster = (u16::try_from(CASTER.x)?, u16::try_from(CASTER.y)?);
        let corpse = (u16::try_from(VICTIM.x)?, u16::try_from(VICTIM.y)?);
        let map = movement_arena::world_with_protection_zones(&[caster, corpse]);
        for (x, y) in [caster, corpse] {
            assert!(
                map.base()
                    .tile(x, y, -i8::try_from(CASTER.floor)?)
                    .ok_or("protection zone fixture tile")?
                    .protection_zone()
            );
        }
        map
    } else {
        movement_arena::world()
    };
    let cells = map
        .movement_cells(entry_room.movement_cells())
        .map_err(debug)?;
    let room = entry_room
        .bundle_view(
            cells.clone(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: CASTER.x,
                y: CASTER.y,
                floor: CASTER.floor,
            },
        )
        .ok_or("bundle utility rune room")?;
    let start = CASTER;
    let target_position = VICTIM;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let dependencies = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        entry_room.clone(),
        native.spell_book().clone(),
        8,
    )?;
    let (mut actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let victim;
    let target_actor;
    let convince_mana;
    {
        let mut runtime = dependencies.runtime.lock().await;
        // Keep the selected creature ordinary across the Forge population tick.
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == "oteryn:creature.rat")
            .ok_or("target creature policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;

        if case == Case::NotConvinceable {
            policy = native
                .policies()
                .policies()
                .iter()
                .find(|p| p.definition_key == "oteryn:creature.dragon")
                .ok_or("non-convinceable Dragon")?
                .as_ref()
                .clone();
            policy.forge_difficulty = None;
            assert!(!policy.convinceable);
        }
        let target_key = policy.definition_key.clone();
        // Install both actual Skeleton variants from the live manifest.
        let skeletons = native
            .policies()
            .policies()
            .iter()
            .filter(|p| p.display_name.eq_ignore_ascii_case("Skeleton"));
        let mut policies = vec![policy];
        policies.extend(skeletons.map(|p| p.as_ref().clone()));
        assert_eq!(
            policies.len(),
            3,
            "both Skeleton variants must be installed"
        );
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                policies,
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(policies)
            .map_err(debug)?;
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
        runtime
            .realize_native_qualification_spawn(channel_pin, &target_key, target_position)
            .map_err(debug)?;
        let creature = runtime.visible_entities().creatures[0];
        target_actor = creature.actor;
        convince_mana = runtime
            .companion_snapshot(target_actor)
            .map_err(debug)?
            .state
            .policy
            .mana_cost
            .unwrap_or(0);
        if case == Case::SummonLimit {
            for x in [102, 103] {
                runtime
                    .create_companion(
                        actor,
                        session,
                        "oteryn:creature.rat",
                        MovementLocalPosition {
                            x,
                            y: 100,
                            floor: 7,
                        },
                        None,
                        None,
                        0,
                    )
                    .map_err(debug)?;
            }
        }
        victim = EntityRef {
            identity: creature.actor.placement_identity(),
            generation: creature.generation,
        };
    }
    let mut owner = dependencies.owner(&harness, &authority);
    owner.emit = |_, line| {
        eprintln!(
            "utility rune owner: {} {} {:?}",
            line.module, line.event, line.code
        )
    };
    owner.active_generation = Some(active);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        &[11, 30], crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
        1, "policy-1", BUNDLE_WORLD_OFFERED_CAPABILITIES).map_err(debug)?;
    owner.rooms = SeamRooms::new(None, Some(&room));
    owner.movement_cells = (&cells).into();
    let rune_target = if matches!(case, Case::AnimateRatDragged | Case::AnimateRatSuccessor) {
        MovementLocalPosition {
            y: CASTER.y + 1,
            ..CASTER
        }
    } else {
        VICTIM
    };
    let wire_victim = {
        let runtime = owner.runtime.lock().await;
        owner
            .wire_position_frame(&runtime)
            .and_then(|frame| frame.project(rune_target))
            .ok_or("project utility-rune victim")?
    };

    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    let formula = native.training_formula().ok_or("training formula")?;
    let druid = convert_vocation(formula, &DurableBuildState::default(), "druid").map_err(debug)?;
    assert!(matches!(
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
                formula
            )
            .await
            .map_err(debug)?,
        BuildCommitOutcome::Committed(_)
    ));
    let magic_level = if rat { 4 } else { 10 };
    let trained = DurableBuildState::new(druid.vocation(), (magic_level, 0), druid.skills())
        .map_err(debug)?;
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
    admitted.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(&[4, 6, 11, 15, 18, 22, 30, 91])
        .map_err(debug)?
        .selected();
    // Fixture data only. Admission, source policy, caster facts and payment below
    // are read by the real current owners, with all normal runtime fences.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let source_key = if animate {
        "oteryn:item.tibia.i3203"
    } else {
        "oteryn:item.tibia.i3177"
    };
    seed_main_backpack(&harness, &[(source_key, 3)]).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&harness.pool).await?;

    harness
        .root
        .initialize_familiar_group(
            &authority,
            &harness.node,
            current_fence(&owner, session).await?,
        )
        .await
        .map_err(debug)?;
    if animate {
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',1,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'utility-runes-fixture')")
            .bind(id(42).as_slice()).execute(&harness.pool).await?;
        if case == Case::AnimateBlackSkull {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,skull,skull_until) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,2,clock_timestamp()+interval '1 hour')")
                .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
    }
    if animate {
        // Free the tile used by the Convince fixture. Corpse custody is independently durable.
        let mut runtime = owner.runtime.lock().await;
        let before = runtime.read_actor_position(target_actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(
                before,
                MovementLocalPosition {
                    x: 102,
                    y: 100,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        let address =
            crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                &room, &runtime, VICTIM,
            )
            .map_err(debug)?;
        drop(runtime);
        seed_target(&harness, native, &address, case).await?;
        if matches!(case, Case::AnimateRatDragged | Case::AnimateRatSuccessor) {
            use crate::durability::item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest};
            use crate::foundation::{CommandId, CommandRef};
            use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("item lane")?;
            let fence = admitted.item_fence.ok_or("current item fence")?;
            let mut destination = rune_target.x.to_be_bytes().to_vec();
            destination.extend_from_slice(&rune_target.y.to_be_bytes());
            destination.extend_from_slice(&(-rune_target.floor).to_be_bytes());
            owner
                .root
                .commit_item_loop_move(
                    &permit,
                    owner.character,
                    owner.holder,
                    &fence,
                    CommandRef::new(session, CommandId::new(90_000).map_err(debug)?),
                    &NativeItemWeights(native),
                    LoopMoveRequest {
                        item: id(180),
                        count: None,
                        pickup_cell: Some(address.spatial_position),
                        destination: LoopDestination::Ground(LoopGround {
                            spatial_position: destination,
                            map_revision: crate::map::overlay::map_revision(map.base()),
                            content_revision: address.content_revision,
                            placement_context: address.placement_context,
                        }),
                    },
                )
                .await?
                .map_err(debug)?;
        }
    }
    if case == Case::AnimateRatSuccessor {
        let (successor, fence) =
            super::corpse_decay_fixtures::restart_rat_session(&mut owner, &harness, session)
                .await?;
        actor = successor;
        admitted.runtime_actor = Some(actor);
        admitted.item_fence = Some(fence);
        let mut runtime = owner.runtime.lock().await;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
    }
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
                        level,
                        max_mana: if rat { 642 } else { 2000 },
                        magic_level: u32::from(magic_level),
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
            .ok_or("present caster")?
            .enable_owned_training(&trained, formula)
            .map_err(debug)?;
    }

    let before = {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .vitals()
    };
    if rat {
        assert_eq!(before.mana, 642);
    }
    if matches!(case, Case::ReadRace(_) | Case::LockedRows) {
        Box::pin(runtime_sql_case(
            &harness,
            &owner,
            admitted,
            actor,
            wire_victim,
            before.mana,
            case,
        ))
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        return harness.cleanup().await;
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
        drop(server);
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "utility rune connection ended before client shutdown"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let casting = async {
        let mut source = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        source = decode_character_inventory(domain.payload)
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
        let intent = UseIntent {
            target: UseTarget::Item(source.ok_or("rune handle")?),
            use_with: if animate { None } else { Some(victim) },
            use_with_map_item: None,
            use_with_position: if animate {
                Some(SpellTargetPosition {
                    x: wire_victim.x,
                    y: wire_victim.y,
                    floor: wire_victim.floor,
                })
            } else {
                None
            },
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let frame = test_command(
            admitted.continuity.next_command_id,
            COMMAND_TYPE_USE_INTENT,
            &payload,
        );
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::CommandResult {
                continue;
            }
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            let disposition = decode_use_result(result.payload).map_err(debug)?;
            let expected = if committed {
                UseDisposition::Committed
            } else if animate {
                // Refusal diagnostics reject an Item whose collision origin is
                // unavailable; neither outcome may pay or allocate a summon.
                UseDisposition::Rejected
            } else {
                UseDisposition::TargetIllegal
            };
            assert_eq!(disposition, expected, "{case:?}");
            assert_eq!(
                result.status,
                if expected == UseDisposition::Rejected {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                }
            );
            break;
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(60), async {
        let (served, cast) = join_two(serving, casting).await;
        served?;
        cast
    })
    .await??;
    let runtime = owner.runtime.lock().await;
    let after = owner
        .states
        .spell_states
        .lock()
        .await
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .vitals();
    assert_eq!(
        after.mana,
        before.mana
            - if case == Case::Convince {
                convince_mana
            } else {
                0
            }
    );
    let owned = runtime
        .positioned_actor_census()
        .map_err(debug)?
        .iter()
        .filter(|(_, _, s)| s.is_none())
        .filter_map(|(a, _, _)| runtime.companion_snapshot(*a).ok())
        .filter(|s| {
            s.state
                .master
                .is_some_and(|m| m.actor == actor && m.session == session)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        owned.len(),
        if case == Case::SummonLimit {
            2
        } else {
            usize::from(committed)
        }
    );
    if committed {
        assert_eq!(
            owned[0].state.policy.definition_key,
            if animate {
                "oteryn:creature.skeleton"
            } else {
                "oteryn:creature.rat"
            }
        );
        if animate {
            assert_eq!(owned[0].state.policy.definition_revision, "definition-r1");
            assert_eq!(owned[0].state.policy.display_name, "Skeleton");
            if matches!(case, Case::AnimateRatDragged | Case::AnimateRatSuccessor) {
                assert_eq!(
                    runtime
                        .read_actor_position(owned[0].actor)
                        .map_err(debug)?
                        .position(),
                    rune_target
                );
            }
        } else {
            assert_eq!(owned[0].actor, target_actor);
        }
    }
    drop(runtime);
    let quantity: i64 = sqlx::query_scalar(
        "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(quantity, if committed { 2 } else { 3 });
    if animate {
        let live: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(180).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(live, i64::from(!committed));
        let body: (i16, i64) = sqlx::query_as("SELECT lifecycle,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(180).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(body, if committed { (2, 0) } else { (1, 1) });
    }
    if case == Case::AnimateRatSuccessor {
        let child: (i16, i64) = sqlx::query_as("SELECT lifecycle,quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(184).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(child, (2, 0));
    }
    if rat {
        let (chain, durations): (Vec<i32>, Vec<i64>) = sqlx::query_as(
            "SELECT game_summer_corpse_chain($1), game_source_corpse_durations_v1($1)",
        )
        .bind("oteryn:item.tibia.i5964")
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!(chain, [5964, 3994, 3995, 3996]);
        assert_eq!(durations, [10_000, 300_000, 300_000, 60_000]);
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn runtime_sql_case(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    target: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    original_mana: u32,
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, FightModes};
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
    use std::time::Duration;

    let deadline = Duration::from_millis(500);
    let session = admitted.game_session_id;
    let command_id = admitted.continuity.next_command_id;
    if case == Case::ReadRace(Read::Expert) {
        let pause = pause_after(Read::Expert);
        let modes = ExpertFightModes {
            expert: ExpertMode::RedFist,
            ..ExpertFightModes::default()
        };
        let publish = owner.expert_fight_modes(actor, session, command_id, modes);
        let interleave = async {
            pause.reached.notified().await;
            let changes = FightModes {
                secure: !modes.modes.secure,
                ..modes.modes
            };
            let changed =
                tokio::time::timeout(deadline, owner.set_fight_modes(actor, session, changes))
                    .await;
            pause.resume.notify_one();
            assert_eq!(
                changed.map_err(|_| "expert publication held the runtime during its read")?,
                AttackIntentDisposition::Ok
            );
            Ok::<_, Box<dyn std::error::Error>>(changes)
        };
        let (published, changes) =
            tokio::time::timeout(deadline * 3, join_two(publish, interleave)).await?;
        let changes = changes?;
        assert!(matches!(
            published,
            Err(crate::durability::DurabilityError::Unavailable)
        ));
        assert_eq!(
            owner
                .states
                .attack
                .lock()
                .await
                .expert_modes(actor, session),
            ExpertFightModes {
                modes: changes,
                ..ExpertFightModes::default()
            }
        );
        eprintln!("runtime_sql {case:?}: stale state refused");
        return Ok(());
    }
    let cast = || {
        Box::pin(owner.use_rune(
            actor,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: admitted.item_fence,
            },
            UseIntent {
                target: UseTarget::Item(std::num::NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: None,
                use_with_position: Some(SpellTargetPosition {
                    x: target.x,
                    y: target.y,
                    floor: target.floor,
                }),
            },
            Some(ItemKey::Instance(id(71))),
            true,
            true,
        ))
    };
    if let Case::ReadRace(read) = case {
        let pause = pause_after(read);
        let interleave = async {
            pause.reached.notified().await;
            let moved = tokio::time::timeout(deadline, async {
                let mut runtime = owner.runtime.lock().await;
                let before = runtime.read_actor_position(actor).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(
                        before,
                        MovementLocalPosition {
                            y: CASTER.y + 1,
                            ..CASTER
                        },
                    )
                    .map_err(debug)?;
                Ok::<_, Box<dyn std::error::Error>>(())
            })
            .await;
            pause.resume.notify_one();
            moved.map_err(|_| format!("{read:?} read retained the runtime guard"))?
        };
        let (result, moved) =
            tokio::time::timeout(deadline * 3, join_two(cast(), interleave)).await?;
        moved?;
        assert_eq!(
            result.map(|outcome| outcome.disposition),
            Some(UseDisposition::StaleState),
            "{read:?} stale state must be retryable"
        );
    } else {
        use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&harness.pool)
                .await?;
        use crate::world_party_runtime_postgres_cases::{
            FreshPlayerOwners, committed_fresh_player_owned,
        };
        let current = committed_fresh_player_owned(
            &FreshPlayerOwners {
                root: harness.root.clone(),
                node: harness.node.clone(),
                recovery: &harness.recovery,
            },
            60,
            63,
            112,
            now,
        )
        .await?;
        let mover_session = current.current_game_session_id();
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(current.commit().character_id().as_bytes().as_slice())
            .execute(&harness.pool)
            .await?;
        let mover = {
            let mut runtime = owner.runtime.lock().await;
            let reserved = runtime
                .reserve_fresh_session(mover_session)
                .map_err(debug)?;
            let mover = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime
                .bind_attacker_lease(mover, mover_session, current.current_character_lease())
                .map_err(debug)?;
            runtime
                .initialize_first_entry_position(mover)
                .map_err(debug)?;
            let before = runtime.read_actor_position(mover).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    before,
                    MovementLocalPosition {
                        y: CASTER.y + 1,
                        ..CASTER
                    },
                )
                .map_err(debug)?;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    mover,
                    mover_session,
                    crate::gameplay_transport::actor_spell::tests::FACTS,
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("initialize second player")?;
            mover
        };
        let mut blocker = harness.pool.begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        let locked: Vec<i32> = sqlx::query_scalar(
            "SELECT 1 FROM game_item_instances WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id FOR UPDATE"
        ).bind(id(71).as_slice()).bind(id(180).as_slice()).fetch_all(&mut *blocker).await?;
        assert_eq!(locked.len(), 2);
        let busy = pause_after(Read::ItemsBusy);
        let interleave = async {
            let waiting = async {
                loop {
                    if sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted AND $1 = ANY(pg_blocking_pids(pid)))")
                        .bind(blocker_pid).fetch_one(&harness.pool).await? {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            };
            tokio::time::timeout(Duration::from_secs(2), async {
                tokio::select! {
                    result = waiting => result,
                    () = busy.reached.notified() => Ok(()),
                }
            })
            .await??;
            let moved = async {
                let blocked = "locked Animate Dead item rows blocked another player's paced step";
                tokio::time::timeout(deadline, async {
                    drop(owner.runtime.lock().await);
                    let permit = owner
                        .spell_lane
                        .acquire()
                        .await
                        .map_err(|_| "unresolved spell lane")?;
                    drop(permit);
                    Ok::<_, &'static str>(())
                })
                .await
                .map_err(|_| blocked)??;
                let (step, _) = tokio::time::timeout(
                    Duration::from_secs(2),
                    Box::pin(owner.paced_step(mover, mover_session, StepDirection::East)),
                )
                .await
                .map_err(|_| blocked)?;
                assert_eq!(step.disposition, StepDisposition::Moved);
                Ok::<_, Box<dyn std::error::Error>>(())
            }
            .await;
            blocker.rollback().await?;
            busy.resume.notify_one();
            moved
        };
        let (result, moved) =
            tokio::time::timeout(Duration::from_secs(6), join_two(cast(), interleave)).await?;
        moved?;
        assert_eq!(
            result.ok_or("row contention disposition")?.disposition,
            UseDisposition::StaleState
        );
        assert_eq!(
            cast()
                .await
                .ok_or("cast after releasing items")?
                .disposition,
            UseDisposition::Committed
        );
        eprintln!("runtime_sql {case:?}: concurrent paced step completed");
        return Ok(());
    }

    let runtime = owner.runtime.lock().await;
    assert_eq!(
        owner
            .states
            .spell_states
            .lock()
            .await
            .get(&runtime, actor, session)
            .ok_or("caster")?
            .vitals()
            .mana,
        original_mana
    );
    assert!(
        !runtime
            .positioned_actor_census()
            .map_err(debug)?
            .iter()
            .any(|(candidate, _, _)| {
                runtime
                    .companion_snapshot(*candidate)
                    .is_ok_and(|c| c.state.master.is_some_and(|master| master.actor == actor))
            })
    );
    drop(runtime);
    let items: Vec<(i16, i64)> = sqlx::query_as(
        "SELECT lifecycle,quantity FROM game_item_instances WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id"
    ).bind(id(71).as_slice()).bind(id(180).as_slice()).fetch_all(&harness.pool).await?;
    assert_eq!(items, [(1, 3), (1, 1)]);
    eprintln!("runtime_sql {case:?}: stale state refused");
    Ok(())
}

async fn seed_target(
    h: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    target: &crate::durability::native_world_items::SpellGroundTarget,
    case: Case,
) -> TestResult {
    let rat = matches!(
        case,
        Case::AnimateRat | Case::AnimateRatDragged | Case::AnimateRatSuccessor
    );
    let creature_key = if rat {
        "oteryn:creature.rat"
    } else {
        "oteryn:creature.goldhanded_cultist"
    };
    let creature = native
        .creature_profiles()
        .records
        .iter()
        .find(|r| r.profile.target.key == creature_key)
        .ok_or("qualified corpse creature")?;
    let crate::content::ProjectV2AuthoringProfileData::Creature(profile) = &creature.profile.data
    else {
        return Err("creature profile".into());
    };
    let corpse_ref = profile
        .details
        .as_ref()
        .and_then(|d| d.corpse_item.as_ref())
        .ok_or("creature corpse")?;
    let item_key = if rat {
        assert_eq!(corpse_ref.key, "oteryn:item.tibia.i5964");
        // Place the first movable stage. Global only permits summoning once
        // the initial, immovable death appearance has decayed.
        "oteryn:item.tibia.i3994"
    } else {
        let policy = native
            .item_policy(&corpse_ref.key, &corpse_ref.revision)
            .ok_or("movable creature corpse policy")?;
        let qualified =
            crate::durability::native_world_items::QualifiedItemDefinition::from_native_policy(
                policy,
            )
            .map_err(debug)?;
        assert!(qualified.movable, "the actual creature corpse is movable");
        &corpse_ref.key
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$4,$5,1,1,encode($3,'hex')::uuid)")
        .bind(id(180).as_slice()).bind(id(42).as_slice()).bind(id(181).as_slice()).bind(item_key).bind(&corpse_ref.revision).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,$4,$5,$6,$7,$8,100)")
        .bind(id(180).as_slice()).bind(id(42).as_slice()).bind(id(43).as_slice()).bind(&target.spatial_position).bind(id(182).as_slice()).bind(&target.map_revision).bind(&target.content_revision).bind(&target.placement_context).execute(&mut *tx).await?;
    if case != Case::NonCorpse {
        sqlx::query("INSERT INTO game_item_mint_receipts(death_scope_kind,death_scope_key,death_world_id,death_channel_id,death_scope_ownership_generation,death_actor_local_id,death_actor_local_generation,loot_table_family,loot_table_production_key,loot_table_revision_ref,loot_purpose_key,draw_ordinal,intent_binding,transaction_id,event_id,item_instance_id,occurred_at,envelope_sha256,committed_at,corpse_top_damage_character_id,materialized_at) VALUES(1,game_item_death_scope_key(encode($1,'hex')::uuid,1::smallint,encode($2,'hex')::uuid,NULL),encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,10,1,'LootTable',$9,'r1','CORPSE_MATERIALIZATION',0,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,encode($6,'hex')::uuid,1,$7,1,encode($8,'hex')::uuid,CASE WHEN $10 THEN floor(extract(epoch FROM clock_timestamp())*1000)::bigint-10000 ELSE 1 END)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(vec![1_u8;33]).bind(id(181).as_slice()).bind(id(183).as_slice()).bind(id(180).as_slice()).bind(vec![1_u8;32]).bind(id(41).as_slice()).bind(creature_key).bind(rat).execute(&mut *tx).await?;
    }
    if matches!(case, Case::AnimateRatDragged | Case::AnimateRatSuccessor) {
        // The source fixture starts at the first completed Rat transform.
        sqlx::query(
            "INSERT INTO game_spell_field_temporal_schedules
            (item_instance_id, source_stage, source_transaction_id, source_ordinal, duration_millis,
             expires_at_unix_ms, definition_family, definition_production_key, definition_revision,
             target_family, target_production_key, target_revision, content_digest, blocks_movement,
             blocks_projectile, immovable_block_solid)
             SELECT item_instance_id, 1, transaction_id, 0, 10000, materialized_at + 10000,
                    'Item', 'oteryn:item.tibia.i5964', 'definition-r1', 'Item', 'oteryn:item.tibia.i3994',
                    'definition-r1', $2, false, false, false
             FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(id(180).as_slice()).bind(native.source_digest().as_slice()).execute(&mut *tx).await?;
    }
    if case == Case::AnimateRatSuccessor {
        // Exercise the SQL custody capture for contents before the root is consumed.
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3031','definition-r1',1,1,encode($3,'hex')::uuid)")
            .bind(id(184).as_slice()).bind(id(42).as_slice()).bind(id(185).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_corpse_container_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)")
            .bind(id(184).as_slice()).bind(id(42).as_slice()).bind(id(180).as_slice()).bind(id(185).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

// Reference parity: docs/reference/spells/utility-runes-2026-10-29.md:9 (200 s),
// :14 (movable items/PZ) and :17 (other players' houses). Global snapshots: docs/reference/spells/r22-audit/tibiopedia/mechanics-single-facts.json:864
// and :1124 explicitly leave duration/target exceptions unverified. Crystal 201189f8
// data/scripts/runes/chameleon.lua:4,19 supplies 200 s and movable-only targeting;
// desintegrate_rune.lua:13 supplies movable/tag/corpse exclusions. Global PZ evidence:
// https://tibia.fandom.com/wiki/Disintegrate_Rune (support rune; allowed in PZ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorldItemCase {
    Chameleon,
    Creature,
    Empty,
    Immovable,
    CreatureReceiptReadInterrupted,
    RopeHandle,
    Disintegrate,
    Pz,
    House,
}

#[test]
fn utility_runes_postgres_chameleon_item_outfit_lasts_200_seconds() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::Chameleon).await))
}
#[test]
fn utility_runes_postgres_chameleon_refuses_creature_on_movable_item_tile() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::Creature).await))
}
#[test]
fn creature_target_command_keeps_session() -> TestResult {
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::CreatureReceiptReadInterrupted).await))
}

#[test]
fn rope_handle_use_keeps_session() -> TestResult {
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::RopeHandle).await))
}

#[test]
fn boss_lever_use_keeps_session() -> TestResult {
    use oteryn_protocol_oteryn::boss_encounter as boss;

    large_stack(|| run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "boss_lever_interrupted", true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let dependencies = Dependencies::new()?;
        let owner = dependencies.owner(&harness, &authority);
        dependencies.initialize(&owner).await;
        owner.runtime.lock().await.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
        let mut admitted = dependencies.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(admitted.game_session_id).await?.0,
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES, &[boss::CAPABILITY_BOSS_ENCOUNTER_V1],
        ).ok_or("boss capability")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            wait_for_snapshot(&mut client).await?;
            send_command(&mut client, 1, boss::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
            assert_eq!(read_command(&mut client, 1).await?.0, CommandStatus::Accepted);

            let payload = boss::encode_boss_key("oteryn:boss.faceless_bane").map_err(debug)?;
            let blocker = lock_command_read(
                &harness, "LOCK TABLE game_boss_room_catalogue IN ACCESS EXCLUSIVE MODE",
            ).await?;
            send_command(&mut client, 2, boss::COMMAND_TYPE_BOSS_LEVER, &payload).await?;
            cancel_command_read(&harness, blocker, "%game_boss_room_catalogue%", 2).await?;
            let (status, payload) = read_command(&mut client, 2).await?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                boss::decode_boss_activity_reply(&payload),
                Ok(boss::BossActivityReply::Refused(boss::BossActivityRefusal::ContentUnavailable)),
            );
            send_command(&mut client, 3, boss::COMMAND_TYPE_BOSS_COOLDOWNS, &[]).await?;
            assert_eq!(read_command(&mut client, 3).await?.0, CommandStatus::Accepted);
            client.shutdown().await?;
            eprintln!("PG_EXECUTED Faceless Bane lever typed refusal and follow-up");
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(20), join_two(serving, driving),
        ).await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "{end:?}");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    }))
}

#[test]
fn addon_acquisition_keeps_session() -> TestResult {
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    const PIECES: [&str; 2] = ["oteryn:item.tibia.i16252", "oteryn:item.tibia.i16253"];

    large_stack(|| run(async |admin| {
        let harness = Harness::create_appearance(admin, "addon_receipt_interrupted").await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness.root.open_character_authority(&seal).await.map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item definitions")?;
        let references = PIECES.map(|key| index.definition_ref("Item", key, "definition-r1"));
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        let premium = SpellPremiumCoordinator::new(
            consumer, Some(clock), Some(activation), Some(harness.root.clone()),
        );
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.premium_coordinator = Some(&premium);
        let mut admitted = dependencies.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(
            FreshAdmissionStore::from_root(harness.root.clone()).current_session_at(admitted.game_session_id).await?.0,
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 15],
        ).ok_or("USE capabilities")?;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime.initialize_first_entry_position(dependencies.actor).map_err(debug)?;
            runtime.bind_attacker_lease(
                dependencies.actor, admitted.game_session_id,
                CharacterLease::new(crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?,
            ).map_err(debug)?;
        }
        dependencies.initialize(&owner).await;
        owner.admit_premium(id(40), admitted.game_session_id);
        assert!(owner.session_premium_gate(admitted.game_session_id).await.premium_current());
        seed_main_backpack(&harness, &[(PIECES[0], 1), (PIECES[1], 1)]).await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let driving = async {
            let mut handles = [None; 2];
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
                if envelope.message_type() != MessageType::SnapshotChunk {
                    continue;
                }
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = decode_character_inventory(domain.payload).map_err(debug)?;
                        for (handle, reference) in handles.iter_mut().zip(references) {
                            *handle = inventory.entries.iter()
                                .find(|entry| Some(entry.item_definition_ref) == reference)
                                .map(|entry| entry.handle);
                        }
                    }
                }
            }
            let base = oteryn_protocol_oteryn::world_object::encode_use_item_intent(handles[0].ok_or("base piece handle")?);
            send_use(&mut client, 1, &base).await?;
            assert_eq!(read_use(&mut client, 1).await?, UseDisposition::Committed);

            let addon = oteryn_protocol_oteryn::world_object::encode_use_item_intent(handles[1].ok_or("addon piece handle")?);
            let blocker = lock_command_read(
                &harness, "LOCK TABLE game_item_consume_transform_records IN ACCESS EXCLUSIVE MODE",
            ).await?;
            send_use(&mut client, 2, &addon).await?;
            cancel_command_read(&harness, blocker, "%FROM game_item_consume_transform_records WHERE game_session_id=%", 2).await?;
            assert_eq!(read_use(&mut client, 2).await?, UseDisposition::Committed);

            send_use(&mut client, 3, &addon).await?;
            assert_eq!(read_use(&mut client, 3).await?, UseDisposition::StaleState);
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid",
            ).bind(admitted.game_session_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(receipts, 2);
            let unlocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks WHERE unlock_key='oteryn:item-grant.outfit.514-516.addon1')",
            ).fetch_one(&harness.pool).await?;
            assert!(unlocked, "the Soil Guardian addon was acquired");
            client.shutdown().await?;
            eprintln!("PG_EXECUTED Soil Guardian addon committed and follow-up kept session");
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (end, result) = tokio::time::timeout(
            std::time::Duration::from_secs(20), join_two(serving, driving),
        ).await?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)), "{end:?}");
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    }))
}

async fn wait_for_snapshot(client: &mut tokio::io::DuplexStream) -> TestResult {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame).map_err(debug)?.message_type() == MessageType::SnapshotCommit {
            return Ok(());
        }
    }
}

#[test]
fn utility_runes_postgres_chameleon_refuses_empty_and_immovable_targets() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for case in [WorldItemCase::Empty, WorldItemCase::Immovable] {
                utility_case(admin.clone(), case).await?;
            }
            Ok(())
        })
    })
}
#[test]
fn utility_runes_postgres_disintegrate_removes_movable_items_and_allows_pz() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| {
        run(async |admin| {
            for case in [WorldItemCase::Disintegrate, WorldItemCase::Pz] {
                utility_case(admin.clone(), case).await?;
            }
            Ok(())
        })
    })
}
#[test]
fn utility_runes_postgres_disintegrate_refuses_house_target_without_payment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    large_stack(|| run(async |admin| utility_case(admin, WorldItemCase::House).await))
}

async fn utility_case(admin: String, case: WorldItemCase) -> TestResult {
    // Hang guard only, not a latency assertion. Each case compiles the full production
    // generation; #2802 grew the native item profiles from 2,372 to 3,517 records, and the
    // same 14 cases went from 540 s to 844 s on Molehill. Under PG partition 9 contention
    // three cases passed 120 s (job 125339719593) while every assertion still held.
    tokio::time::timeout(
        std::time::Duration::from_secs(240),
        utility_inner(admin, case),
    )
    .await?
}
async fn utility_inner(admin: String, case: WorldItemCase) -> TestResult {
    let rope_case = case == WorldItemCase::RopeHandle;
    let interrupted = case == WorldItemCase::CreatureReceiptReadInterrupted;
    let rune = if matches!(
        case,
        WorldItemCase::Disintegrate | WorldItemCase::Pz | WorldItemCase::House
    ) {
        3197
    } else {
        3178
    };
    let harness = Harness::create_with_admission_seed(admin, "utility_runes", true, false).await?;
    prepare_current_session(&harness).await?;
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
    let (controller, pin) = if case == WorldItemCase::House || rope_case {
        production_generation_with_pin(world, "content-1")?
    } else {
        production_generation_with_source(world, "content-1", Some(source))?
    };
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let entry_room = pin.qualified_room();
    let map = if case == WorldItemCase::House || rope_case {
        Some(target_bundle_world(world, native, !rope_case)?)
    } else {
        None
    };
    let cells = if let Some(map) = &map {
        map.movement_cells(entry_room.movement_cells())
            .map_err(debug)?
    } else {
        entry_room.movement_cells().clone()
    };
    let (start, target) = match case {
        WorldItemCase::House | WorldItemCase::RopeHandle => ((2, 0, 7), (3, 0, 7)),
        WorldItemCase::Empty => ((2, 11, -7), (3, 11, -7)),
        WorldItemCase::Pz => ((2, 0, -7), (1, 0, -7)),
        WorldItemCase::Immovable => ((2, 11, -7), (1, 11, -7)),
        _ => ((13, 11, -7), (12, 11, -7)),
    };
    let start = MovementLocalPosition {
        x: start.0,
        y: start.1,
        floor: start.2,
    };
    let target = SpellTargetPosition {
        x: target.0,
        y: target.1,
        floor: target.2,
    };
    let room = if let Some(map) = &map {
        entry_room
            .bundle_view(
                cells.clone(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("bundle room")?
    } else {
        entry_room.clone()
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
    let dependencies = Dependencies::with_content(
        channel_pin.clone(),
        entry_room.clone(),
        native.spell_book().clone(),
    )?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let creature_target = {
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
        if matches!(case, WorldItemCase::Creature | WorldItemCase::CreatureReceiptReadInterrupted | WorldItemCase::RopeHandle) {
            runtime
                .install_companion_policies(native.policies().clone())
                .map_err(debug)?;
            runtime
                .realize_native_qualification_spawn(
                    channel_pin,
                    "oteryn:creature.rat",
                    MovementLocalPosition {
                        x: target.x,
                        y: target.y,
                        floor: target.floor,
                    },
                )
                .map_err(debug)?;
            let rat = runtime.visible_entities().creatures[0];
            Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: rat.actor.placement_identity(),
                generation: rat.generation,
            })
        } else {
            None
        }
    };
    let mut owner = dependencies.owner(&harness, &authority);
    owner.active_generation = Some(active);
    owner.rooms = SeamRooms::new(Some(&room), Some(&room));
    owner.movement_cells = (&cells).into();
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

    if case == WorldItemCase::House {
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[11, 30],
            crate::foundation::RuntimeScopeRefV1::channel(world, dependencies.admitted.channel_id),
            1,
            "policy-1",
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
        )
        .map_err(debug)?;
    }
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
    if rope_case {
        seed_main_backpack(&harness, &[(&rune_key, 3), ("oteryn:item.tibia.i3003", 1)]).await?;
    } else {
        seed_main_backpack(&harness, &[(&rune_key, 3)]).await?;
    }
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
    admitted.continuity.selected_capabilities = if case == WorldItemCase::House {
        owner
            .required_capabilities
            .authenticate_support(&[4, 6, 11, 15, 18, 22, 30])
            .map_err(debug)?
            .selected()
    } else if rope_case {
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 11, 15, 18, 22])
            .ok_or("map handle and rune capabilities")?
    } else {
        SelectedCapabilities::select(RUNE_USE_OFFERED, &[4, 6, 15, 22])
            .ok_or("rune capabilities")?
    };
    if case != WorldItemCase::House && !rope_case {
        // A failed pass leaves readiness unset. Retry with the same placement identities
        // so a retired holder or an unacknowledged commit can be reconciled before USE.
        assert!(
            AdmissionRetryBudget::for_root(&session, &harness.root)
                .retry_until(async || owner.ensure_source_map_initialized().await)
                .await,
            "captured source map is ready before dispatch"
        );
    }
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
    if rope_case {
        let map = owner.bundle_map().ok_or("rope map")?;
        let position = crate::durability::map_item_mint_audit::map_item_spatial_position(
            target.x.try_into()?, target.y.try_into()?, (-target.floor).try_into()?,
        );
        let revision = crate::map::overlay::map_revision(map.overlay.base());
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
        sqlx::query("WITH moved AS (DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid RETURNING *) INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,native_room_placement_context,stack_ordinal) SELECT item_instance_id,world_id,encode($2,'hex')::uuid,1,$3,convert_to('OTERYN_ITEM_LOOP_DROP/v1:fixture','UTF8'),$4,$5,$6,nextval('game_item_ground_stack_ordinal_seq') FROM moved")
            .bind(id(72).as_slice()).bind(id(43).as_slice()).bind(position).bind(revision)
            .bind(&ground_target.content_revision).bind(&ground_target.placement_context).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if case == WorldItemCase::Disintegrate {
        let quantity:i64=sqlx::query_scalar("SELECT i.quantity FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE g.spatial_position=$1 AND i.definition_production_key='oteryn:item.tibia.i3446' AND i.lifecycle=1 LIMIT 1").bind(&ground_target.spatial_position).fetch_one(&harness.pool).await?;
        assert_eq!(
            quantity, 100,
            "captured target starts with 100 real movable arrows"
        );
    }
    let accepted = matches!(
        case,
        WorldItemCase::Chameleon | WorldItemCase::Disintegrate | WorldItemCase::Pz
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(
            &mut server,
            admitted,
            &owner,
            crate::gameplay_transport::connection::IDLE_LIVENESS,
        )
        .await;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let casting = async {
        use oteryn_protocol_oteryn::world_map::{
            MapDefinition, MapOrigin, STATE_DOMAIN_WORLD_MAP_VIEW, decode_world_map_snapshot,
        };
        let mut handle = None;
        let mut rope_handle = None;
        loop {
            let bytes = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                        handle = decode_character_inventory(domain.payload)
                            .map_err(debug)?
                            .entries
                            .first()
                            .map(|e| e.handle);
                    } else if rope_case && domain.domain_id == STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map = decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        let reference = native.item_index().and_then(|index| {
                            index.definition_ref("Item", "oteryn:item.tibia.i3003", "definition-r1")
                        }).ok_or("rope definition")?;
                        rope_handle = map.tiles.iter().find(|tile| tile.position == wire_target)
                            .and_then(|tile| tile.items.iter().find_map(|item| match item.origin {
                                MapOrigin::Handle(handle) if item.definition == MapDefinition::Item(reference) => Some(handle),
                                _ => None,
                            }));
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let handle = handle.ok_or("rune handle")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle),
            use_with: if rope_case { None } else { creature_target },
            use_with_map_item: if rope_case {
                Some(oteryn_protocol_oteryn::world_object::MapUseTarget::Item(rope_handle.ok_or("issued rope handle")?))
            } else {
                None
            },
            use_with_position: if creature_target.is_some() || rope_case {
                None
            } else {
                Some(SpellTargetPosition {
                    x: wire_target.x,
                    y: wire_target.y,
                    floor: wire_target.floor,
                })
            },
        })
        .map_err(debug)?;
        let mut command_id = admitted.continuity.next_command_id;
        if case == WorldItemCase::CreatureReceiptReadInterrupted {
            for _ in 1..5 {
                send_use(&mut client, command_id, &payload).await?;
                assert_eq!(read_use(&mut client, command_id).await?, UseDisposition::TargetIllegal);
                command_id += 1;
            }
        }
        if interrupted {
            send_use_with_cancelled_receipt(&harness, &mut client, command_id, &payload).await?;
        } else {
            send_use(&mut client, command_id, &payload).await?;
        }
        let reply = read_use(&mut client, command_id).await?;
        assert_eq!(
            reply,
            if rope_case {
                UseDisposition::NothingToUse
            } else if accepted {
                UseDisposition::Committed
            } else {
                UseDisposition::TargetIllegal
            },
            "{case:?}",
        );
        if interrupted || rope_case {
            let followup = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(handle),
                use_with: creature_target,
                use_with_map_item: None,
                use_with_position: None,
            }).map_err(debug)?;
            send_use(&mut client, command_id + 1, &followup).await?;
            assert_eq!(read_use(&mut client, command_id + 1).await?, UseDisposition::TargetIllegal);
            eprintln!("PG_EXECUTED {case:?} typed reply and follow-up");
        }
        let quantity:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            quantity,
            if accepted { 2 } else { 3 },
            "atomic rune debit {case:?}"
        );
        if case == WorldItemCase::Chameleon {
            use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
            let runtime = dependencies.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let conditions = states
                .get(&runtime, actor, session)
                .ok_or("caster")?
                .owned_conditions();
            let instance = conditions
                .instances()
                .iter()
                .find(|c| c.definition().source_item_appearance().is_some())
                .ok_or("real rune installs item outfit")?;
            let start = instance.started_at();
            assert_eq!(instance.remaining_duration_ms(start), Some(200_000));
            for at in [start, start + 199_999_999] {
                let Some(TemporaryDisplayedAppearance::Item(item)) =
                    conditions.displayed_temporary_appearance_at(at)
                else {
                    return Err("item outfit ended early".into());
                };
                assert_eq!(item.definition_key(), "oteryn:item.tibia.i3446");
                assert_eq!(item.revision_ref(), "definition-r1");
                assert_eq!(
                    item.artifact_digest(),
                    pin.identity().server_artifact_digest()
                );
            }
            assert_eq!(
                conditions.displayed_temporary_appearance_at(start + 200_000_000),
                None
            );
        }
        if case == WorldItemCase::Disintegrate {
            let left:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE g.spatial_position=$1 AND i.lifecycle=1").bind(&ground_target.spatial_position).fetch_one(&harness.pool).await?;
            assert_eq!(left, 0, "the movable stack removed durably");
            let removed:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i3446' AND lifecycle<>1").fetch_one(&harness.pool).await?;
            assert_eq!(
                removed, 1,
                "the real dispatch retired all 100 arrows in the target stack"
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (served, cast) = join_two(serving, casting).await;
    served?;
    cast?;
    if case == WorldItemCase::Chameleon {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(201))
            .ok_or("owner clock")?;
        let runtime = dependencies.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("caster after duration")?
                .owned_conditions()
                .displayed_temporary_appearance_at(owner.owner_now().get()),
            None
        );
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}
async fn send_use(client: &mut tokio::io::DuplexStream, id: u64, payload: &[u8]) -> TestResult {
    send_command(client, id, COMMAND_TYPE_USE_INTENT, payload).await
}

async fn send_command(
    client: &mut tokio::io::DuplexStream, id: u64, kind: u32, payload: &[u8],
) -> TestResult {
    let bytes = test_command(id, kind, payload);
    client.write_u32(u32::try_from(bytes.len())?).await?;
    client.write_all(&bytes).await?;
    Ok(())
}

async fn read_use(client: &mut tokio::io::DuplexStream, id: u64) -> TestResult<UseDisposition> {
    let (_, payload) = read_command(client, id).await?;
    decode_use_result(&payload).map_err(debug)
}

async fn read_command(
    client: &mut tokio::io::DuplexStream, id: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = read_frame(client).await?;
        let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}

async fn send_use_with_cancelled_receipt(
    harness: &Harness,
    client: &mut tokio::io::DuplexStream,
    id: u64,
    payload: &[u8],
) -> TestResult {
    let blocker = lock_command_read(
        harness, "LOCK TABLE game_quest_world_tool_reads IN ACCESS EXCLUSIVE MODE",
    ).await?;
    send_use(client, id, payload).await?;
    cancel_command_read(harness, blocker, "%bound_tool_proofs%", id).await
}

async fn lock_command_read(
    harness: &Harness, lock: &'static str,
) -> TestResult<(sqlx::Transaction<'static, sqlx::Postgres>, i32)> {
    let mut blocker = harness.pool.begin().await?;
    let blocker_pid = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker).await?;
    sqlx::query(lock).execute(&mut *blocker).await?;
    Ok((blocker, blocker_pid))
}

async fn cancel_command_read(
    harness: &Harness,
    (blocker, blocker_pid): (sqlx::Transaction<'static, sqlx::Postgres>, i32),
    query_pattern: &str,
    id: u64,
) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        let (pid, started) = loop {
            let statement: Option<(i32, String)> = sqlx::query_as(
                "SELECT pid, query_start::text FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)) AND query LIKE $2",
            ).bind(blocker_pid).bind(query_pattern).fetch_optional(&harness.pool).await?;
            if let Some(statement) = statement {
                break statement;
            }
        };
        let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
            .bind(pid).fetch_one(&harness.pool).await?;
        assert!(cancelled, "cancel the known blocked receipt read");
        while sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE pid=$2 AND query_start::text=$3 AND $1=ANY(pg_blocking_pids(pid)))",
        ).bind(blocker_pid).bind(pid).bind(&started).fetch_one(&harness.pool).await? {}
        Ok::<_, sqlx::Error>(())
    }).await??;
    blocker.rollback().await?;
    eprintln!("PG_EXECUTED PostgreSQL cancelled {query_pattern} read for command {id}");
    Ok(())
}

fn target_bundle_world(
    world: crate::foundation::WorldId,
    native: &crate::content::native_gameplay::NativeGameplayState,
    is_house: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    let reference = |key: &str| {
        native
            .item_index()?
            .definition_ref("Item", key, "definition-r1")
    };
    let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
        (
            "oteryn:item.tibia.i2854",
            reference("oteryn:item.tibia.i2854")
                .ok_or("backpack")?
                .get()
                - 1,
        ),
        (
            "oteryn:item.tibia.i3607",
            reference("oteryn:item.tibia.i3607").ok_or("food")?.get() - 1,
        ),
    );
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    // Combat reads require the same source-qualified ground as the field-rune fixtures.
    bundle.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    bundle.manifest.palette[0]
        .terrain
        .as_mut()
        .ok_or("ground")?
        .ground_speed = Some(150);
    if is_house {
        let mut house = bundle.sectors[0]
            .tiles
            .iter()
            .find(|t| t.x == 7)
            .ok_or("item tile")?
            .clone();
        let sign_palette = u32::try_from(bundle.manifest.palette.len())?;
        bundle
            .manifest
            .palette
            .push(oteryn_world_bundle::bundle::PaletteEntry {
                family: oteryn_world_bundle::bundle::Family::Item,
                key: "oteryn:item.tibia.i2012".into(),
                id: reference("oteryn:item.tibia.i2012").ok_or("sign")?.get() - 1,
                terrain: None,
            });
        house.items.truncate(1);
        house.items.push(oteryn_world_bundle::sector::Item {
            palette: sign_palette,
            depth: 0,
            attrs: Default::default(),
        });
        house.x = 3;
        house.house = 1;
        house.flags = 1;
        bundle.sectors[0].tiles.retain(|t| t.x != 3);
        bundle.sectors[0].tiles.push(house);
        bundle.sectors[0].tiles.sort_by_key(|t| (t.y, t.x));
    }
    let bytes = oteryn_world_bundle_compiler::bundle::write(
        &bundle.manifest,
        &bundle.sectors,
        &bundle.spawns,
    )?;
    pins.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(&bytes,&crate::map::boot::BootPins {
        bundle:pins,map_revision:crate::map::overlay::map_revision(&base),start:crate::map::overlay::TilePos{x:2,y:0,floor:-7},
    },world,crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,|key| {
        let profile=native.item_policy(key,"definition-r1")?.record();
        Some(crate::map::facts::ItemDefinition{
            reference:reference(key)?,solid:profile.attributes.blocks_movement,
            blocks_projectile:profile.attributes.blocks_projectile.unwrap_or(true),
            pickupable:matches!(&profile.semantics.physical,crate::content::ReferenceItemField::Known(p) if p.pickupable==crate::content::ReferenceItemField::Known(true)),door:false,
        })
    }).map_err(debug)
}
