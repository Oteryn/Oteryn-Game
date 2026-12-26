use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, placement_key};
use crate::spell::Vocation;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_simulation_determinism::ExactI64;
use oteryn_world_bundle::writer::*;
use std::time::Duration;

use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
use super::quest_world_callbacks_fixtures::wire;
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, decode_step_result, encode_step_intent,
};

#[test]
fn framed_trial_crossings_preserve_level_eight_vitals_refill_nine_and_nineteen_and_refuse_twenty()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("s16c-trial-boundaries", || {
        // Crystal 201189f8 data-global/lib/others/dawnport.lua:91-115 and
        // data-global/scripts/movements/others/dawnport_vocation_trial.lua:323-355.
        // The per-level maxima use https://tibia.fandom.com/wiki/Vocation.
        for (level, experience) in [(8, 4_200), (9, 6_400), (19, 83_400), (20, 98_800)] {
            scenario(Case::Boundary { level, experience })?;
        }
        Ok(())
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED framed_trial_crossings_preserve_level_eight_vitals_refill_nine_and_nineteen_and_refuse_twenty"
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Boundary { level: u32, experience: i64 },
    Hidden,
    Ambiguous,
    StalePosition,
    Dead,
    Reconnect { lose_reply: bool },
}

fn run_case(name: &str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("s16c-trial-step", move || {
        scenario(case)
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

#[test]
fn hidden_trial_marker_publishes_movement_without_a_build_write() -> TestResult {
    run_case(
        "hidden_trial_marker_publishes_movement_without_a_build_write",
        Case::Hidden,
    )
}

#[test]
fn ambiguous_trial_markers_publish_movement_without_choosing_a_vocation() -> TestResult {
    run_case(
        "ambiguous_trial_markers_publish_movement_without_choosing_a_vocation",
        Case::Ambiguous,
    )
}

#[test]
fn trial_retry_after_moving_away_cannot_convert_at_the_stale_position() -> TestResult {
    run_case(
        "trial_retry_after_moving_away_cannot_convert_at_the_stale_position",
        Case::StalePosition,
    )
}

#[test]
fn dead_actor_cannot_enter_a_trial_tile_or_publish_movement() -> TestResult {
    run_case(
        "dead_actor_cannot_enter_a_trial_tile_or_publish_movement",
        Case::Dead,
    )
}

#[test]
fn trial_step_reply_agrees_with_durable_vocation_and_resumed_statistics() -> TestResult {
    run_case(
        "trial_step_reply_agrees_with_durable_vocation_and_resumed_statistics",
        Case::Reconnect { lose_reply: false },
    )
}

#[test]
fn lost_trial_step_reply_and_predecessor_replay_leave_one_receipt_and_refill() -> TestResult {
    run_case(
        "lost_trial_step_reply_and_predecessor_replay_leave_one_receipt_and_refill",
        Case::Reconnect { lose_reply: true },
    )
}

/// Adjacent knight and sorcerer trial tiles.
fn trial_row(case: Case) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    let manifest = Manifest {
        subareas: Default::default(),
        format: FORMAT.into(),
        min_reader_version: VERSION,
        projection_class: "server".into(),
        compiler_version: "dawnport-trial-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "content-1".into(),
            ..Identity::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![
            PaletteEntry {
                key: "oteryn:terrain.tibia.i100".into(),
                family: Family::Terrain,
                id: 0,
                terrain: Some(Terrain {
                    kind: TerrainKind::Ground,
                    walkable: Some(true),
                    ground_speed: Some(150),
                    blocks_projectile: None,
                }),
            },
            PaletteEntry {
                key: "terrain:trial-marker".into(),
                family: Family::Terrain,
                id: 1,
                terrain: Some(Terrain {
                    kind: TerrainKind::Common,
                    walkable: None,
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            },
        ],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let tile = |x, action| Tile {
        x,
        y: 0,
        flags: 0,
        house: 0,
        zones: vec![],
        items: vec![Item {
            palette: 0,
            depth: 0,
            attrs: Attrs {
                action,
                ..Attrs::default()
            },
        }],
    };
    let mut knight = tile(2, (case != Case::Hidden).then_some(25008));
    if matches!(case, Case::Hidden | Case::Ambiguous) {
        knight.items.push(Item {
            palette: 1,
            depth: 0,
            attrs: Attrs {
                action: Some(if case == Case::Hidden { 25008 } else { 25005 }),
                ..Attrs::default()
            },
        });
    }
    let bytes = write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![tile(0, None), tile(1, None), knight, tile(3, Some(25005))],
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    Ok((
        bytes,
        crate::map::BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "content-1".into(),
            production: false,
        },
    ))
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_s16c_trial", false, false).await?;
        let recovery = if matches!(case, Case::Reconnect { .. }) {
            Some(RecoverySource::start(&h).await?)
        } else {
            None
        };
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = Dependencies::new()?.admitted.world_id;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        publish_native_activation(&h, &pin).await?;
        native_asset_revisions(&h, active).await?;
        let channel = Dependencies::new()?.admitted.channel_id;
        let (bytes, pins) = trial_row(case)?;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 1,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |_| None,
        )
        .map_err(debug)?;
        let deps = Dependencies::with_content(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                (1, 0, 7),
            ),
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let combat_room = pin
            .qualified_room()
            .bundle_view(
                cells.clone(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                crate::content::NativeEntryStart {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .ok_or("Dawnport trial combat room")?;
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        let mut owner = deps.owner(&h, &authority);
        if let Some(source) = &recovery {
            owner.evidence = &source.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        if let Some(experience) = match case {
            Case::Boundary { experience, .. } => Some(experience),
            Case::Reconnect { .. } => Some(6_400),
            _ => None,
        } {
            let progression = owner
                .progression_binding(session)
                .ok_or("progression binding")?;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "fence read")?
                .ok_or("fence")?;
            h.root
                .commit_character_experience(
                    &authority,
                    &h.node,
                    fence,
                    ExperienceAwardRequest {
                        occurrence: ExperienceRewardOccurrence::from_bytes(id(91))
                            .map_err(debug)?,
                        amount: ExactI64::new(experience),
                        context: progression.context.clone(),
                        policy_revision: progression.policy_revision.clone(),
                        reward_revision: progression.reward_revision.clone(),
                        policy: progression.policy.clone(),
                    },
                )
                .await
                .map_err(debug)?;
        }
        if matches!(case, Case::Boundary { level: 20, .. }) {
            super::character_build_fixtures::initialize_build(&owner, session, "druid", 92).await?;
        }
        // Position the test Character through the same admission fixture as the first-vocation
        // case. Movement below uses the durably activated equipment catalogue.
        owner.active_generation = None;
        admit(&owner, &deps, &request).await?;
        owner.active_generation = Some(active);
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence read")?
            .ok_or("fence")?;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence.item_fence());
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                pin.identity().server_artifact_digest(),
                request.operation(),
            )
            .await
            .map_err(debug)?;
        h.root
            .read_movement_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                pin.identity().server_artifact_digest(),
            )
            .await
            .map_err(debug)?;
        assert!(owner.track_restored(
            session,
            actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence
        ));

        if let Case::Boundary { level, .. } = case {
            assert_boundaries(&h, &mut owner, &mut admitted, level).await?;
        } else if let Case::Reconnect { lose_reply } = case {
            assert_reconnect(&h, &owner, admitted, lose_reply).await?;
        } else {
            assert_refusal(&h, &owner, &mut admitted, case).await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn assert_boundaries(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    level: u32,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    for (x, vocation, key) in [
        (2, Vocation::Knight, "knight"),
        (3, Vocation::Sorcerer, "sorcerer"),
    ] {
        let before = {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("spell state")?;
            assert_eq!(state.character_facts().level, level);
            state.restore_saved_vitals(19, 7);
            state.vitals()
        };
        let command = admitted.continuity.next_command_id;
        let reply = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("clock")?;
        let vitals = {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime.read_actor_position(actor)?.position(),
                MovementLocalPosition { x, y: 0, floor: 7 }
            );
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("spell state")?;
            assert_eq!(
                state.character_facts().vocation,
                if level == 20 {
                    Vocation::Druid
                } else {
                    vocation
                },
                "level {level}, tile {x}"
            );
            state.vitals()
        };
        if level == 20 {
            assert_eq!(vitals, before);
            assert_eq!(
                (
                    vitals.health,
                    vitals.mana,
                    vitals.max_health,
                    vitals.max_mana
                ),
                (19, 7, 245, 450)
            );
        } else if level == 8 {
            assert_eq!(
                (
                    vitals.health,
                    vitals.mana,
                    vitals.max_health,
                    vitals.max_mana
                ),
                (19, 7, 185, 90)
            );
            let durable: (i32, i32) =
                sqlx::query_as("SELECT health, mana FROM game_character_last_positions")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(durable, (19, 7));
        } else {
            let (health, mana) = if vocation == Vocation::Knight {
                (185 + (level - 8) * 15, 90 + (level - 8) * 5)
            } else {
                (185 + (level - 8) * 5, 90 + (level - 8) * 30)
            };
            assert_eq!(
                (
                    vitals.health,
                    vitals.mana,
                    vitals.max_health,
                    vitals.max_mana
                ),
                (health, mana, health, mana)
            );
            let durable: (i32, i32) =
                sqlx::query_as("SELECT health, mana FROM game_character_last_positions")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(durable, (i32::try_from(health)?, i32::try_from(mana)?));
        }
        let durable = h
            .root
            .read_character_build_state(owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(durable.vocation(), if level == 20 { "druid" } else { key });
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_trial'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, if level == 20 { 0 } else { i64::from(x - 1) });
        if std::env::var_os("F_S16C_CAPTURE").is_some() && matches!(level, 9 | 20) {
            use crate::gameplay_transport::capabilities::{
                OfferedCapability, SelectedCapabilities,
            };
            use oteryn_protocol_oteryn::cyclopedia_character::{
                CAPABILITY_CYCLOPEDIA_CHARACTER_V1 as STATS,
                CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1 as VOCATION,
                COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            };
            let mut snapshot_session = *admitted;
            snapshot_session.continuity.selected_capabilities = SelectedCapabilities::select(
                &[
                    OfferedCapability {
                        id: STATS,
                        requires: &[],
                    },
                    OfferedCapability {
                        id: VOCATION,
                        requires: &[STATS],
                    },
                ],
                &[STATS, VOCATION],
            )
            .ok_or("capture capabilities")?;
            let stats = owner
                .cyclopedia_character_wire(
                    snapshot_session,
                    command + 1,
                    COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
                    &[1, 0, 0, 1],
                )
                .await
                .map_err(|()| "capture stats")?;
            let position = owner
                .observe_actor_position(actor)
                .await
                .ok_or("capture position")?;
            let spatial = oteryn_protocol_oteryn::world_spatial::encode_world_spatial(&position);
            let vitals =
                oteryn_protocol_oteryn::actor_spell::encode_actor_vitals(&vitals).map_err(debug)?;
            eprintln!(
                "F_S16C_CAPTURE {level}/{x} step={reply:?} spatial={spatial:?} vitals={vitals:?} stats={stats:?}"
            );
        }
    }
    Ok(())
}

async fn assert_refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    case: Case,
) -> TestResult {
    use crate::gameplay_transport::{
        dawnport_trial::TRIAL_TRAINING_UNRESOLVED,
        paced_movement::{
            STEP_CALLBACK_BARRIER, STEP_SPITE_RESOLUTION_FAULT, StepCallback, StepDrainError,
        },
    };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let before = h
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    if case == Case::Ambiguous {
        let map = owner.bundle_map().ok_or("trial map")?;
        let at = TilePos {
            x: 2,
            y: 0,
            floor: -7,
        };
        for (ordinal, action) in [(0, 25008), (1, 25005)] {
            let key = placement_key(at, ordinal).ok_or("trial placement key")?;
            assert_eq!(map.facts.action_at(key), Some(action));
            assert!(!map.facts.base_hidden(key));
        }
    }
    if case == Case::Hidden {
        let map = owner.bundle_map().ok_or("trial map")?;
        let tile = TilePos {
            x: 2,
            y: 0,
            floor: -7,
        };
        let key = placement_key(tile, 1).ok_or("trial placement key")?;
        let marker_id = *map
            .overlay
            .base()
            .tile(tile.x, tile.y, tile.floor)
            .ok_or("trial tile")?
            .ids()
            .get(1)
            .ok_or("trial marker id")?;
        let marker = map
            .facts
            .base_entry(tile, 1, marker_id)
            .ok_or("trial marker")?;
        assert_eq!(map.facts.action_at(key), Some(25008));
        assert!(map.facts.apply_quest_callback(
            key,
            map.facts.object_revision(key),
            marker,
            &[key],
            &[],
            false,
            None
        ));
        assert!(map.facts.base_hidden(key));
    }
    let expected_x = if case == Case::Dead {
        use oteryn_gameplay_combat::ability::creature_bite::CreatureBiteVitals;
        {
            let mut runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let hit = states
                .apply_creature_damage(
                    &mut runtime,
                    actor,
                    session,
                    100_000,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("lethal damage")?;
            assert_eq!(hit.damage.health_after, 0);
            assert!(states.is_dead(actor));
        }
        let (step, _) = owner.paced_step(actor, session, StepDirection::East).await;
        assert_eq!(step.disposition, StepDisposition::Rejected);
        assert_eq!(step.moved_to, None);
        1
    } else if case == Case::StalePosition {
        STEP_SPITE_RESOLUTION_FAULT
            .scope((actor, session, std::cell::Cell::new(false)), async {
                let (step, _) = owner.paced_step(actor, session, StepDirection::East).await;
                assert_eq!(step.disposition, StepDisposition::Moved);
                assert!(STEP_SPITE_RESOLUTION_FAULT.with(|(_, _, fired)| fired.get()));
            })
            .await;
        let drain = TRIAL_TRAINING_UNRESOLVED
            .scope(std::cell::Cell::new(true), async {
                let drain = owner.drain_step_publication(actor, session).await;
                assert!(!TRIAL_TRAINING_UNRESOLVED.with(std::cell::Cell::get));
                drain
            })
            .await;
        assert_eq!(drain.err(), Some(StepDrainError::Unavailable));
        assert!(owner.states.step_publications.contains(actor, session));
        let barrier = std::sync::Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let retry = STEP_CALLBACK_BARRIER.scope(
            (StepCallback::Dawnport, barrier.clone()),
            owner.drain_step_publication(actor, session),
        );
        let relocate = async {
            barrier.0.notified().await;
            {
                let mut runtime = owner.runtime.lock().await;
                let mut movement = runtime.borrow_movement_position();
                let at = movement.read(actor).map_err(debug)?;
                assert_eq!(at.position().x, 2);
                movement
                    .commit_cardinal(
                        at,
                        MovementLocalPosition {
                            x: 3,
                            ..at.position()
                        },
                    )
                    .map_err(debug)?;
            }
            barrier.1.notify_one();
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (published, relocated) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(retry, relocate)
        })
        .await?;
        relocated?;
        let published = published
            .map_err(debug)?
            .ok_or("retained STEP publication")?;
        assert_eq!(published.position().x, 2);
        3
    } else {
        let command = admitted.continuity.next_command_id;
        let reply = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        2
    };
    assert!(!owner.states.step_publications.contains(actor, session));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)?
            .position(),
        MovementLocalPosition {
            x: expected_x,
            y: 0,
            floor: 7
        }
    );
    let after = h
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(after, before);
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_trial'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(receipts, 0);
    Ok(())
}

async fn assert_reconnect(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    lose_reply: bool,
) -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1, CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
    };
    use oteryn_protocol_oteryn::{CommandStatus, MessageType, decode_wire_envelope};
    let capabilities = [
        CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1,
    ];
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &[
            OfferedCapability {
                id: capabilities[0],
                requires: &[],
            },
            OfferedCapability {
                id: capabilities[1],
                requires: &[CAPABILITY_CYCLOPEDIA_CHARACTER_V1],
            },
        ],
        &capabilities,
    )
    .ok_or("initial Cyclopedia capability selection")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("spell state")?;
        assert_eq!(state.character_facts().level, 9);
        state.restore_saved_vitals(19, 7);
    }
    let command = admitted.continuity.next_command_id;
    let predecessor_frame = oteryn_protocol_oteryn::encode_client_command(
        admitted.continuity.connection_generation,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: command,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &encode_step_intent(StepDirection::East),
        },
    )
    .map_err(debug)?;
    if lose_reply {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let sending = async {
            loop {
                let frame = read_frame(&mut client).await?;
                if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            write_frame(&mut client, &predecessor_frame).await?;
            // Leave the reply unread. The durable receipt proves the command committed
            // before the client socket goes away.
            loop {
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_trial'")
                    .fetch_one(&h.pool).await?;
                if count == 1 {
                    break;
                }
                tokio::task::yield_now().await;
            }
            drop(client);
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, sent) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(
                Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)),
                sending
            )
        })
        .await?;
        sent?;
        admitted = match end {
            ConnectionEnd::AdmittedThenDisconnected(session)
            | ConnectionEnd::AdmittedThenClosed(session, _) => session,
            other => return Err(format!("trial connection did not admit: {other:?}").into()),
        };
    } else {
        let reply = wire(
            owner,
            &mut admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::East),
        )
        .await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)?
            .position(),
        MovementLocalPosition {
            x: 2,
            y: 0,
            floor: 7
        }
    );
    let before = committed_trial(h).await?;
    assert_eq!(
        (&*before.0, before.1, before.2, before.3),
        ("knight", 200, 95, 1)
    );
    assert_eq!(
        owner.lose_control(admitted, Duration::ZERO, None).await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(92)?;
    let mut resumed = resume_same_session(owner, session, &token, 92, &capabilities).await?;
    assert_eq!(resumed.runtime_actor, Some(actor));
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );
    if !lose_reply {
        let command = resumed.continuity.next_command_id;
        assert_eq!(
            resumed.continuity.selected_capabilities.as_slice(),
            &capabilities
        );
        let (status, stats) = Box::pin(exchange(
            owner,
            &mut resumed,
            command,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        ))
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(stats.len(), 43);
        assert_eq!(stats.last(), Some(&6), "General Stats reports knight");
        assert_eq!(stats.get(9..13), Some(9_u32.to_le_bytes().as_slice()));
        assert_eq!(
            stats.get(33..42),
            Some([1, 200, 0, 0, 0, 95, 0, 0, 0].as_slice())
        );
    }
    let (_, vitals) = owner
        .observe_actor_vitals(actor, session)
        .await
        .ok_or("resumed vitals")?;
    assert_eq!(
        (
            vitals.health,
            vitals.mana,
            vitals.max_health,
            vitals.max_mana
        ),
        (200, 95, 200, 95)
    );

    let after_resume = committed_trial(h).await?;
    assert_eq!(
        (
            &*after_resume.0,
            after_resume.1,
            after_resume.2,
            after_resume.3
        ),
        ("knight", 200, 95, 1)
    );
    if lose_reply {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let replaying = async {
            write_frame(&mut client, &predecessor_frame).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::ProtocolError {
                    let error = oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())
                        .map_err(debug)?;
                    assert_eq!(
                        error.error_code,
                        oteryn_protocol_oteryn::FoundationProtocolError::StaleConnectionGeneration
                            as u32
                    );
                    break;
                }
                assert_ne!(envelope.message_type(), MessageType::CommandResult);
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (_, replayed) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(
                Box::pin(serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS)),
                replaying,
            )
        })
        .await?;
        replayed?;
        // The tuple includes the refill's ordered projection sequence.
        assert_eq!(committed_trial(h).await?, after_resume);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)?
                .position()
                .x,
            2
        );
    }
    Ok(())
}

async fn committed_trial(h: &Harness) -> TestResult<(String, i32, i32, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT b.vocation, p.health, p.mana,
                (SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_trial'),
                p.write_sequence::bigint
         FROM game_character_build_state b JOIN game_character_last_positions p USING (character_id)",
    ).fetch_one(&h.pool).await?)
}
