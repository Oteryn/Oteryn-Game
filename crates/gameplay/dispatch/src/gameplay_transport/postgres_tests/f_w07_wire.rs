use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use super::guild_wire_fixtures::{exchange_capture, exchange_capture_map_resync};
use super::soulpit_shared_entry_fixtures::{entry_counts, prepare_source};
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::item_view::{
    CAPABILITY_ITEM_EQUIP_DROP_V1, STATE_DOMAIN_CHARACTER_INVENTORY,
    decode_character_inventory_with_equip_drop,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    decode_use_result, encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_snapshot_chunk, decode_wire_envelope,
};
use std::num::NonZeroU64;

const CORE: &str = "oteryn:item.tibia.i47398";
const SWORD: &str = "oteryn:item.tibia.i3264";

#[derive(Clone, Copy, Debug)]
enum Case {
    CompletedFight,
    WrongObelisk,
    SoloBelowLevel,
    WrongCore,
    WrongTile,
    OccupiedSlot,
    StaleHandle,
}

#[test]
fn f_w07_soulpit_client_use_enters_and_returns_with_mastery_postgres() -> TestResult {
    run_cases(
        "f_w07_soulpit_client_use_enters_and_returns_with_mastery_postgres",
        &[(Case::CompletedFight, UseDisposition::Committed)],
    )
}

#[test]
fn f_w07_soulpit_rejects_invalid_use_without_spending_the_core_postgres() -> TestResult {
    run_cases(
        "f_w07_soulpit_rejects_invalid_use_without_spending_the_core_postgres",
        &[
            (Case::WrongObelisk, UseDisposition::NothingToUse),
            (Case::WrongCore, UseDisposition::Rejected),
            (Case::WrongTile, UseDisposition::TooFar),
            (Case::OccupiedSlot, UseDisposition::Rejected),
            (Case::StaleHandle, UseDisposition::StaleState),
            (Case::SoloBelowLevel, UseDisposition::Rejected),
        ],
    )
}

fn run_cases(name: &'static str, cases: &'static [(Case, UseDisposition)]) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async |admin| {
            for &(case, expected) in cases {
                let scene = SourceScene::new(
                    PinnedActivitySourceRoom::Soulpit,
                    MovementLocalPosition {
                        x: 32375,
                        y: 31158,
                        floor: 8,
                    },
                )?;
                let h = Harness::create_with_admission_seed(
                    admin.clone(),
                    "f_w07_refusals",
                    false,
                    false,
                )
                .await?;
                let result: TestResult = async {
                    super::reset();
                    let evidence = prepare_source(&h).await?;
                    super::activity_runtime_fixtures::allocate_ready_instance(&h, 88).await?;
                    let active = scene.controller.active().ok_or("active Soulpit content")?;
                    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                        .bind(id(42).as_slice()).bind(id(43).as_slice())
                        .bind(active.identity().server_artifact_digest().as_slice())
                        .bind(active.identity().client_artifact_digest().as_slice())
                        .bind(scene.room.frame_binding().digest().as_slice()).execute(&h.pool).await?;
                    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                        .bind(id(41).as_slice()).execute(&h.pool).await?;
                    super::item_look_fixtures::seed_main_backpack(&h, &[(CORE, 2), (SWORD, 1)]).await?;
                    let deps = super::Dependencies::with_content_and_capacity(
                        scene.pin.clone(), scene.room.clone(),
                        crate::spell::cast::v1_spell_book().map_err(debug)?, 32,
                    )?;
                    let seal = h.recovery.seal_current().map_err(debug)?;
                    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                    let mut owner = deps.owner(&h, &authority);
                    owner.evidence = &evidence.evidence;
                    install_scene(&mut owner, &scene, PinnedActivitySourceRoom::Soulpit)?;
                    owner.movement_cells = scene.room.movement_cells().into();
                    owner.states.boss_activity_handoff.install(std::sync::Arc::new(
                        crate::gameplay_transport::soulpit::SharedSoulpitOwner,
                    )).map_err(|_| "shared Soulpit owner")?;
                    let native = active.native_gameplay().ok_or("Soulpit native content")?;
                    let template = scene.controller.qualify_soulpit_activity_template(
                        &scene.room, native.training_formula().ok_or("Character interpretation")?.content_revision(),
                    ).map_err(debug)?;
                    owner.activity_runtimes.register_soulpit_template(&template)
                        .map_err(|_| "register Soulpit template")?;
                    {
                        let mut runtime = owner.owners.runtime.lock().await;
                        runtime.install_companion_policies(native.policies().clone()).map_err(debug)?;
                        let offers = crate::gameplay_transport::world_required_capabilities::with_native_map_presentation_offer(
                            owner.offered_capabilities(), Some(active), Some(&scene.room), runtime.content_pin(),
                        );
                        owner.owners.required_capabilities =
                            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                                &[11,18,30], runtime.binding().runtime_scope(),
                                runtime.binding().scope_generation().get(), "policy-1", offers,
                            ).map_err(debug)?;
                    }
                    if matches!(case, Case::SoloBelowLevel) {
                        let quests = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                            .map_err(debug)?;
                        owner.quest_catalogue = Some(std::sync::Arc::new(quests.catalogue().clone()));
                    }
                    let supported = [4,6,7,10,11,12,15,17,18,23,30,72,92,117,370,371,385];
                    let mut admitted = deps.admitted;
                    admitted.controller.as_mut().ok_or("source controller")?.transport =
                        FreshAdmissionStore::from_root(h.root.clone())
                            .current_session_at(admitted.game_session_id).await?.0
                            .current_transport().ok_or("current source transport")?;
                    admitted.continuity.selected_capabilities =
                        crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
                            .await.ok_or("Soulpit capability selection")?;
                    let level = if matches!(case, Case::SoloBelowLevel) {
                        crate::domain::soulpit::REQUIRED_LEVEL - 1
                    } else {
                        20
                    };
                    prepare_player(&h, &owner, &mut admitted, level).await?;
                    if matches!(case, Case::WrongTile) {
                        use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
                        let (step, _) = owner.paced_step(deps.actor, admitted.game_session_id, StepDirection::South).await;
                        assert_eq!(step.disposition, StepDisposition::Moved);
                        let actual = owner.runtime.lock().await.read_actor_position(deps.actor)
                            .map_err(debug)?.position();
                        assert_eq!((actual.x, actual.y, actual.floor), (32375, 31159, 8));
                    }
                    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                        scene.room.movement_cells().index()
                    else {
                        return Err("Soulpit Bundle missing".into());
                    };
                    use crate::map::boot::BundleCollisionIndexExt;
                    let mut placement = index.map().overlay.base().digest().to_vec();
                    let ordinal = if matches!(case, Case::WrongObelisk) { 0 } else { 3 };
                    placement.extend_from_slice(&oteryn_world_bundle::bundle::placement_key(-8,32375,31157,ordinal)
                        .ok_or("actual obelisk placement")?.to_be_bytes());
                    if matches!(case, Case::OccupiedSlot) {
                        let mut runtime = owner.runtime.lock().await;
                        let session = crate::foundation::GameSessionId::decode(&id(109)).map_err(debug)?;
                        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                        let occupant = runtime.commit_fresh_session(reservation).map_err(debug)?;
                        runtime.initialize_first_entry_position(occupant).map_err(debug)?;
                    }
                    let reference = native.item_index().and_then(|index| index.definition_ref(
                        "Item", if matches!(case, Case::WrongCore) { SWORD } else { CORE }, "definition-r1",
                    )).ok_or("carried item definition")?;
                    h.root.request_ready();
                    assert!(h.root.maintain_ready_once().await.map_err(debug)?);
                    let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
                    evidence.evidence.refresh_account(&h.root, &h.node, &account).await.map_err(debug)?;
                    if matches!(case, Case::SoloBelowLevel) {
                        assert!(admitted.continuity.selected_capabilities.contains(
                            oteryn_protocol_oteryn::task_board::CAPABILITY_TASK_BOARD_V1,
                        ));
                        h.root.await_ready().await?;
                        return assert_solo_gate(&h, &owner, admitted).await;
                    }
                    let source = admitted;
                    let equip_drop = admitted.continuity.selected_capabilities.contains(CAPABILITY_ITEM_EQUIP_DROP_V1);
                    let mut frames = Vec::new();
                    let before = entry_counts(&h).await?;
                    assert_eq!(before, (2, 0, 0, 0));
                    let command = admitted.continuity.next_command_id;
                    if matches!(case, Case::WrongTile) {
                        use crate::gameplay_transport::connection::UseCommand;
                        let intent = UseIntent {
                            target: UseTarget::ItemByDefinition(reference),
                            use_with: None,
                            use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                                placement,
                                expected_revision: 0,
                            })),
                            use_with_position: None,
                        };
                        let outcome = owner.dispatch_soulpit_items(
                            deps.actor,
                            UseCommand {
                                game_session_id: admitted.game_session_id,
                                command_id: command,
                                item_fence: admitted.item_fence,
                            },
                            &intent, None, None,
                        ).await.map_err(|_| "dispatch wrong-tile Soulpit USE")?
                            .ok_or("wrong-tile USE must return a refusal")?;
                        assert_eq!(outcome.disposition, expected);
                        assert_eq!(entry_counts(&h).await?, before);
                        return Ok(());
                    }
                    if matches!(case, Case::StaleHandle) {
                        // The wire answers a StaleState USE on a map target with a map resync.
                        exchange_capture_map_resync(
                            &owner, &mut admitted, command, COMMAND_TYPE_USE_INTENT,
                            |_| encode_item_use_intent(&UseIntent {
                                target: UseTarget::Item(NonZeroU64::MAX),
                                use_with: None,
                                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                                    placement,
                                    expected_revision: 0,
                                })),
                                use_with_position: None,
                            }).map_err(debug),
                            &mut frames,
                        ).await?;
                        assert_eq!(entry_counts(&h).await?, before, "{case:?}");
                        return Ok(());
                    }
                    let (status, reply, barrier, use_payload) = exchange_capture(
                        &owner, &mut admitted, command, COMMAND_TYPE_USE_INTENT,
                        |frames| {
                            let handle = inventory_handle(frames, reference.get(), equip_drop)?;
                            encode_item_use_intent(&UseIntent {
                                target: UseTarget::Item(handle),
                                use_with: None,
                                use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
                                    placement,
                                    expected_revision: 0,
                                })),
                                use_with_position: None,
                            }).map_err(debug)
                        }, matches!(case, Case::CompletedFight), &mut frames,
                    ).await?;
                    let expected_status = if expected == UseDisposition::Rejected {
                        CommandStatus::Rejected
                    } else {
                        CommandStatus::Accepted
                    };
                    assert_eq!(status, expected_status, "{case:?}");
                    assert_eq!(decode_use_result(&reply).map_err(debug)?, expected, "{case:?}");
                    if matches!(case, Case::CompletedFight | Case::WrongCore) {
                        let label = if matches!(case, Case::CompletedFight) { "entry" } else { "refusal" };
                        record_epoch(label, source, &frames, Some(&use_payload))?;
                    }
                    if matches!(case, Case::CompletedFight) {
                        let barrier = barrier.ok_or("decoded entry scope barrier")?;
                        assert_eq!(barrier.source_session, *source.game_session_id.as_bytes());
                        assert_eq!(barrier.session, *admitted.game_session_id.as_bytes());
                        assert!(matches!(barrier.scope, oteryn_protocol_oteryn::activity_scope::ActivityScope::Instance { .. }));
                        assert!(barrier.requires_ack);
                        assert_eq!(entry_counts(&h).await?, (1, 1, 1, 1));
                        finish_fight(&h, &owner, source, &mut admitted, &barrier).await?;
                    } else {
                        assert!(barrier.is_none(), "{case:?}");
                        assert_eq!(entry_counts(&h).await?, before, "{case:?}");
                    }
                    Ok(())
                }.await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
            }
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

fn inventory_handle(
    frames: &[Vec<u8>],
    definition: u32,
    equip_drop: bool,
) -> TestResult<NonZeroU64> {
    for frame in frames {
        let envelope = decode_wire_envelope(frame).map_err(debug)?;
        if envelope.message_type() != MessageType::SnapshotChunk {
            continue;
        }
        let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
        for domain in domains {
            if domain.domain_id != STATE_DOMAIN_CHARACTER_INVENTORY {
                continue;
            }
            let inventory = decode_character_inventory_with_equip_drop(domain.payload, equip_drop)
                .map_err(debug)?;
            if let Some(entry) = inventory
                .entries
                .into_iter()
                .find(|entry| entry.item_definition_ref.get() == definition)
            {
                return Ok(entry.handle);
            }
        }
    }
    Err("item absent from admission inventory snapshot".into())
}

async fn finish_fight(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    source: crate::gameplay_transport::connection::AdmittedSession,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    entry: &oteryn_protocol_oteryn::activity_scope::ActivityScopeSnapshot,
) -> TestResult {
    use crate::domain::soulpit::{
        EncounterEffect, SPAWN_DELAY_MICROS, WAVE_CHECK_DELAY_MICROS, WAVE_COUNT,
    };
    use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};
    use oteryn_protocol_oteryn::activity_scope::ActivityScope;
    let fence = h
        .root
        .read_current_gameplay_fence(owner.character, admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("current destination gameplay fence")?;
    let initial = h
        .root
        .read_soulpit_encounter(
            owner.character,
            &h.node,
            entry.handoff,
            fence.runtime_scope,
            fence.scope_ownership_generation,
        )
        .await?
        .ok_or("entry barrier's durable fight")?;
    let registered = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("entry barrier's Instance owner")?;
    let view = owner.runtime_view(&registered);
    let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&view);
    let mut wave_start = initial.encounter.snapshot().started_at_micros;
    clock.set(wave_start);
    let mut revision = initial.revision;
    for wave in 1..=WAVE_COUNT {
        let spawn_at = wave_start + SPAWN_DELAY_MICROS;
        let advance_at = wave_start + WAVE_CHECK_DELAY_MICROS;
        let ids = [1, 2, 3, 4, 5, 6, 7].map(|slot| Some(u64::from(wave) * 100 + slot));
        let steps = [
            (spawn_at, SoulpitAction::Advance),
            (
                spawn_at,
                SoulpitAction::Spawned {
                    wave,
                    monster_ids: ids,
                },
            ),
        ]
        .into_iter()
        .chain(
            ids.into_iter()
                .flatten()
                .map(|monster_id| (advance_at, SoulpitAction::Defeated { wave, monster_id })),
        )
        .chain([(advance_at, SoulpitAction::Advance)]);
        for (now_micros, action) in steps {
            h.root.await_ready().await?;
            let outcome = h
                .root
                .advance_soulpit(
                    owner.character,
                    &h.node,
                    SoulpitStepRequest {
                        handoff_id: entry.handoff,
                        occurrence: id(u8::try_from(150 + revision)?),
                        runtime_scope: fence.runtime_scope,
                        scope_ownership_generation: fence.scope_ownership_generation,
                        expected_revision: revision,
                        now_micros,
                        action,
                        survivors: vec![fence],
                    },
                )
                .await?;
            revision = outcome.revision;
            if let EncounterEffect::Completed { surviving_slots } = outcome.effect {
                assert_eq!(wave, WAVE_COUNT);
                assert_eq!(surviving_slots, [0]);
            }
        }
        wave_start = advance_at;
    }
    let channel_clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(owner);
    let before_return = *admitted;
    let mut return_frames = Vec::new();
    let returned = super::guild_wire_fixtures::capture_activity_return(
        owner,
        admitted,
        &mut return_frames,
        async {
            tokio::time::timeout(std::time::Duration::from_secs(10), async {
                let mut now = wave_start.max(owner.owner_now().get());
                loop {
                    h.root.await_ready().await?;
                    clock.set(now);
                    channel_clock.set(now);
                    let deadline = owner
                        .drive_shared_soulpits(now, true)
                        .await
                        .map_err(|_| "drive completed return")?;
                    // The original Channel lineage survives delivery of the intermediate barrier.
                    let current = owner.activity_runtimes.current_connection(source);
                    if current.game_session_id != source.game_session_id
                        && current.game_session_id != before_return.game_session_id
                    {
                        return Ok::<(), Box<dyn std::error::Error>>(());
                    }
                    now = deadline
                        .ok_or("terminal owner lost its return deadline")?
                        .max(now);
                    tokio::task::yield_now().await;
                }
            })
            .await??;
            Ok(())
        },
    )
    .await?;
    record_epoch("return", before_return, &return_frames, None)?;
    let receipt: (Vec<u8>, Vec<u8>, i32, i32, i16) = sqlx::query_as(
        "SELECT uuid_send(return_id), uuid_send(destination_game_session_id), return_x, return_y, return_floor
         FROM game_activity_runtime_returns
         WHERE handoff_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
    )
    .bind(entry.handoff.as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(returned.handoff.as_slice(), receipt.0.as_slice());
    assert_eq!(returned.session.as_slice(), receipt.1.as_slice());
    let exit = crate::domain::soulpit::EXIT_POSITION;
    assert_eq!(
        (receipt.2, receipt.3, receipt.4),
        (i32::from(exit.x), i32::from(exit.y), 8)
    );
    assert_eq!(returned.source_session, entry.session);
    assert!(matches!(returned.scope, ActivityScope::Channel { .. }));
    let grants: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_soulpit_survival_rewards WHERE handoff_id=encode($1,'hex')::uuid), \
         (SELECT count(*) FROM game_character_animus_masteries WHERE character_id=encode($2,'hex')::uuid AND species_key=$3)",
    ).bind(entry.handoff.as_slice()).bind(fence.character_id.as_bytes().as_slice())
        .bind(initial.species).fetch_one(&h.pool).await?;
    assert_eq!(grants, (1, 1));
    assert_eq!(entry_counts(h).await?, (1, 1, 1, 1));
    Ok(())
}

async fn assert_solo_gate(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::task_board::TaskBoardReply;
    use oteryn_protocol_oteryn::task_board::soulpit as wire;
    let ordinal = admitted.continuity.next_command_id;
    let catalogue = wire::Request::Catalogue { after: 0 }
        .encode()
        .map_err(debug)?;
    let TaskBoardReply::Payload(reply) = owner
        .task_board_wire(admitted, ordinal, wire::COMMAND_TYPE, &catalogue)
        .await
    else {
        return Err("solo gate must respond with its fight catalogue".into());
    };
    let reply = wire::Reply::decode(&reply).map_err(debug)?;
    assert_eq!(reply.status, wire::Status::Catalogue);
    assert_eq!(
        reply.authorization, None,
        "below-level character cannot authorize a solo fight"
    );
    assert_eq!(reply.balance, Some(0));
    let race = reply.entries.first().ok_or("available solo fight")?.race;
    let entered = wire::Request::Enter {
        authorization: id(99),
        race,
    }
    .encode()
    .map_err(debug)?;
    let TaskBoardReply::Payload(reply) = owner
        .task_board_wire(admitted, ordinal + 1, wire::COMMAND_TYPE, &entered)
        .await
    else {
        return Err("solo gate must return a refusal reply".into());
    };
    assert_eq!(
        wire::Reply::decode(&reply).map_err(debug)?.status,
        wire::Status::Refused
    );
    assert_eq!(entry_counts(h).await?, (2, 0, 0, 0));
    let spends: i64 = sqlx::query_scalar("SELECT count(*) FROM game_soulseal_entries")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(spends, 0);
    Ok(())
}

fn record_epoch(
    label: &str,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    frames: &[Vec<u8>],
    use_payload: Option<&[u8]>,
) -> TestResult {
    let Some(directory) = std::env::var_os("OTERYN_TEST_W07_CAPTURE_DIR") else {
        return Ok(());
    };
    let directory = std::path::PathBuf::from(directory);
    if !directory.starts_with("/tmp") {
        return Err("W07 wire capture directory must be under /tmp".into());
    }
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let character = admitted
        .item_fence
        .ok_or("capture source fence")?
        .character_id;
    let fixture = serde_json::json!({
        "character": hex(character.as_bytes()),
        "metadata": {
            "game_session_id": hex(admitted.game_session_id.as_bytes()),
            "world_id": hex(admitted.world_id.as_bytes()),
            "channel_id": hex(admitted.channel_id.as_bytes()),
            "connection_generation": admitted.continuity.connection_generation,
            "current_server_sequence": admitted.continuity.server_sequence,
            "next_command_id": admitted.continuity.next_command_id,
            "schema_revision": crate::gameplay_transport::connection::SERVER_SCHEMA_REVISION,
            "selected_capabilities": admitted.continuity.selected_capabilities.as_slice(),
        },
        "command": use_payload.map(|payload| serde_json::json!({
            "kind": COMMAND_TYPE_USE_INTENT,
            "payload": hex(payload),
        })),
        "frames": frames.iter().map(|frame| hex(frame)).collect::<Vec<_>>()
    });
    std::fs::write(
        directory.join(format!("f_w07_{label}.json")),
        serde_json::to_vec(&fixture)?,
    )?;
    Ok(())
}
