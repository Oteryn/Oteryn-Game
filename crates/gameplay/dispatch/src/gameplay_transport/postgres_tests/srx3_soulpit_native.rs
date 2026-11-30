//! Source-qualified native USE crosses the real activity barrier and starts real actors.
use super::srx3_native_source_cast_fixtures::{NativeOwnerClock, drain_ready_monster_melee_at};
#[path = "srx3_soulpit_native/capture.rs"]
mod capture;
#[path = "srx3_soulpit_native/early_exit.rs"]
mod early_exit;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::character_gameplay_fence::test_pause::{Pause, READ_PAUSE, Read};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    decode_use_intent_target, encode_item_use_intent,
};

const BOSS_CELL: MovementLocalPosition = MovementLocalPosition {
    x: 32376,
    y: 31144,
    floor: 8,
};

#[derive(Clone, Copy)]
enum BossTileOccupant {
    Player,
    OrdinaryMonster,
}

#[test]
fn srx3_soulpit_native_use_scope_barrier_and_spawn_postgres() -> TestResult {
    native_soulpit_scenario(false, false, false)
}

#[test]
fn srx3_soulpit_occupied_boss_cell_still_spawns_and_awards_xp_postgres() -> TestResult {
    run_native_soulpit_scenario(false, false, false, false, Some(BossTileOccupant::Player), None)
}

#[test]
fn srx3_soulpit_ordinary_monster_boss_collision_awards_xp_postgres() -> TestResult {
    run_native_soulpit_scenario(false, false, false, false, Some(BossTileOccupant::OrdinaryMonster), None)
}

#[test]
fn srx3_soulpit_committed_entry_pending_physical_transfer_never_becomes_leave_postgres()
-> TestResult {
    native_soulpit_scenario(true, false, false)
}

#[test]
fn srx3_soulpit_living_native_grace_avatar_remains_in_encounter_postgres() -> TestResult {
    native_soulpit_scenario(false, true, false)
}

#[test]
fn srx3_soulpit_native_early_exit_retires_private_encounter_postgres() -> TestResult {
    native_soulpit_scenario(false, false, true)
}

#[test]
fn srx3_soulpit_native_entry_delivers_source_teleport_effect_postgres() -> TestResult {
    run_native_soulpit_scenario(false, false, false, true, None, None)
}

fn native_soulpit_scenario(
    fault_after_commit: bool,
    retained_grace: bool,
    early_exit: bool,
) -> TestResult {
    run_native_soulpit_scenario(fault_after_commit, retained_grace, early_exit, false, None, None)
}

#[derive(Clone, Copy)]
enum G36Case {
    Entry,
    Dismount,
    Interleave(Read, bool, bool),
    Constraint,
    FailedRead,
}

fn g36_soulpit_scenario(case: G36Case) -> TestResult {
    run_native_soulpit_scenario(false, false, false, false, None, Some(case))
}

#[test]
fn g36_soulpit_first_wire_command_enters_instance_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Entry)
}

#[test]
fn g36_soulpit_wire_dismount_uses_activity_custody_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Dismount)
}

#[test]
fn g36_soulpit_mount_rechecks_control_after_appearance_read_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::Mount, false, false))
}

#[test]
fn g36_soulpit_appearance_rechecks_control_after_read_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::Appearance, false, false))
}

#[test]
fn g36_soulpit_appearance_rechecks_control_after_reread_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::AppearanceReread, false, false))
}

#[test]
fn g36_soulpit_expert_observation_rechecks_control_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::Expert, false, false))
}

#[test]
fn g36_soulpit_expert_command_rechecks_control_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::Expert, true, false))
}

#[test]
fn g36_soulpit_appearance_publisher_releases_runtime_on_spell_state_contention_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::AppearanceReread, false, true))
}

#[test]
fn g36_soulpit_expert_publisher_rechecks_control_after_attack_contention_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Interleave(Read::ExpertCommand, true, true))
}

#[test]
fn g36_soulpit_constraint_refusal_keeps_connection_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::Constraint)
}

#[test]
fn g36_soulpit_failed_read_is_retryable_postgres() -> TestResult {
    g36_soulpit_scenario(G36Case::FailedRead)
}

async fn g36_seed_expert_policy(
    h: &Harness,
    scope: crate::foundation::RuntimeScopeRefV1,
) -> TestResult {
    let store = crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(h.root.clone());
    use crate::foundation::admission_authority_publication::{AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1};
    let guard = store.load(&[AdmissionAuthorityGuardKeyV1::Runtime(scope)]).await?
        .into_iter().next().flatten().ok_or("scope guard")?;
    let AdmissionAuthorityGuardStateV1::Runtime { world_policy_revision, .. } = guard.state else {
        return Err("scope guard must name the policy".into());
    };
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2) ON CONFLICT DO NOTHING")
        .bind(scope.world_id().as_bytes().as_slice()).bind(&world_policy_revision).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'g36-expert-fixture') ON CONFLICT DO NOTHING")
        .bind(scope.world_id().as_bytes().as_slice()).bind(&world_policy_revision).execute(&h.pool).await?;
    Ok(())
}

async fn g36_interleave_read(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    point: Read,
    setting_modes: bool,
    hold_publisher: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
    let actor = admitted.runtime_actor.ok_or("activity actor")?;
    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    if matches!(point, Read::Expert | Read::ExpertCommand) {
        let scope = admitted.item_fence.ok_or("scope fence")?.runtime_scope;
        g36_seed_expert_policy(h, scope).await?;
    }
    let pause = std::sync::Arc::new(Pause::default());
    let reading = READ_PAUSE.scope((point, pause.clone()), async {
        let accepted = match point {
            Read::Mount => owner.mount(actor, UseCommand { game_session_id: session,
                command_id: admitted.continuity.next_command_id, item_fence: admitted.item_fence }, false).await == Some(true),
            Read::Appearance | Read::AppearanceReread => owner.appearance_observation_projected_result(
                actor, session, false, vec![oteryn_protocol_oteryn::appearance::EntityRef {
                    identity: actor.placement_identity(), generation: actor.actor_local_generation(),
                }],
            ).await.is_ok(),
            Read::Expert if setting_modes => owner.expert_fight_modes(
                actor, session, generation, oteryn_protocol_oteryn::pvp_expert::ExpertFightModes::default(),
            ).await.is_ok_and(|disposition| disposition == AttackIntentDisposition::Ok),
            Read::Expert => owner.observe_expert_modes(actor, session, generation).await.is_some(),
            Read::ExpertCommand => {
                use oteryn_protocol_oteryn::pvp_expert::{COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT, ExpertFightModes, encode_expert_fight_modes};
                assert!(admitted.continuity.selected_capabilities.command_selected(COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT));
                let command = admitted.continuity.next_command_id;
                let (status, payload, _, _) = super::guild_wire_fixtures::exchange_capture(
                    owner, &mut admitted, command, COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
                    |_| Ok(encode_expert_fight_modes(&ExpertFightModes::default())), false, &mut Vec::new(),
                ).await?;
                let disposition = oteryn_protocol_oteryn::attack::decode_attack_intent_result(&payload).map_err(debug)?;
                assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Rejected);
                disposition == AttackIntentDisposition::Ok
            }
            Read::AppearanceCapture | Read::AppearancePublication | Read::Companion | Read::CompanionReread => false,
        };
        Ok::<_, Box<dyn std::error::Error>>(accepted)
    });
    let mut reading = std::pin::pin!(reading);
    let accepted = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::select! {
            accepted = reading.as_mut() => {
                return Err(format!("{point:?} finished before its read barrier (result={accepted:?})").into());
            }
            () = pause.reached.notified() => {}
        }
        if hold_publisher {
            let spell_states = if point == Read::AppearanceReread {
                Some(owner.states.spell_states.lock().await)
            } else {
                None
            };
            let attack = if point == Read::ExpertCommand {
                Some(owner.states.attack.lock().await)
            } else {
                None
            };
            pause.resume.notify_one();
            let result = std::future::poll_fn(|cx| {
                std::task::Poll::Ready(std::future::Future::poll(reading.as_mut(), cx))
            }).await;
            {
                let mut runtime = owner.runtime.try_lock().map_err(|_| "publisher held the runtime while waiting for state")?;
                runtime.record_control_loss(actor, session, crate::foundation::ControlLossMark {
                    epoch: 1,
                    grace_deadline: i64::MAX,
                }).map_err(debug)?;
            }
            drop(attack);
            drop(spell_states);
            match result {
                std::task::Poll::Ready(accepted) => accepted,
                std::task::Poll::Pending => reading.await,
            }
        } else {
        {
            let mut runtime = owner.runtime.try_lock().map_err(|_| "SQL held the activity runtime")?;
            runtime.record_control_loss(actor, session, crate::foundation::ControlLossMark {
                epoch: 1,
                grace_deadline: i64::MAX,
            }).map_err(debug)?;
        }
        pause.resume.notify_one();
        reading.await
        }
    }).await??;
    assert!(!accepted, "{point:?} must re-prove player control before publishing");
    Ok(())
}

async fn g36_refusal_then_next_command(
    h: &super::fixture::Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    payload: &[u8],
    case: G36Case,
) -> TestResult {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, decode_use_result};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, decode_command_result,
        decode_wire_envelope, encode_client_command_for_session,
    };

    // Refuse the real placement INSERT. The source must be restored after the SQL rollback.
    if matches!(case, G36Case::Constraint) {
        sqlx::query("ALTER TABLE game_activity_runtime_placements ADD CONSTRAINT fixture_g36_refuse_entry CHECK (destination_y <> 31151)")
            .execute(&h.pool).await?;
    }
    let (mut server, mut client) = tokio::io::duplex(16_384);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async move {
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&raw).map_err(super::fixture::debug)?;
            if frame.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let mut blocked_read = if matches!(case, G36Case::FailedRead) {
            let mut tx = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_content_activations IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *tx).await?;
            Some(tx)
        } else {
            None
        };
        let mut replies = Vec::new();
        for command_id in 1..=2 {
            let command = encode_client_command_for_session(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_USE_INTENT,
                    payload,
                },
                admitted.game_session_id.as_bytes(),
            )
            .map_err(super::fixture::debug)?;
            write_frame(&mut client, &command).await?;
            loop {
                let raw = read_frame(&mut client).await.map_err(|error| {
                    format!("command {command_id} ended before its reply: {error}")
                })?;
                let frame = decode_wire_envelope(&raw).map_err(super::fixture::debug)?;
                if frame.message_type() == MessageType::CommandResult {
                    let result =
                        decode_command_result(frame.payload()).map_err(super::fixture::debug)?;
                    assert_eq!(result.command_id, command_id);
                    let expected_status = if command_id == 1 && matches!(case, G36Case::Constraint) {
                        CommandStatus::Rejected
                    } else {
                        CommandStatus::Accepted
                    };
                    assert_eq!(result.status, expected_status);
                    replies.push(decode_use_result(result.payload).map_err(debug)?);
                    break;
                }
            }
            if command_id == 1 {
                let counts: (i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_activity_handoff_groups), (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)"
                ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(counts, (0, 1), "refusal leaves the source Core and no group");
                if let Some(tx) = blocked_read.take() {
                    tx.rollback().await?;
                    h.root.await_ready().await?;
                } else {
                    sqlx::query("ALTER TABLE game_activity_runtime_placements DROP CONSTRAINT fixture_g36_refuse_entry")
                        .execute(&h.pool).await?;
                }
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(replies)
    };
    let (_, replies) = tokio::time::timeout(
        std::time::Duration::from_secs(25),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    let expected = match case {
        G36Case::Constraint => UseDisposition::Rejected,
        G36Case::FailedRead => UseDisposition::Retryable,
        G36Case::Entry | G36Case::Dismount | G36Case::Interleave(..) =>
            return Err("expected a refusal scenario".into()),
    };
    assert_eq!(replies?, [expected, UseDisposition::Committed]);
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_activity_handoff_groups WHERE state=2), (SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid)"
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(counts, (1, 0));
    Ok(())
}

fn run_native_soulpit_scenario(
    fault_after_commit: bool,
    retained_grace: bool,
    early_exit: bool,
    entry_cue_only: bool,
    occupy_before_final_wave: Option<BossTileOccupant>,
    g36: Option<G36Case>,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("srx3-soulpit-native", move || {
        run(async |admin| {
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
            let active = controller.active().ok_or("active")?;
            let native = active.native_gameplay().ok_or("native")?;
            let source = active
                .qualify_activity_source_room(
                    pin.qualified_room(),
                    PinnedActivitySourceRoom::Soulpit,
                )
                .map_err(debug)?;
            let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
                &source,
                PinnedActivitySourceRoom::Soulpit,
                active,
                world,
                channel,
            )
            .map_err(|_| "Soulpit exact source Bundle")?;
            assert_eq!(
                room.pinned_activity_source_room(),
                Some(PinnedActivitySourceRoom::Soulpit)
            );
            // Use the same sealed template and canonical handoff owner as serving.rs.
            // The source room remains actual pinned geometry; no private runtime is fabricated.
            let soulpit_template = controller
                .qualify_soulpit_activity_template(
                    &room,
                    native
                        .training_formula()
                        .ok_or("active Character interpretation")?
                        .content_revision(),
                )
                .map_err(debug)?;
            // Issue all ready/session proofs after native catalogue parsing.
            let needs_appearance = matches!(g36, Some(G36Case::Dismount | G36Case::Interleave(
                Read::Mount | Read::Appearance | Read::AppearanceReread, _, _,
            )));
            // Appearance requires a sex-bearing Character creation receipt.
            let h = if needs_appearance {
                Harness::create_quest_reward(admin, "srx3_soulpit_native", true).await?
            } else {
                Harness::create_with_admission_seed(admin, "srx3_soulpit_native", false, false).await?
            };
            let result: TestResult = async {
            super::reset();
            let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            let account:String=sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            evidence
                .evidence
                .refresh_account(&h.root, &h.node, &account)
                .await
                .map_err(debug)?;
            super::activity_runtime_fixtures::allocate_ready_instance(&h, 88).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
            let (core_key, core_count) = if g36.is_some() {
                ("oteryn:item.tibia.i47381", 1)
            } else {
                ("oteryn:item.tibia.i47398", 2)
            };
            super::item_look_fixtures::seed_main_backpack(&h, &[(core_key, core_count)]).await?;
            let content = ChannelContentPin::from_activation(
                world,
                active.activation_sequence(),
                active.identity().server_artifact_digest(),
                active.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (32375, 31158, 8),
            );
            let deps = Dependencies::with_content_and_capacity(
                content,
                room.clone(),
                crate::spell::cast::v1_spell_book().map_err(debug)?,
                32,
            )?;
            {
                let mut runtime = deps.runtime.lock().await;
                runtime
                    .install_companion_policies(native.policies().clone())
                    .map_err(debug)?;
            }
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.evidence = &evidence.evidence;
            owner.active_generation = Some(active);
            owner.activity_runtimes.register_soulpit_template(&soulpit_template)
                .map_err(|_| "register canonical Soulpit activity template")?;
            owner.proficiency_catalogue = crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue::embedded();
            assert!(
                owner
                    .proficiency_catalogue
                    .as_ref()
                    .and_then(|catalogue| catalogue.empty_track("oteryn:item.tibia.i3264"))
                    .is_some(),
                "actual promoted sword catalogue"
            );
            owner.movement_cells = room.movement_cells().into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
            {
                let runtime = owner.runtime.lock().await;
                let offers = crate::gameplay_transport::world_required_capabilities::with_native_map_presentation_offer(
                    owner.offered_capabilities(),Some(active),Some(&room),runtime.content_pin());
                let offers = if matches!(g36, Some(G36Case::Dismount)) {
                    static MOTION_OFFERS: std::sync::OnceLock<Vec<crate::gameplay_transport::capabilities::OfferedCapability>> = std::sync::OnceLock::new();
                    MOTION_OFFERS.get_or_init(|| {
                        crate::gameplay_transport::appearance_change::offer::offered(offers, owner.appearance_available())
                    }).as_slice()
                } else {
                    offers
                };
                owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                    &[11,18,30],runtime.binding().runtime_scope(),runtime.binding().scope_generation().get(),"policy-1",offers)
                    .map_err(debug)?;
            }
            owner
                .states
                .boss_activity_handoff
                .install(std::sync::Arc::new(
                    crate::gameplay_transport::soulpit::SharedSoulpitOwner,
                ))
                .map_err(|_| "install shared Soulpit owner")?;
            let current =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(deps.admitted.game_session_id)
                    .await?
                    .0;
            let mut admitted = deps.admitted;
            admitted.controller.as_mut().ok_or("controller")?.transport =
                current.current_transport().ok_or("current transport")?;
            admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            if matches!(g36, Some(G36Case::Interleave(Read::ExpertCommand, _, _))) {
                g36_seed_expert_policy(
                    &h, admitted.item_fence.ok_or("source scope fence")?.runtime_scope,
                ).await?;
            }
            // This native scene exercises inventory, combat, map, presentation,
            // Source surfaces/icons and their dependencies. Unrelated feature
            // providers are not installed by this focused fixture.
            let mut supported = vec![4,6,7,10,11,12,15,17,18,23,30,92,117,370,371,385];
            if matches!(g36, Some(G36Case::Interleave(Read::ExpertCommand, _, _))) {
                supported.push(oteryn_protocol_oteryn::pvp_expert::CAPABILITY_PVP_EXPERT_V1);
                supported.sort_unstable();
            }
            if matches!(g36, Some(G36Case::Dismount)) {
                supported.extend([13, 25, oteryn_protocol_oteryn::actor_motion::CAPABILITY_ACTOR_MOTION_V1]);
                supported.sort_unstable();
            }
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
                    .await.ok_or("native selection")?;
            assert_eq!(
                owner.required_capabilities.authenticate_resume_support(
                    &supported,admitted.continuity.selected_capabilities,
                ).map_err(debug)?.selected(),
                admitted.continuity.selected_capabilities,
                "the actual BOOT descriptor preserves the source native selection",
            );
            super::arena_match_fixtures::fixture::equip_weapon(&h, "oteryn:item.tibia.i3264").await?;
            super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 1999)
                .await?;
            let effects = owner
                .read_admission_effects(admitted.game_session_id)
                .await
                .map_err(|_| "native equipped weapon facts")?;
            {
                let runtime = owner.runtime.lock().await;
                owner
                    .install_admission_suppressions(
                        &runtime,
                        admitted.runtime_actor.ok_or("source player")?,
                        admitted.game_session_id,
                        effects,
                    )
                    .await
                    .ok_or("publish actual native equipped weapon")?;
            }
            owner
                .activity_runtimes
                .register_source_room(PinnedActivitySourceRoom::Soulpit, &room)
                .map_err(|_| "retain Soulpit room")?;
            let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                room.movement_cells().index()
            else {
                return Err("native Bundle missing".into());
            };
            let mut placement = index.map().overlay.base().digest().to_vec();
            placement.extend_from_slice(
                &oteryn_world_bundle::bundle::placement_key(-8, 32375, 31157, 3)
                    .ok_or("source obelisk placement")?
                    .to_be_bytes(),
            );
            let reference = native
                .item_index()
                .and_then(|i| i.definition_ref("Item", core_key, "definition-r1"))
                .ok_or("native Soul Core reference")?;
            let intent = UseIntent {
                target: UseTarget::ItemByDefinition(reference),
                use_with: None,
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                    placement,
                    expected_revision: 0,
                })),
            };
            let encoded = encode_item_use_intent(&intent).map_err(debug)?;
            let decoded = decode_use_intent_target(
                admitted.continuity.selected_capabilities.as_slice(),
                &encoded,
            )
            .map_err(debug)?;
            let core_inventory = h.root.read_item_use_inventory(&authority, &h.node,
                admitted.item_fence.ok_or("current Core inventory fence")?).await.map_err(debug)?;
            let interpretation = native.training_formula().ok_or("actual active Character interpretation")?.content_revision();
            assert_eq!(core_inventory.content_revision,interpretation,
                "native entry must use the active interpretation already held by the current Character");
            assert_ne!(active.identity().content_revision(),interpretation,
                "this regression fixture keeps artifact and Character revision namespaces distinct");
            eprintln!("SRX3_SOULPIT PREFLIGHT stage=interpretation active={interpretation} artifact={}",active.identity().content_revision());
            let actual_core = core_inventory.backpack.as_ref().into_iter().flat_map(|bag| &bag.entries)
                .find(|entry| entry.item.definition.production_key == core_key)
                .ok_or("actual fenced Core stack")?;
            eprintln!("SRX3_SOULPIT PREFLIGHT stage=core_inventory definition={} quantity={} instance={:02x?}",
                actual_core.item.definition.production_key, actual_core.item.quantity, actual_core.item.item_instance_id);
            assert!(admitted.continuity.selected_capabilities.contains(
                oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1),
                "the existing activity registry requires selected capability117");
            assert!(owner.activity_runtimes.connection(admitted.game_session_id).is_some(),
                "the actual source activity connection was remembered");
            // A direct composed fixture has no node ready-maintenance loop.
            // Refresh current evidence after all class/equipment preparation.
            h.root.request_ready();
            assert!(h.root.maintain_ready_once().await.map_err(debug)?);
            evidence.evidence.refresh_account(&h.root,&h.node,&account).await.map_err(debug)?;
            let preflight = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id).await?.0;
            let runtime = owner.runtime.lock().await;
            let current_at = runtime.read_actor_position(deps.actor).map_err(debug)?.position();
            let control = runtime.player_control_facts(deps.actor,admitted.game_session_id).map_err(debug)?;
            eprintln!("SRX3_SOULPIT PREFLIGHT stage=before_native_use duration={:?} session_state={:?} connection_generation={} character_lease={} position={current_at:?} control_loss={} fence_matches={}",
                started.elapsed(),preflight.session_state(),preflight.current_connection_generation().get(),
                preflight.current_character_lease().generation(),control.control_loss.is_some(),
                crate::gameplay_transport::item_fence_of(preflight)==admitted.item_fence);
            let states = owner.states.spell_states.lock().await;
            let facts = states.get(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("actual Source PlayerSpellState")?.character_facts();
            eprintln!("SRX3_SOULPIT PREFLIGHT stage=actual_player_state level={} vocation={:?} health={}",
                facts.level, facts.vocation, states.get(&runtime,deps.actor,admitted.game_session_id).ok_or("Source vitals")?.vitals().health);
            drop(states);
            drop(runtime);
            let source_admission = admitted;
            let mut entry_frames = Vec::new();
            let mut actual_entry_command = Vec::new();
            let mut entry_scope = None;
            if fault_after_commit {
                crate::gameplay_transport::native_activity::srx3_faults::stop_after_soulpit_commit_once();
            }
            h.root.await_ready().await?;
            if let Some(case @ (G36Case::Constraint | G36Case::FailedRead)) = g36 {
                return g36_refusal_then_next_command(&h, &owner, admitted, &encoded, case).await;
            }
            let result = if fault_after_commit { owner
                .dispatch_soulpit_items(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: admitted.item_fence,
                    },
                    &decoded,
                    None,
                    None,
                )
                .await } else {
                let build_payload = |frames: &[Vec<u8>]| {
                    if g36.is_some() {
                        Ok(encoded.clone())
                    } else {
                        capture::core_use_payload(frames, &intent, reference.get(),
                            source_admission.continuity.selected_capabilities.contains(oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1))
                    }
                };
                let (status, payload, scope, actual_command) = if entry_cue_only {
                    // Canary47df soulpit fight:75 -> libs/functions/lever.lua165-175:
                    // the actual destination player receives CONST_ME_TELEPORT (11).
                    super::guild_wire_fixtures::exchange_capture_switch_effect(&owner,&mut admitted,1,
                        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                        build_payload,11,&mut entry_frames).await?
                } else {
                    let capture = super::guild_wire_fixtures::exchange_capture(&owner,&mut admitted,1,
                        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
                        build_payload,true,&mut entry_frames);
                    if g36.is_some() || early_exit || retained_grace {
                        capture.await?
                    } else {
                        // Select a wave plan whose ordinary draws leave the boss cell free.
                        crate::gameplay_transport::soulpit::SOULPIT_TEST_HANDOFF_ID
                            .scope(id(199), capture)
                            .await?
                    }
                };
                actual_entry_command = actual_command;
                assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
                entry_scope = scope;
                let disposition = oteryn_protocol_oteryn::world_object::decode_use_result(&payload).map_err(debug)?;
                Ok(Some(crate::gameplay_transport::connection::UseOutcome {
                    disposition, ..crate::gameplay_transport::connection::UseOutcome::rejected()
                }))
            };
            if fault_after_commit {
                assert!(
                    result.is_err(),
                    "the simulated native transfer stopped after durable commit: {result:?}"
                );
                let registered = owner
                    .activity_runtimes
                    .activity_owners()
                    .map_err(|_| "actual pending owner")?
                    .into_iter()
                    .find(|owner| {
                        owner
                            .template
                            .as_ref()
                            .is_some_and(|template| template.key == crate::content::soulpit_activity::SOULPIT_TEMPLATE_KEY)
                    })
                    .ok_or("retained physical Soulpit owner")?;
                let generation =
                    crate::foundation::ScopeOwnershipGeneration::new(registered.generation)
                        .map_err(debug)?;
                let bound = h
                    .root
                    .read_soulpit_scope_binding(&authority, &h.node, registered.scope, generation)
                    .await?
                    .ok_or("actually committed Soulpit handoff")?;
                let step = owner
                    .drive_one_soulpit(&registered, owner.owner_now().get(), false)
                    .await;
                assert!(matches!(step,Err(crate::gameplay_transport::soulpit::runtime::SoulpitRuntimeError::AdapterUnavailable)),
                    "unmaterialized ACTIVE successor is pending transfer, never a departure: {step:?}");
                let stored = h
                    .root
                    .read_soulpit_encounter(
                        &authority,
                        &h.node,
                        bound.handoff_id,
                        registered.scope,
                        generation,
                    )
                    .await?
                    .ok_or("retained unmodified fight")?;
                assert_eq!(
                    stored.revision, 0,
                    "physical uncertainty cannot commit Leave"
                );
                assert_eq!(stored.encounter.snapshot().surviving_slots, vec![0]);
                let now = owner.owner_now().get();
                let due = tokio::time::timeout(std::time::Duration::from_secs(5),
                    owner.drive_shared_soulpits(now,false)).await
                    .map_err(|_| "pending native transfer must yield so lifecycle repair and other Instances can run")?
                    .map_err(|_| "pending native transfer schedules a retry instead of stopping the owner")?
                    .ok_or("pending native transfer keeps an owner retry deadline")?;
                assert!(due > now,"uncertain entry schedules a later bounded owner retry");
                let retry = owner
                    .dispatch_soulpit_items(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: 1,
                            item_fence: admitted.item_fence,
                        },
                        &decoded,
                        None,
                        None,
                    )
                    .await
                    .map_err(|_| "repair actual pending entry")?
                    .ok_or("repaired pending native USE")?;
                assert_eq!(retry.disposition, UseDisposition::Committed);
                let quantity:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(quantity, 1, "repair never debits the core again");
                return Ok(());
            }
            let result = result
                .map_err(|_| "native Soulpit USE")?
                .ok_or("Soulpit USE owner")?;
            assert_eq!(result.disposition, UseDisposition::Committed);
            let barrier = entry_scope.ok_or("actual continuous native scope barrier")?;
            if g36.is_some() {
                assert_eq!(barrier.source_session, *source_admission.game_session_id.as_bytes());
                assert!(matches!(barrier.scope, oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }));
                let cells: (i32, i32, i16, i32, i32, i16) = sqlx::query_as(
                    "SELECT destination_x,destination_y,destination_floor,exit_x,exit_y,exit_floor FROM game_activity_runtime_placements"
                ).fetch_one(&h.pool).await?;
                assert_eq!(cells, (32373, 31151, 8, 32373, 31158, 8));
                let core: (i64, i16, bool) = sqlx::query_as("SELECT quantity, lifecycle, EXISTS(SELECT 1 FROM game_item_container_entries e WHERE e.item_instance_id=i.item_instance_id) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
                assert_eq!(core, (0, 2, false));
                if matches!(g36, Some(G36Case::Dismount | G36Case::Interleave(..))) {
                    let fence = admitted.item_fence.ok_or("destination fence")?;
                    let registered = owner.activity_runtimes
                        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
                        .ok_or("native Instance")?;
                    let destination = owner.runtime_view(&registered);
                    if let Some(G36Case::Interleave(point, setting_modes, hold_publisher)) = g36 {
                        g36_interleave_read(&h, &destination, admitted, point, setting_modes, hold_publisher).await?;
                    } else {
                        use oteryn_protocol_oteryn::actor_motion::{COMMAND_TYPE_MOUNT, encode_mount};
                        assert!(admitted.continuity.selected_capabilities.command_selected(COMMAND_TYPE_MOUNT));
                        let command = admitted.continuity.next_command_id;
                        let (status, _, _, _) = super::guild_wire_fixtures::exchange_capture(
                            &destination, &mut admitted, command, COMMAND_TYPE_MOUNT,
                            |_| Ok(encode_mount(false)), false, &mut Vec::new(),
                        ).await?;
                        assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
                    }
                }
                return Ok(());
            }
            assert!(matches!(
                barrier.scope,
                oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }
            ));
            assert_eq!(barrier.source_session, *source_admission.game_session_id.as_bytes());
            assert_ne!(
                barrier.session, barrier.source_session,
                "the destination command stream binds its fresh GameSession identity"
            );
            assert_eq!(
                barrier.connection_generation,
                admitted.continuity.connection_generation
            );
            let destination = admitted;
            let fence = destination.item_fence.ok_or("destination fence")?;
            let registered = owner
                .activity_runtimes
                .get(fence.runtime_scope, fence.scope_ownership_generation.get())
                .ok_or("native Instance")?;
            let destination_view = owner.runtime_view(&registered);
            if retained_grace {
                let actor = destination.runtime_actor.ok_or("grace actor")?;
                let controller = destination.controller.ok_or("grace controller")?;
                assert_eq!(
                    destination_view
                        .commit_control_loss(destination.game_session_id, actor, controller,)
                        .await,
                    crate::gameplay_transport::connection::ControlLossResult::Recorded
                );
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    h.root.clone(),
                )
                .current_session_at(destination.game_session_id)
                .await
                .map_err(debug)?
                .0;
                assert_eq!(
                    current.session_state(),
                    crate::foundation::GameSessionState::Reconnectable
                );
                {
                    let runtime = registered.runtime.lock().await;
                    let states = registered.states.spell_states.lock().await;
                    assert!(
                        runtime
                            .player_control_facts(actor, destination.game_session_id)
                            .map_err(debug)?
                            .control_loss
                            .is_some()
                    );
                    assert!(
                        states
                            .get(&runtime, actor, destination.game_session_id)
                            .ok_or("retained grace avatar spell state")?
                            .vitals()
                            .health
                            > 0
                    );
                    assert_eq!(
                        runtime
                            .read_actor_position(actor)
                            .map_err(debug)?
                            .position(),
                        MovementLocalPosition {
                            x: 32373,
                            y: 31151,
                            floor: 8
                        }
                    );
                    assert!(crate::durability::admission_journal::party_target_binding::observe_current_party_actor_for_source_read(
                        &runtime, actor, destination.game_session_id,
                    ).is_none(), "a visible grace avatar acquires no active input observation");
                    let visible = crate::durability::admission_journal::party_target_binding::observe_current_visible_actor_for_source_read(
                        &runtime, actor, destination.game_session_id,
                    ).ok_or("actual living grace avatar remains visible for Source reads")?;
                    assert!(visible.matches(&runtime), "readonly observation binds the actual current physical owner");
                }
                owner
                    .drive_one_soulpit(&registered, owner.owner_now().get(), false)
                    .await
                    .map_err(|error| {
                        format!(
                            "living retained grace avatar is not a Source zone leave: {error:?}"
                        )
                    })?;
                let bound = h
                    .root
                    .read_soulpit_scope_binding(
                        &authority,
                        &h.node,
                        fence.runtime_scope,
                        fence.scope_ownership_generation,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or("retained Source grace encounter")?;
                let stored = h
                    .root
                    .read_soulpit_encounter(
                        &authority,
                        &h.node,
                        bound.handoff_id,
                        fence.runtime_scope,
                        fence.scope_ownership_generation,
                    )
                    .await
                    .map_err(debug)?
                    .ok_or("current Source grace checkpoint")?;
                assert!(
                    !stored.encounter.snapshot().phase.is_terminal(),
                    "transport loss cannot abandon a living retained zone avatar"
                );
                assert_eq!(stored.encounter.snapshot().surviving_slots, vec![0]);
                return Ok(());
            }
            for required in [6, 23, 371, 385] {
                assert!(source_admission.continuity.selected_capabilities.as_slice().contains(&required),
                    "actual native source proof selects capability{required}");
            }
            let mut native_capture = capture::NativeCapture {
                source: source_admission, entry_command: actual_entry_command, entry_frames,
                stages: Vec::new(), before_return: None, return_frames: Vec::new(), returned: None,
            };
            if entry_cue_only {
                let mut destination_cue = false;
                for raw in &native_capture.entry_frames {
                    let frame = oteryn_protocol_oteryn::decode_wire_envelope(raw).map_err(debug)?;
                    if frame.message_type() != oteryn_protocol_oteryn::MessageType::StateDelta { continue; }
                    let delta = oteryn_protocol_oteryn::decode_state_delta(frame.payload()).map_err(debug)?;
                    if delta.domain_id != oteryn_protocol_oteryn::presentation::STATE_DOMAIN_WORLD_PRESENTATION { continue; }
                    assert_eq!(delta.delta_type,oteryn_protocol_oteryn::native_map_cues::DELTA_TYPE_NATIVE_MAP_PRESENTATION_V1);
                    destination_cue |= oteryn_protocol_oteryn::native_map_cues::decode_native_map_presentation_batch(delta.payload)
                        .map_err(debug)?.iter().any(|event| matches!(event.kind,
                            oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect { position, effect_id:11, .. }
                            if position == oteryn_protocol_oteryn::world_spatial::ActorPosition{x:32373,y:31151,floor:8}));
                }
                assert!(destination_cue, "the real entry teleport cue uses the destination Instance's native frame");
                eprintln!("SRX3_SOULPIT NATIVE_ENTRY_CUE_COMPLETED duration={:?}", started.elapsed());
                return Ok(());
            }
            if early_exit {
                return early_exit::scenario(&h,&mut owner,&native_capture,destination,registered).await;
            }
            let own = destination_view
                .observe(destination.runtime_actor.ok_or("destination actor")?)
                .await
                .ok_or("domain1 own actor")?;
            assert_eq!(
                own.actor_position,
                oteryn_protocol_oteryn::world_spatial::ActorPosition {
                    x: 32373,
                    y: 31151,
                    floor: 8
                }
            );
            let mut map_view = crate::gameplay_transport::world_map::SessionMapView::default();
            let mut items =
                crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
                    .with_map_view();
            let update = destination_view
                .observe_world_map(
                    destination.runtime_actor.ok_or("destination actor")?,
                    &mut map_view,
                    &mut items,
                )
                .await
                .ok_or("domain17 observation")?
                .map_err(debug)?
                .ok_or("domain17 first snapshot")?;
            let crate::gameplay_transport::world_map::MapUpdate::Snapshot(snapshot) = update else {
                return Err("expected destination map snapshot".into());
            };
            let window =
                oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
                    .map_err(debug)?;
            assert_eq!(
                window.header.origin, own.actor_position,
                "native map and own actor must use the exact same floor/frame"
            );
            let active_obelisk = native
                .item_index()
                .ok_or("native Item index")?
                .definition_ref("Item", "oteryn:item.tibia.i47379", "definition-r1")
                .ok_or("pinned active Soulpit obelisk")?;
            let obelisk = window
                .tiles
                .iter()
                .find(|tile| {
                    (tile.position.x, tile.position.y, tile.position.floor) == (32375, 31157, 8)
                })
                .ok_or("native Instance obelisk tile")?;
            assert!(
                obelisk.items.iter().any(|item| item.definition
                    == oteryn_protocol_oteryn::world_map::MapDefinition::Item(active_obelisk)),
                "the active fight transforms only its independently owned Instance obelisk"
            );
            let channel_map = owner.bundle_map().ok_or("actual source Channel map")?;
            let channel_glyph = crate::map::view::compose_tile(
                &channel_map.overlay,&channel_map.facts,
                crate::map::overlay::TilePos {x:32375,y:31157,floor:-8},
            ).map_err(debug)?.ok_or("actual source Channel obelisk")?;
            assert!(channel_glyph.entries.iter().any(|entry|entry.facts.appearance_id==47367)
                && channel_glyph.entries.iter().all(|entry|entry.facts.appearance_id!=47379),
                "an active private fight leaves the real Channel obelisk available to another party");
            let runtime = registered.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(destination.runtime_actor.ok_or("destination actor")?)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: 32373,
                    y: 31151,
                    floor: 8
                }
            );
            drop(runtime);
            h.root.await_ready().await?;
            owner
                .drive_shared_soulpits(owner.owner_now().get(), false)
                .await
                .map_err(|_| "prepare actual Source wave before its deadline")?;
            let mut preparation = owner.runtime_view(&registered);
            leave_blocked_creation_cell(&mut preparation, destination, 1).await?;
            owner.clock_origin = preparation.clock_origin;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_micros(4_000_001))
                .ok_or("advance actual native owner clock")?;
            owner
                .drive_shared_soulpits(owner.owner_now().get(), false)
                .await
                .map_err(|_| "source four-second wave")?;
            let runtime = registered.runtime.lock().await;
            let creatures = runtime
                .positioned_actor_census()
                .map_err(debug)?
                .into_iter()
                .filter(|(_, _, session)| session.is_none())
                .count();
            assert!(
                creatures >= 1,
                "a retained real Source spawn cell is deterministically unoccupied"
            );
            assert!(
                creatures <= 7,
                "each of the seven source attempts can place at most one monster"
            );
            drop(runtime);
            let entities = destination_view
                .observe_channel_entities(destination.runtime_actor.ok_or("destination actor")?)
                .await
                .ok_or("native visible entities")?;
            assert!(
                !entities.entities.is_empty(),
                "the native player is visible"
            );
            assert!(
                entities
                    .entities
                    .iter()
                    .all(|entity| entity.position.floor == 8),
                "players, creatures and corpses share Global floor 8"
            );
            let bound = h
                .root
                .read_soulpit_scope_binding(
                    &authority,
                    &h.node,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                )
                .await
                .map_err(debug)?
                .ok_or("current source fight")?;
            let stored = h
                .root
                .read_soulpit_encounter(
                    &authority,
                    &h.node,
                    bound.handoff_id,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                )
                .await
                .map_err(debug)?
                .ok_or("acknowledged source wave")?;
            assert_eq!(
                stored.encounter.snapshot().monsters_alive,
                creatures,
                "the acknowledged seven-attempt receipt describes the exact native population"
            );
            assert_eq!(
                stored.encounter.snapshot().phase,
                oteryn_gameplay_domain::domain::soulpit::EncounterPhase::Fighting
            );
            eprintln!("SRX3_SOULPIT native source wave actual_actors={creatures} attempts=7");
            let mut player = destination;
            let actor = player.runtime_actor.ok_or("actual Instance player")?;
            let mut instance = owner.runtime_view(&registered);
            let mut native_bites = 0;
            let mut completed_return = None;
            for wave in 1..=4 {
                let checkpoint = h.root.read_soulpit_encounter(
                    &authority,&h.node,bound.handoff_id,fence.runtime_scope,fence.scope_ownership_generation,
                ).await?.ok_or("actual current wave receipt")?;
                let saved = serde_json::to_value(checkpoint.encounter.checkpoint())?;
                let receipt: [Option<u64>;oteryn_gameplay_domain::domain::soulpit::MONSTERS_PER_WAVE] =
                    serde_json::from_value(saved["spawned_waves"][wave.to_string()].clone())?;
                if let Some(occupant) = occupy_before_final_wave.filter(|_| wave == 4) {
                    let mut runtime = registered.runtime.lock().await;
                    let player_tile = runtime.read_actor_position(actor).map_err(debug)?.position();
                    let census = runtime.positioned_actor_census().map_err(debug)?;
                    let monster_tile = |id| census.iter().find(|(target, _, _)| {
                        runtime.soulpit_variant(*target)
                            .is_some_and(|tag| tag.monster_id == id && !tag.is_summon)
                    }).map(|(_, position, _)| position.position());
                    let ordinary_tile = monster_tile(22);
                    let boss = monster_tile(28).ok_or("durable wave-4 boss has a physical actor")?;
                    match occupant {
                        BossTileOccupant::Player => assert_eq!(player_tile, BOSS_CELL),
                        BossTileOccupant::OrdinaryMonster => {
                            assert_ne!(player_tile, BOSS_CELL);
                            assert_eq!(receipt[0], Some(22));
                            assert_eq!(ordinary_tile, Some(BOSS_CELL));
                            let (carrier, continuity, _) = runtime.soulpit_kernel_parts().map_err(debug)?;
                            let plan = carrier.soulpit_wave_plan(continuity, bound.handoff_id, wave)
                                .map_err(debug)?.ok_or("retained wave 4 plan")?;
                            assert_eq!((plan.positions[0], plan.positions[6]), (Some(BOSS_CELL), Some(BOSS_CELL)));
                        }
                    }
                    assert_eq!(
                        receipt[6], Some(28),
                        "wave 4 must retain the boss when its source cell is occupied"
                    );
                    assert_eq!(boss.floor, BOSS_CELL.floor);
                    assert_eq!(
                        boss.x.abs_diff(BOSS_CELL.x).max(boss.y.abs_diff(BOSS_CELL.y)),
                        1,
                        "the boss must land on a neighbour of its occupied source cell"
                    );
                }
                let stacks = oteryn_gameplay_domain::domain::soulpit::wave_stacks(wave).map_err(debug)?;
                let mut expected_counts = std::collections::BTreeMap::from([(1_u8,0_usize),(5,0),(15,0),(40,0)]);
                for (id,stack) in receipt.into_iter().zip(stacks) {
                    if let Some(id) = id {
                        *expected_counts.get_mut(&(stack as u8)).ok_or("source receipt stack")? += 1;
                        let monster = checkpoint.encounter.monster(id).ok_or("live actual receipt monster")?;
                        assert_eq!(monster.stack,stack);
                        assert!(!monster.is_summon);
                    }
                }
                let (targets,observer_target) = {
                    let runtime = registered.runtime.lock().await;
                    let targets = runtime
                        .positioned_actor_census()
                        .map_err(debug)?
                        .into_iter()
                        .filter_map(|(target, _, session)| {
                            (session.is_none()
                                && runtime
                                    .soulpit_variant(target)
                                    .is_some_and(|tag| tag.wave == wave && !tag.is_summon)
                                && runtime.contains_live_creature(target))
                            .then_some(target)
                        })
                        .collect::<Vec<_>>();
                    let mut actual_counts = std::collections::BTreeMap::from([(1_u8,0_usize),(5,0),(15,0),(40,0)]);
                    let mut observer = None;
                    for target in &targets {
                        let tag = runtime.soulpit_variant(*target).ok_or("actual visible-wave tag")?;
                        assert!(receipt.contains(&Some(tag.monster_id)));
                        *actual_counts.get_mut(&(tag.stack as u8)).ok_or("source actor stack")? += 1;
                        if observer.is_none_or(|(_,stack)| (tag.stack as u8)>stack) {
                            observer = Some((*target,tag.stack as u8));
                        }
                    }
                    assert_eq!(actual_counts,expected_counts,
                        "wave{wave} actual non-summon stack census matches all seven retained creation outcomes");
                    eprintln!("SRX3_SOULPIT WAVE_STACK_COUNTS wave={wave} actual={actual_counts:?}");
                    (targets,observer.ok_or("actual wave observation target")?.0)
                };
                assert!(
                    !targets.is_empty(),
                    "source wave{wave} has actual physical monsters"
                );
                walk_source_adjacent(&mut instance,player,observer_target).await?;
                native_capture.wave(&instance,&mut player,wave).await?;
                for target in targets {
                    native_bites += usize::from(
                        fight_source_monster(&mut instance, &mut player, actor, target).await?,
                    );
                    let _ = instance.drain_kill_rewards(player.game_session_id).await;
                }
                let xp: i64 = sqlx::query_scalar(
                    "SELECT COALESCE(sum(base_xp),0)::bigint FROM game_party_kill_xp_receipts",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(
                    xp,
                    if wave == 4 { 140 } else { 0 },
                    "only the physically killed non-summon stack40 rat grants28x5 baseXP"
                );
                assert_eq!(
                    instance
                        .states
                        .proficiencies
                        .lock()
                        .map_err(debug)?
                        .get(&player.game_session_id)
                        .and_then(|state| state.track("oteryn:item.tibia.i3264"))
                        .map(|track| track.progress),
                    Some(if wave == 4 { 1500 } else { 0 }),
                    "only non-summon stack40 awards1500 points through the original equipped weapon owner"
                );
                if wave == 4 && occupy_before_final_wave.is_some() {
                    eprintln!("SRX3_SOULPIT_OCCUPIED_BOSS wave=4 boss_id=28 base_xp={xp}");
                    return Ok(());
                }
                owner.clock_origin = instance.clock_origin;
                if wave == 4 {
                    use oteryn_gameplay_domain::domain::soulpit::{
                        TIME_LIMIT_MICROS, WAVE_CHECK_DELAY_MICROS,
                    };
                    native_capture.before_return = Some(player);
                    let returning_player = player;
                    // The capture starts another live serve after the final reward pass.
                    // Let its initial Instance snapshot start with an idle holder.
                    h.root.await_ready().await?;
                    let snapshot = checkpoint.encounter.snapshot();
                    let mut now = owner.owner_now().get();
                    let mut global_due = now.max(
                        snapshot.wave_started_at_micros.saturating_add(WAVE_CHECK_DELAY_MICROS)
                    );
                    let expires = snapshot.started_at_micros.saturating_add(TIME_LIMIT_MICROS);
                    let channel_clock = NativeOwnerClock::new(&owner);
                    let instance_clock = NativeOwnerClock::new(&instance);
                    channel_clock.set(now);
                    instance_clock.set(now);
                    completed_return = Some(super::guild_wire_fixtures::capture_activity_return(
                        &owner, &mut player, &mut native_capture.return_frames,
                        async {
                            // The real Node owner (soulpit/cadence.rs) honors returned
                            // retry deadlines and keeps global clearance on its one-second
                            // clock. This standalone fixture has no Node maintenance task.
                            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                                loop {
                                    // A capture read or the preceding cadence pass can still
                                    // be returning the holder. Re-establish readiness before
                                    // consuming a global clearance tick. An action error
                                    // cancels the capture reader that answers liveness probes.
                                    h.root.await_ready().await.map_err(|error| format!("{error:?}"))?;
                                    if now >= expires {
                                        return Err("actual Source clearance did not finish before encounter expiry".into());
                                    }
                                    channel_clock.set(now);
                                    instance_clock.set(now);
                                    let global = now >= global_due;
                                    if global { global_due = now.saturating_add(1_000_000); }
                                    let deadline = owner.drive_shared_soulpits(now,global).await
                                        .map_err(|_| "actual Source completion return")?;
                                    let current = owner.activity_runtimes.current_connection(source_admission);
                                    if current.game_session_id != source_admission.game_session_id
                                        && current.game_session_id != returning_player.game_session_id
                                    {
                                        break;
                                    }
                                    now = deadline.map_or(global_due, |due| due.min(global_due)).max(now);
                                    tokio::task::yield_now().await;
                                }
                                Ok::<(),String>(())
                            }).await.map_err(|_| "actual Source completion retry deadline exceeded")??;
                            Ok(())
                        },
                    ).await?);
                    native_capture.returned = Some(player);
                } else {
                    let advance = owner.drive_shared_soulpits(owner.owner_now().get(), true);
                    if wave == 3 && matches!(occupy_before_final_wave, Some(BossTileOccupant::OrdinaryMonster)) {
                        crate::gameplay_transport::soulpit::runtime::SOULPIT_TEST_COLLIDE_WAVE_SPAWNS.scope((), advance).await
                    } else {
                        advance.await
                    }.map_err(|_| "source wave clearance/terminal composition")?;
                }
                if wave < 4 {
                    let mut preparation = owner.runtime_view(&registered);
                    if wave == 3 && matches!(occupy_before_final_wave, Some(BossTileOccupant::Player)) {
                        walk_source(&mut preparation, player, SourceWalkTarget::Cell(BOSS_CELL)).await?;
                    } else {
                        leave_blocked_creation_cell(&mut preparation, player, wave + 1).await?;
                    }
                    owner.clock_origin = preparation.clock_origin;
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(std::time::Duration::from_micros(4_000_001))
                        .ok_or("source next wave deadline")?;
                    owner
                        .drive_shared_soulpits(owner.owner_now().get(), false)
                        .await
                        .map_err(|_| "next actual native wave")?;
                    instance = owner.runtime_view(&registered);
                }
            }
            assert!(
                native_bites > 0,
                "the actual native monster AI commits incoming Source bites"
            );
            eprintln!(
                "SRX3_SOULPIT INCOMING_PROOF actual native attackers_with_bite_receipts={native_bites}"
            );
            let mastery: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_animus_masteries WHERE character_id=encode($1,'hex')::uuid AND species_key='oteryn:creature.rat'")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(
                mastery, 1,
                "four real native waves award Animus exactly once"
            );
            let return_scope = completed_return.ok_or("actual autonomous terminal barrier")?;
            assert!(matches!(
                return_scope.scope,
                oteryn_protocol_oteryn::activity_scope::ActivityScope::Channel { .. }
            ));
            assert_eq!(
                return_scope.source_session,
                *native_capture.before_return.ok_or("return source epoch")?.game_session_id.as_bytes()
            );
            assert_ne!(return_scope.session, return_scope.source_session);
            assert_eq!(return_scope.session,*player.game_session_id.as_bytes());
            native_capture.write()?;
            let ordinary_corpses: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM game_reward_claim_mint_receipts)+(SELECT count(*) FROM game_item_corpse_container_entries)")
                .fetch_one(&h.pool).await?;
            assert_eq!(
                ordinary_corpses, 0,
                "Source variants never materialize ordinary corpses"
            );
            let quantity:i64=sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(quantity, 1);
            Ok(())
            }.await;
            result?;
            h.cleanup().await
        })
    })?;
    eprintln!(
        "SRX3_SOULPIT POSTGRES_CASE_COMPLETED native_use_scope_barrier_spawn fault_after_commit={fault_after_commit} retained_grace={retained_grace} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn fight_source_monster(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    target: crate::foundation::ExactActorRef,
) -> TestResult<bool> {
    use oteryn_protocol_oteryn::attack::{self, ChaseMode, FightMode, FightModes};
    walk_source_adjacent(owner, *admitted, target).await?;
    let reference = {
        let runtime = owner.runtime.lock().await;
        let generation = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|creature| creature.actor == target)
            .ok_or("visible source monster")?
            .generation;
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: target.placement_identity(),
            generation,
        }
    };
    let command = admitted.continuity.next_command_id;
    let (status, payload) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        command,
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        &attack::encode_attack_target_intent(Some(&reference)).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    assert_eq!(
        attack::decode_attack_intent_result(&payload).map_err(debug)?,
        attack::AttackIntentDisposition::Ok
    );
    assert_eq!(
        owner
            .fight_modes(
                actor,
                admitted.game_session_id,
                FightModes {
                    fight_mode: FightMode::Offensive,
                    chase: ChaseMode::Chase,
                    secure: true,
                }
            )
            .await,
        attack::AttackIntentDisposition::Ok
    );
    let stack = owner
        .runtime
        .lock()
        .await
        .soulpit_variant(target)
        .ok_or("actual Source tag")?
        .stack as u8;
    let mut saw_bite = false;
    for turn in 1..=512 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(3))
            .ok_or("advance native combat owner clock")?;
        drain_ready_monster_melee_at(owner, owner.owner_now().get()).await?;
        owner
            .drive_shared_soulpits(owner.owner_now().get(), false)
            .await
            .map_err(|_| "native Soulpit boss ability deadline")?;
        let _ = owner.chase_step(actor, admitted.game_session_id).await;
        // Let the actual adjacent native attacker meet its own scheduling window
        // before the high-level player's counterattack. No damage is injected.
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_micros(1_600_001))
            .ok_or("actual native opponent attack window")?;
        drain_ready_monster_melee_at(owner, owner.owner_now().get()).await?;
        owner
            .drive_shared_soulpits(owner.owner_now().get(), false)
            .await
            .map_err(|_| "actual Source ability scheduling")?;
        if !saw_bite
            && let Some(bite) = owner
                .states
                .spell_states
                .lock()
                .await
                .monster_melee
                .last_native_bite_for_test(target, 0)
        {
            eprintln!(
                "SRX3_SOULPIT INCOMING_COMPONENT stack={stack} actual_preblock_requested={} actual_applied={}",
                bite.requested, bite.damage.applied
            );
            saw_bite = true;
        }
        owner
            .refresh_attack_weapon(actor, admitted.game_session_id)
            .await;
        owner.drain_auto_attacks().await;
        if !owner.runtime.lock().await.contains_live_creature(target) {
            eprintln!("SRX3_SOULPIT COMBAT_PROOF actual native target defeated turns={turn}");
            return Ok(saw_bite);
        }
    }
    Err("native Soulpit monster survived512 real combat turns".into())
}

// Test navigation uses real paced movement over current qualified collision.
// It cannot move actors directly, invent tiles, redraw spawns or select unseen
// native attack references. Cardinal paths also avoid diagonal corner shortcuts.
async fn walk_source_adjacent(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    player: crate::gameplay_transport::connection::AdmittedSession,
    target: crate::foundation::ExactActorRef,
) -> TestResult {
    walk_source(owner, player, SourceWalkTarget::AdjacentTo(target)).await
}

#[derive(Clone, Copy)]
enum SourceWalkTarget {
    AdjacentTo(crate::foundation::ExactActorRef),
    Cell(MovementLocalPosition),
}

async fn walk_source(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    player: crate::gameplay_transport::connection::AdmittedSession,
    target: SourceWalkTarget,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    use std::collections::{BTreeSet, VecDeque};
    let actor = player
        .runtime_actor
        .ok_or("actual navigating Source player")?;
    for _ in 0..256 {
        let direction = {
            let runtime = owner.runtime.lock().await;
            let current = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            let census = runtime.positioned_actor_census().map_err(debug)?;
            let (destination, distance) = match target {
                SourceWalkTarget::AdjacentTo(target) => {
                    let destination = census
                        .iter()
                        .find(|(a, _, _)| *a == target)
                        .ok_or("actual live navigation target")?
                        .1
                        .position();
                    (destination, 1)
                }
                SourceWalkTarget::Cell(destination) => (destination, 0),
            };
            assert_eq!(current.floor, destination.floor);
            if current.x.abs_diff(destination.x) + current.y.abs_diff(destination.y) == distance {
                return Ok(());
            }
            let occupied = census
                .iter()
                .filter(|(a, _, _)| *a != actor)
                .map(|(_, at, _)| {
                    let at = at.position();
                    (at.x, at.y)
                })
                .collect::<BTreeSet<_>>();
            let mut pending = VecDeque::from([((current.x, current.y), None)]);
            let mut seen = BTreeSet::from([(current.x, current.y)]);
            let mut selected = None;
            while let Some(((x, y), first)) = pending.pop_front() {
                for (dx, dy, step) in [
                    (0, -1, StepDirection::North),
                    (1, 0, StepDirection::East),
                    (0, 1, StepDirection::South),
                    (-1, 0, StepDirection::West),
                ] {
                    let next = (x + dx, y + dy);
                    if !(32362..=32390).contains(&next.0)
                        || !(31132..=31153).contains(&next.1)
                        || occupied.contains(&next)
                        || seen.contains(&next)
                        || owner.effective_movement_cells().index().lookup(
                            owner.effective_movement_cells().scope(),
                            crate::content::LogicalCell {
                                x: next.0,
                                y: next.1,
                                z: i32::from(current.floor),
                            },
                        ) != Ok(crate::content::CollisionClass::Walkable)
                    {
                        continue;
                    }
                    seen.insert(next);
                    let first = first.unwrap_or(step);
                    if next.0.abs_diff(destination.x) + next.1.abs_diff(destination.y) == distance {
                        selected = Some(first);
                        break;
                    }
                    pending.push_back((next, Some(first)));
                }
                if selected.is_some() {
                    break;
                }
            }
            selected.ok_or("no actual unoccupied Source path reaches the native target")?
        };
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_millis(500))
            .ok_or("advance native paced navigation clock")?;
        let (step, _) = owner
            .paced_step(actor, player.game_session_id, direction)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "Source navigation uses the actual movement owner"
        );
    }
    Err("Source navigation exceeded its bounded real arena path".into())
}

async fn leave_blocked_creation_cell(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    player: crate::gameplay_transport::connection::AdmittedSession,
    wave: u8,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    let fence = player.item_fence.ok_or("actual Instance fence")?;
    let actor = player.runtime_actor.ok_or("actual Instance actor")?;
    let bound = owner
        .root
        .read_soulpit_scope_binding(
            owner.character,
            owner.holder,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .await?
        .ok_or("actual preparing Source group")?;
    let (plan, current) = {
        let mut runtime = owner.runtime.lock().await;
        let current = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let (carrier, continuity, _) = runtime.soulpit_kernel_parts().map_err(debug)?;
        let plan = carrier
            .soulpit_wave_plan(continuity, bound.handoff_id, wave)
            .map_err(debug)?
            .ok_or("production retained Source wave plan")?;
        (plan, current)
    };
    let points = plan.positions.iter().flatten().copied().collect::<Vec<_>>();
    assert!(
        !points.is_empty(),
        "actual Source Zone has a creation candidate"
    );
    let blocks_all = points.iter().all(|at| *at == current);
    let blocks_boss = wave == 4 && current.x == 32376 && current.y == 31144;
    if !blocks_all && !blocks_boss {
        return Ok(());
    }
    for (dx, dy, direction) in [
        (0, -1, StepDirection::North),
        (1, 0, StepDirection::East),
        (0, 1, StepDirection::South),
        (-1, 0, StepDirection::West),
    ] {
        let at = MovementLocalPosition {
            x: current.x + dx,
            y: current.y + dy,
            ..current
        };
        if !(32362..=32390).contains(&at.x)
            || !(31132..=31153).contains(&at.y)
            || owner.effective_movement_cells().index().lookup(
                owner.effective_movement_cells().scope(),
                crate::content::LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) != Ok(crate::content::CollisionClass::Walkable)
        {
            continue;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(1))
            .ok_or("advance actual native step clock")?;
        let (step, _) = owner
            .paced_step(actor, player.game_session_id, direction)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "real movement frees the Source creation cell"
        );
        let moved = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_ne!(moved, current);
        eprintln!("SRX3_SOULPIT SPAWN_PROOF actual paced step frees retained cell wave={wave}");
        return Ok(());
    }
    Err("no actual adjacent cell can free the source spawn".into())
}
