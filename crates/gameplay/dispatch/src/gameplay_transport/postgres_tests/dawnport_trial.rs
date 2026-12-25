//! S16c: Dawnport trial tiles switch the vocation on the production paced step.
//!
//! A bundle row at native floor -7 carries the five Crystal trial action ids (x 2..=6). Each
//! step commits a `vocation_trial` build receipt and installs the converted live build; the
//! current vocation's tile and level 20 refuse without a receipt.
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{admit, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceRewardOccurrence,
};
use crate::foundation::{ChannelContentPin, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, detect_parked_command, within_operation,
};
use crate::gameplay_transport::connection::{AdmissionRefusal, FreshAdmissionAuthority};
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use crate::spell::Vocation;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_simulation_determinism::ExactI64;
use oteryn_world_bundle::writer::*;

#[test]
fn dawnport_trial_tiles_switch_all_five_vocations_and_back_and_refuse_level_twenty_postgres()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("dawnport-trial", || scenario(None))?;
    eprintln!(
        "S16C_PG_CASE_EXECUTED elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}

#[test]
fn dawnport_trial_reloads_mana_paid_under_the_historical_curve_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("legacy-mana-trial", || {
        for (vocation, expected) in [("monk", (1, 2079)), ("none", (2, 1600))] {
            scenario(Some((vocation, expected)))?;
        }
        Ok(())
    })
}

#[test]
fn dawnport_trial_retries_unresolved_training_after_committed_step_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("dawnport-training-retry", || {
        trial_scenario(true, None)
    })
}

/// Ground at x 0..=7; x 2..=6 carry the trial action ids 25008, 25005, 25000, 25006, 25007.
fn trial_row() -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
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
        palette: vec![PaletteEntry {
            key: "oteryn:terrain.tibia.i100".into(),
            family: Family::Terrain,
            id: 0,
            terrain: Some(Terrain {
                kind: TerrainKind::Ground,
                walkable: Some(true),
                ground_speed: Some(150),
                blocks_projectile: None,
            }),
        }],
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
    let bytes = write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![
                tile(0, None),
                tile(1, None),
                tile(2, Some(25008)),
                tile(3, Some(25005)),
                tile(4, Some(25000)),
                tile(5, Some(25006)),
                tile(6, Some(25007)),
                tile(7, None),
            ],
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

/// Move once through the paced STEP owner, retrying only a parked checkout.
async fn move_to_trial_tile(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    direction: StepDirection,
    x: i32,
) -> TestResult {
    let (step, pacing) = AdmissionRetryBudget::for_root(&session, owner.root)
        .retry_unavailable(async || {
            detect_parked_command(owner.paced_step(actor, session, direction))
                .await
                .map_err(|_| AdmissionRefusal::Unavailable)
        })
        .await
        .map_err(debug)?;
    assert_eq!(step.disposition, StepDisposition::Moved, "step to x {x}");
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(pacing.ok_or("moved step pacing")?)
        .ok_or("clock")?;
    let runtime = owner.runtime.lock().await;
    assert_eq!(
        runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        MovementLocalPosition { x, y: 0, floor: 7 }
    );
    Ok(())
}

async fn trial_vocations(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<(Vocation, String)> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states.get(&runtime, actor, session).ok_or("spell state")?;
    let vitals = state.vitals();
    assert!(vitals.health <= vitals.max_health && vitals.mana <= vitals.max_mana);
    let live = state.character_facts().vocation;
    drop(states);
    drop(runtime);
    // No build row is the seeded vocationless build.
    let durable: String = sqlx::query_scalar("SELECT vocation FROM game_character_build_state")
        .fetch_optional(&h.pool)
        .await?
        .unwrap_or_else(|| "none".into());
    Ok((live, durable))
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    actor: ExactActorRef,
    session: GameSessionId,
    direction: StepDirection,
    x: i32,
) -> TestResult<(Vocation, String)> {
    move_to_trial_tile(owner, actor, session, direction, x).await?;
    // STEP can acknowledge the translation while its callback is still pending.
    let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    // A callback whose read met a busy database stays pending for the next drain.
    while !within_operation(deadline, owner.settle_step_publications(actor, session)).await? {
        assert!(
            owner.states.step_publications.contains(actor, session)
                && tokio::time::Instant::now() < deadline,
            "committed STEP publication settles at x {x}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    trial_vocations(owner, h, actor, session).await
}

async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_build_receipts WHERE cause='vocation_trial'",
    )
    .fetch_one(&h.pool)
    .await?)
}

fn scenario(legacy: Option<(&'static str, (u16, u64))>) -> TestResult {
    trial_scenario(false, legacy)
}

fn trial_scenario(
    unresolved_training: bool,
    legacy: Option<(&'static str, (u16, u64))>,
) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "dawnport_trial", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = Dependencies::new()?.admitted.world_id;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
        let active = controller.active().ok_or("active generation")?;
        let channel = Dependencies::new()?.admitted.channel_id;
        let (bytes, pins) = trial_row()?;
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
        let combat_room = pin.qualified_room().bundle_view(
            cells.clone(), map.frame_binding_digest(world), map.map_revision_digest(),
            crate::content::NativeEntryStart { x: 1, y: 0, floor: 7 },
        ).ok_or("Dawnport trial combat room")?;
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&combat_room));
        let mut admitted = deps.admitted;
        Box::pin(owner.admit_progression_session(&mut admitted)).await;
        let progression = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        if let Some((vocation, _)) = legacy {
            use crate::durability::character_build::{
                BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
            };
            let formula = active.native_gameplay().and_then(|native| native.training_formula())
                .ok_or("training formula")?;
            let mut fence = owner.current_quest_fence(session).await
                .map_err(|()| "fence read")?.ok_or("fence")?;
            if vocation != "none" {
                let before = DurableBuildState::default();
                let after = convert_vocation(formula, &before, vocation)?;
                h.root.commit_character_build(&authority, &h.node, fence,
                    BuildChangeRequest {
                        occurrence: BuildOccurrence::from_bytes(id(92))?,
                        cause: BuildCause::VocationChoice,
                        before, after, pruned_stance: None,
                    }, formula,
                ).await?;
                fence = owner.current_quest_fence(session).await
                    .map_err(|()| "fence read")?.ok_or("fence")?;
            }
            super::legacy_mana_fixture::training(
                (&h.root, &authority, &h.node), &h.pool, fence,
                BuildOccurrence::from_bytes(id(93))?, formula, (2, 0),
            ).await?;
        }
        // The fixture has no durably activated equipment catalogue (as in the first-vocation
        // case); admit the Character and its vitals through the production first entry.
        owner.active_generation = None;
        admit(&owner, &deps, &request).await?;
        owner.active_generation = Some(active);
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence read")?
            .ok_or("fence")?;
        publish_native_activation(&h, &pin).await?;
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
        assert!(owner.track_restored(
            session,
            actor,
            &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
            fence
        ));
        {
            let runtime = deps.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7
                }
            );
        }
        use StepDirection::{East, West};
        if let Some((_, expected)) = legacy {
            assert_eq!(
                step(&mut owner, &h, actor, session, East, 2).await?,
                (Vocation::Knight, "knight".into())
            );
            let reloaded = h.root.read_character_build_state(&authority, fence.character_id).await?;
            assert_eq!(reloaded.magic(), expected);
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states.get(&runtime, actor, session).ok_or("live Knight")?.character_facts().magic_level,
                u32::from(expected.0),
            );
            drop(states);
            drop(runtime);
            eprintln!("LEGACY_MANA_TRIAL_POSTGRES_CASE_EXECUTED {expected:?}");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if unresolved_training {
            use crate::gameplay_transport::{
                dawnport_trial::{TRIAL_INSTALL_UNRESOLVED, TRIAL_TRAINING_UNRESOLVED},
                paced_movement::STEP_SPITE_RESOLUTION_FAULT,
            };
            let (_, durable) = STEP_SPITE_RESOLUTION_FAULT
                .scope((actor, session, std::cell::Cell::new(false)), async {
                    move_to_trial_tile(&mut owner, actor, session, East, 2).await?;
                    assert!(STEP_SPITE_RESOLUTION_FAULT.with(|(_, _, fired)| fired.get()));
                    trial_vocations(&owner, &h, actor, session).await
                })
                .await?;
            let publication = TRIAL_TRAINING_UNRESOLVED
                .scope(std::cell::Cell::new(true), async {
                    let result = owner.drain_step_publication(actor, session).await;
                    assert!(!TRIAL_TRAINING_UNRESOLVED.with(std::cell::Cell::get));
                    result
                })
                .await;
            assert_eq!(
                publication.err(),
                Some(crate::gameplay_transport::paced_movement::StepDrainError::Unavailable)
            );
            assert_eq!(durable, "none");
            assert_eq!(receipts(&h).await?, 0);
            assert!(
                owner.states.step_publications.contains(actor, session),
                "Unknown training must retain the Dawnport callback on the committed STEP"
            );
            assert!(
                owner
                    .drain_step_publication(actor, session)
                    .await
                    .is_ok_and(|at| at.is_some())
            );
            assert_eq!(receipts(&h).await?, 1);
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, actor, session)
                    .ok_or("spell state")?
                    .character_facts()
                    .vocation,
                Vocation::Knight
            );
            drop(states);
            drop(runtime);
            // A drain that stops after the durable commit still owes the live install.
            let (live, durable) = TRIAL_INSTALL_UNRESOLVED
                .scope(std::cell::Cell::new(true), async {
                    move_to_trial_tile(&mut owner, actor, session, East, 3).await?;
                    let deadline =
                        tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
                    while TRIAL_INSTALL_UNRESOLVED.with(std::cell::Cell::get) {
                        assert!(tokio::time::Instant::now() < deadline, "trial commit");
                        h.root.await_ready().await.map_err(debug)?;
                        let _ = owner.drain_step_publication(actor, session).await;
                    }
                    trial_vocations(&owner, &h, actor, session).await
                })
                .await?;
            assert_eq!((live, durable.as_str()), (Vocation::Knight, "sorcerer"));
            assert!(owner.states.step_publications.contains(actor, session));
            h.root.await_ready().await.map_err(debug)?;
            assert!(owner.settle_step_publications(actor, session).await);
            assert_eq!(
                trial_vocations(&owner, &h, actor, session).await?,
                (Vocation::Sorcerer, "sorcerer".into())
            );
            assert_eq!(receipts(&h).await?, 2);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        // The first step needs no vocation (Crystal tileStep's first-step branch).
        let mut expected = 0;
        for (x, vocation, key) in [
            (2, Vocation::Knight, "knight"),
            (3, Vocation::Sorcerer, "sorcerer"),
            (4, Vocation::Monk, "monk"),
            (5, Vocation::Druid, "druid"),
            (6, Vocation::Paladin, "paladin"),
        ] {
            expected += 1;
            assert_eq!(
                step(&mut owner, &h, actor, session, East, x).await?,
                (vocation, key.into()),
                "trial tile x {x}"
            );
            assert_eq!(receipts(&h).await?, expected);
        }
        // Off the tile and back onto the current vocation's tile changes nothing.
        step(&mut owner, &h, actor, session, East, 7).await?;
        assert_eq!(
            step(&mut owner, &h, actor, session, West, 6).await?,
            (Vocation::Paladin, "paladin".into())
        );
        assert_eq!(receipts(&h).await?, expected);
        // Another trial tile switches back.
        assert_eq!(
            step(&mut owner, &h, actor, session, West, 5).await?,
            (Vocation::Druid, "druid".into())
        );
        assert_eq!(receipts(&h).await?, expected + 1);
        // 98 800 experience is level 20: the next trial tile is refused.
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
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount: ExactI64::new(98_800),
                    context: progression.context.clone(),
                    policy_revision: progression.policy_revision.clone(),
                    reward_revision: progression.reward_revision.clone(),
                    policy: progression.policy.clone(),
                },
            )
            .await
            .map_err(debug)?;
        assert_eq!(
            step(&mut owner, &h, actor, session, West, 4).await?,
            (Vocation::Druid, "druid".into())
        );
        assert_eq!(receipts(&h).await?, expected + 1);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
