use super::TestResult;

use super::arena_match_fixtures::fixture;

use super::fixture::{Harness, debug, id};

#[path = "reaudit_arena_lifecycle/native_wave.rs"]
mod native_wave;
#[path = "reaudit_arena_lifecycle/source.rs"]
mod source_map;

#[derive(Clone, Copy)]
pub(super) enum Physical {
    Standard,
    DeathOccurrence,
    DeathOccurrenceAtDeadline,
    Exploding,
    Grace,
    Source,
    RotationRestart,
    RotationDuringBattle(bool),
    InitialWaveLimit,
    FailedJoin,
    /// The runtime owners stay busy from the durable acceptance until Enter gives up.
    BusyInstall,
    /// The owner of an accepted entry sends nothing more; the battle went on or not.
    LateInstall(bool),
    DelayedObservation,
    PendingCorpseEffects,
    ThreeWaveCommandCatchup,
    SharedLowerWave,
    SomersaultFx,
    NativeWave,
    PublicNativeWave,
    PublicNativeCombat,
    /// Public entry beside another participant's preparing battle, this many tiles east.
    Join(i32),
}

pub(super) fn physical() -> TestResult {
    physical_at(0)
}

pub(super) fn physical_at(starting_wave: u32) -> TestResult {
    physical_context(starting_wave, true, false, Physical::Standard)
}

pub(super) fn physical_unqualified() -> TestResult {
    physical_context(0, false, false, Physical::Standard)
}

pub(super) fn physical_hazards() -> TestResult {
    physical_context(0, true, true, Physical::Standard)
}

async fn persisted_drome_record(
    harness: &Harness,
) -> TestResult<crate::durability::tibiadrome::Record> {
    let body: serde_json::Value = sqlx::query_scalar(
        "SELECT body FROM game_character_tibiadrome WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    Ok(serde_json::from_value(body)?)
}

async fn replay_observed_drome_update(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    observed: &crate::durability::tibiadrome::Record,
) -> TestResult {
    let mut fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "current Drome replay fence")?
        .ok_or("current Drome replay fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    fence.expected_character_revision = slot
        .cursor(owner.root, owner.character)
        .await
        .map_err(debug)?;
    owner
        .root
        .settle_tibiadrome(
            owner.character,
            owner.holder,
            fence,
            crate::durability::tibiadrome::RunUpdate {
                run: observed.run,
                completed: observed.completed,
                level: observed.progress.level,
                ended: !observed.active,
                wave: observed.wave,
            },
        )
        .await
        .map_err(debug)?;
    Ok(())
}

pub(super) fn physical_context(
    starting_wave: u32,
    mechanics_test_context: bool,
    large_hazards: bool,
    case: Physical,
) -> TestResult {
    let exploding = matches!(
        case,
        Physical::Exploding | Physical::PendingCorpseEffects | Physical::RotationRestart
    );
    let grace = matches!(case, Physical::Grace);
    use super::fixture::{debug, id, run};
    use super::{Dependencies, prepare_current_session};
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FirstEntryOutcome;
    use crate::gameplay_transport::spell_premium_coordinator::{
        SpellPremiumCoordinator, purchase_fixture,
    };
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "b22_drome_physical", false, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let funded = true;
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let join = match case {
            Physical::Join(distance) => Some(distance),
            Physical::FailedJoin => Some(3),
            _ => None,
        };
        let public_native = matches!(
            case,
            Physical::PublicNativeWave
                | Physical::PublicNativeCombat
                | Physical::BusyInstall
                | Physical::LateInstall(_)
        ) || join.is_some();
        // The public-wave and join cases use the donor hall. The combat case uses the
        // open arena bundle so line-of-sight remains available to the spell kits.
        let source_hall = join.is_some()
            || matches!(
                case,
                Physical::PublicNativeWave
                    | Physical::Source
                    | Physical::RotationRestart
                    | Physical::BusyInstall
                    | Physical::LateInstall(_)
            );
        let mechanics_test_context = mechanics_test_context && !matches!(case, Physical::Source);
        let unqualified_pool = !mechanics_test_context && !public_native;
        let world = if source_hall {
            source_map::world(deps.admitted.world_id, deps.admitted.channel_id, native)?
        } else {
            let (bytes, pins) = fixture::bundle(native)?;
            let base = crate::map::load(&bytes, &pins).map_err(debug)?;
            crate::map::boot::boot(
                &bytes,
                &crate::map::boot::BootPins {
                    bundle: pins,
                    map_revision: crate::map::overlay::map_revision(&base),
                    start: crate::map::overlay::TilePos {
                        x: 32251,
                        y: 31098,
                        floor: -6,
                    },
                },
                deps.admitted.world_id,
                deps.admitted.channel_id,
                |key| {
                    let index = native.item_index()?;
                    Some(crate::map::facts::ItemDefinition {
                        reference: index.definition_ref("Item", key, "definition-r1")?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                },
            )
            .map_err(debug)?
        };
        let policies = if unqualified_pool {
            let original = native.policies();
            let missing = "oteryn:creature.domestikion";
            let rows: Vec<_> = original
                .policies()
                .iter()
                .filter(|policy| policy.definition_key != missing)
                .map(|policy| policy.as_ref().clone())
                .collect();
            assert_eq!(rows.len() + 1, original.policies().len());
            Some(
                crate::foundation::CompiledCreaturePolicies::from_active_artifact(
                    original.source_digest(),
                    rows,
                )
                .map_err(debug)?,
            )
        } else if matches!(case, Physical::NativeWave) {
            Some(native_wave::fixture_policies(native.policies())?)
        } else {
            None
        };
        let at = if source_hall {
            source_map::ENTRY
        } else {
            let (x, y, floor) = crate::durability::arena_match::donor::KICK;
            crate::foundation::MovementLocalPosition { x, y, floor }
        };
        fixture::runtime_at_generation_with_policies(
            &mut deps, active, &pin, &world, at, 1, policies,
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        {
            let runtime = deps.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .initialize(
                    &runtime,
                    deps.actor,
                    deps.admitted.game_session_id,
                    crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Knight,
                        magic_level: 0,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now(),
                )
                .ok_or("player spell initialization")?;
        }
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let mut admitted = deps.admitted;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        deps.bind_lease(admitted.item_fence.ok_or("arena session fence")?)
            .await?;
        let mut supported = vec![4, 6, 17, 170];
        if matches!(
            case,
            Physical::DeathOccurrence | Physical::DeathOccurrenceAtDeadline
        ) {
            supported.push(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1);
        }
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &supported,
        )
        .ok_or("capability selection")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(world.frame_binding_digest(deps.admitted.world_id).as_slice()).execute(&harness.pool).await?;
        let coins = if funded {
            "oteryn:item.tibia.i3043"
        } else {
            "oteryn:item.tibia.i3035"
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &[(coins, 2)]).await?;
        fixture::equip_sword(&harness).await?;
        owner.admit_progression_session(&mut admitted).await;
        assert!(
            owner
                .progression_binding(admitted.game_session_id)
                .is_some(),
            "production progression binding"
        );
        fixture::train_character(&owner, admitted.game_session_id).await?;
        let build = harness
            .root
            .read_character_build_state(
                &authority,
                admitted.item_fence.ok_or("fence")?.character_id,
            )
            .await?;
        {
            let runtime = deps.runtime.lock().await;
            assert!(owner.states.spell_states.lock().await.load_owned_build(
                &runtime,
                deps.actor,
                admitted.game_session_id,
                &build
            ));
        }

        let session = admitted.game_session_id;
        let binding = owner
            .progression_binding(session)
            .ok_or("progression binding")?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        owner
            .root
            .commit_character_experience(
                &authority,
                owner.holder,
                fence,
                ExperienceAwardRequest {
                    occurrence: ExperienceRewardOccurrence::from_bytes(id(91)).map_err(debug)?,
                    amount: oteryn_simulation_determinism::ExactI64::new(27_393_800),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                    policy: binding.policy.clone(),
                },
            )
            .await
            .map_err(debug)?;
        let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium = SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(harness.root.clone()),
        );
        owner.premium_coordinator = Some(&premium);
        owner.admit_premium(id(40), session);
        assert!(owner.session_premium_gate(session).await.premium_current());
        let crate::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
            facts, ..
        } = crate::gameplay_transport::spell_character_facts::load_character_cast_facts(
            &harness.root,
            &authority,
            fence.character_id,
        )
        .await
        else {
            return Err("cast facts".into());
        };
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, session)
                .ok_or("player")?;
            let full = (facts.max_health, facts.max_mana);
            *state = state
                .after_level_up(facts)
                .ok_or("level-up vitals successor")?;
            if large_hazards {
                // The receipt case advances owner time with full vitals from the real build.
                state.restore_saved_vitals(full.0, full.1);
            } else {
                state.restore_saved_vitals(200, 100);
            }
        }
        let xp_before = owner
            .root
            .read_character_progression(&authority, fence.character_id)
            .await?
            .ok_or("progression")?
            .total_experience;
        if starting_wave != 0 {
            let now: i64 =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                    .fetch_one(&harness.pool)
                    .await?;
            let seeded = crate::durability::tibiadrome::Record {
                progress: crate::durability::tibiadrome::Progress {
                    rotation: u32::try_from(now)? / crate::durability::tibiadrome::ROTATION_SECONDS,
                    start: starting_wave,
                    ..Default::default()
                },
                ..Default::default()
            };
            sqlx::query("INSERT INTO game_character_tibiadrome(character_id,body) VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT(character_id) DO UPDATE SET body=EXCLUDED.body")
                .bind(id(41).as_slice()).bind(serde_json::to_value(seeded)?).execute(&harness.pool).await?;
        }
        if mechanics_test_context {
            owner
                .states
                .tibiadrome
                .mechanics_test_context
                .store(mechanics_test_context, std::sync::atomic::Ordering::Release);
            owner
                .states
                .tibiadrome
                .mechanics_test_hazards
                .store(large_hazards, std::sync::atomic::Ordering::Release);
            owner.states.tibiadrome.mechanics_test_native_pool.store(
                matches!(case, Physical::NativeWave),
                std::sync::atomic::Ordering::Release,
            );
        }
        let refusal_before = if unqualified_pool {
            let physical = {
                let runtime = deps.runtime.lock().await;
                (
                    runtime.read_actor_position(deps.actor).map_err(debug)?,
                    runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .map(|creature| creature.actor)
                        .collect::<Vec<_>>(),
                )
            };
            let backpack = owner
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?;
            let fees: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns")
                .fetch_one(&harness.pool)
                .await?;
            Some((physical, backpack, fees))
        } else {
            None
        };
        if matches!(case, Physical::BusyInstall) {
            return assert_busy_install(&owner, &mut admitted, None).await;
        }
        if let Physical::LateInstall(moved_on) = case {
            return assert_busy_install(&owner, &mut admitted, Some(moved_on)).await;
        }
        if let Some(distance) = join {
            return assert_join_distance(
                &owner,
                &mut admitted,
                distance,
                matches!(case, Physical::FailedJoin).then_some(&harness),
            )
            .await;
        }
        let entered = drome_exchange(
            &owner,
            &mut admitted,
            oteryn_protocol_oteryn::arena::DromeAction::Enter,
        )
        .await?;
        if let Some(((position, creatures), backpack, fees)) = refusal_before {
            assert_eq!(
                (entered.disposition, entered.phase, entered.wave),
                (6, 0, 0),
                "a source hall or Svargrond profiles alone cannot qualify a native Drome pool"
            );
            {
                let runtime = deps.runtime.lock().await;
                assert!(!runtime.is_tibiadrome(deps.actor));
                assert_eq!(
                    runtime.read_actor_position(deps.actor).map_err(debug)?,
                    position
                );
                assert_eq!(
                    runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .map(|creature| creature.actor)
                        .collect::<Vec<_>>(),
                    creatures,
                    "refused entry cannot admit replacement native opponents"
                );
            }
            assert_eq!(
                owner
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await?,
                backpack,
                "refused entry preserves every carried item and quantity"
            );
            let after_fees: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_fee_burns")
                .fetch_one(&harness.pool)
                .await?;
            assert_eq!(after_fees, fees, "refused entry cannot charge an arena fee");
            return Ok(());
        }
        if matches!(case, Physical::InitialWaveLimit) {
            use crate::durability::tibiadrome::MAX_WAVE;
            assert_eq!((entered.phase, entered.wave), (1, MAX_WAVE - 1));
            assert!(deps.runtime.lock().await.is_tibiadrome(deps.actor));
            // Observe clears in a lower shared wave with a personal start near the cap.
            for (clears, background) in [(10, false), (11, true)] {
                {
                    let live = owner
                        .states
                        .tibiadrome
                        .live
                        .lock()
                        .map_err(|_| "live battle")?;
                    let mut battle = live
                        .get(&session)
                        .ok_or("active participant")?
                        .battle
                        .lock()
                        .map_err(|_| "active battle")?;
                    battle.wave = clears;
                    battle.completed = clears - 1;
                    battle.clears = clears;
                }
                if background {
                    assert!(owner.drome_sync(session, false).await);
                } else {
                    drome_exchange(
                        &owner,
                        &mut admitted,
                        oteryn_protocol_oteryn::arena::DromeAction::Status,
                    )
                    .await?;
                }
                let settled = persisted_drome_record(&harness).await?;
                assert_eq!(
                    (settled.completed, settled.progress.start),
                    (clears, MAX_WAVE)
                );
            }
            return Ok(());
        }
        assert_eq!(
            (entered.disposition, entered.phase, entered.wave),
            (1, 1, starting_wave)
        );
        assert_eq!(
            drome_exchange(
                &owner,
                &mut admitted,
                oteryn_protocol_oteryn::arena::DromeAction::Status
            )
            .await?
            .level,
            0,
            "no client-authored kills"
        );
        let before_clears = if matches!(case, Physical::ThreeWaveCommandCatchup) {
            let observed = persisted_drome_record(&harness).await?;
            assert!(observed.active);
            assert_eq!((observed.completed, observed.progress.level), (0, 0));
            Some(observed)
        } else {
            None
        };
        if matches!(case, Physical::SharedLowerWave) {
            // A higher-start participant can join an existing wave-zero run.
            // Seed only that personal predecessor; all clears below still
            // require the actual admitted native opponents and lethal receipts.
            let mut joined = persisted_drome_record(&harness).await?;
            assert_eq!(
                (joined.wave, joined.completed, joined.progress.start),
                (0, 0, 0)
            );
            joined.progress.start = 10;
            joined.progress.lifetime_levels = Some(20);
            let updated = sqlx::query(
                "UPDATE game_character_tibiadrome SET body=$2 WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .bind(serde_json::to_value(joined)?)
            .execute(&harness.pool)
            .await?;
            assert_eq!(updated.rows_affected(), 1);
        }
        if public_native {
            return assert_public_native_wave(
                &owner,
                &mut admitted,
                &harness,
                entered,
                matches!(case, Physical::PublicNativeCombat),
            )
            .await;
        }
        let wave_start = std::time::Instant::now() + std::time::Duration::from_secs(9);
        {
            let mut runtime = deps.runtime.lock().await;
            crate::gameplay_transport::tibiadrome::tick_at(&owner, &mut runtime, wave_start);
        }
        if matches!(
            case,
            Physical::DeathOccurrence | Physical::DeathOccurrenceAtDeadline
        ) {
            observe_drome_death(
                &owner,
                admitted,
                deps.actor,
                matches!(case, Physical::DeathOccurrenceAtDeadline).then_some(wave_start),
            )
            .await?;
            let receipts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(receipts, 0);
            eprintln!("DROME_DEATH_OCCURRENCE_EXECUTED");
            return Ok(());
        }
        if large_hazards {
            return super::srx3_drome_hazards_fixtures::large_hazards_receipt(
                &mut owner,
                &mut admitted,
                &harness,
            )
            .await;
        }
        let mut panel = oteryn_dev_client::client_ui::arena::ArenaPanel {
            selected: true,
            ..Default::default()
        };
        let request = oteryn_dev_client::client_ui::arena::request(
            &mut panel,
            oteryn_dev_client::client_ui::arena::Intent::Action(
                oteryn_protocol_oteryn::arena::ArenaAction::Drome(
                    oteryn_protocol_oteryn::arena::DromeAction::Status,
                ),
            ),
        )
        .ok_or("native phase refresh")?;
        let command_id = admitted.continuity.next_command_id;
        let (status, payload) = super::guild_wire_fixtures::exchange(
            &owner,
            &mut admitted,
            command_id,
            request.kind,
            &request.payload,
        )
        .await?;
        assert!(oteryn_dev_client::client_ui::arena::apply_result(
            &mut panel,
            &oteryn_dev_client::client_runtime::raw_feature::GatedCommandResult {
                command_id,
                status,
                server_sequence: 1,
                payload,
            },
        ));
        assert_eq!(panel.drome.ok_or("decoded native combat phase")?.phase, 2);
        assert!(oteryn_dev_client::client_ui::arena::panel_text(&panel).contains("Fighting: wave"));
        let targets: Vec<_> = {
            let runtime = deps.runtime.lock().await;
            runtime
                .visible_entities()
                .creatures
                .iter()
                .filter(|c| runtime.is_tibiadrome(c.actor))
                .map(|c| c.actor)
                .collect()
        };
        assert_eq!(targets.len(), 4);
        if let Physical::RotationDuringBattle(background) = case {
            let before = persisted_drome_record(&harness).await?;
            use crate::durability::tibiadrome::ROTATION_SECONDS;
            harness.root.set_test_quest_clock(i64::from(
                (before.progress.rotation + 1) * ROTATION_SECONDS,
            ))?;
            if background {
                {
                    let live = owner
                        .states
                        .tibiadrome
                        .live
                        .lock()
                        .map_err(|_| "live battle")?;
                    let mut battle = live
                        .get(&session)
                        .ok_or("active participant")?
                        .battle
                        .lock()
                        .map_err(|_| "active battle")?;
                    battle.clears = 1;
                    battle.completed = battle.wave;
                }
                let reserved = owner.states.spell_states.lock().await;
                assert!(!owner.drome_sync(session, false).await);
                assert!(targets.iter().all(|target| {
                    deps.runtime
                        .try_lock()
                        .is_ok_and(|runtime| runtime.read_actor_position(*target).is_err())
                }));
                drop(reserved);
            }
            let status = drome_exchange(
                &owner,
                &mut admitted,
                oteryn_protocol_oteryn::arena::DromeAction::Status,
            )
            .await?;
            assert_eq!((status.phase, status.cooldown), (0, 3600));
            let after = persisted_drome_record(&harness).await?;
            assert_eq!(after.progress.start, starting_wave - 10);
            let runtime = deps.runtime.lock().await;
            assert!(!runtime.is_tibiadrome(deps.actor));
            assert!(
                targets
                    .iter()
                    .all(|target| runtime.read_actor_position(*target).is_err())
            );
            return Ok(());
        }
        if matches!(case, Physical::NativeWave) {
            let runtime = deps.runtime.lock().await;
            return native_wave::assert_wave(&runtime, &targets, starting_wave);
        }
        if matches!(case, Physical::SomersaultFx) {
            // The existing admitted physical fixture has a sealed ModifierOwner.
            // This exercises its real draw and pending-effect consumer, not a raw
            // Teleport effect or a second modifier engine.
            {
                let mut runtime = deps.runtime.lock().await;
                owner
                    .states
                    .tibiadrome
                    .test_somersault(&mut runtime, session)?;
            }
            let actor = *targets.first().ok_or("actual admitted Drome opponent")?;
            let baseline = world
                .facts()
                .movement_effects_since(0)
                .last()
                .map_or(0, |entry| entry.0);
            let mut observed = None;
            for _ in 0..256 {
                let mut runtime = deps.runtime.lock().await;
                let before = runtime.read_actor_position(actor).map_err(debug)?;
                crate::gameplay_transport::tibiadrome::modifiers::melee(
                    &owner,
                    &mut runtime,
                    actor,
                );
                crate::gameplay_transport::tibiadrome::tick(&owner, &mut runtime);
                let after = runtime.read_actor_position(actor).map_err(debug)?;
                if before.position() != after.position() {
                    observed = Some((
                        owner
                            .wire_observation(&runtime, before.position())
                            .ok_or("Somersault source frame")?
                            .actor_position,
                        owner
                            .wire_observation(&runtime, after.position())
                            .ok_or("Somersault destination frame")?
                            .actor_position,
                    ));
                    break;
                }
            }
            let (from, to) = observed.ok_or("real sealed Somersault draw must commit movement")?;
            assert_ne!(
                from, to,
                "cue assertion requires actual committed translation"
            );
            let effects: Vec<_> = world
                .facts()
                .movement_effects_since(baseline)
                .into_iter()
                .filter(|(_, _, effect)| *effect == 11)
                .map(|(_, at, _)| (i32::from(at.x), i32::from(at.y), i16::from(at.floor)))
                .collect();
            assert_eq!(
                effects,
                vec![(from.x, from.y, from.floor), (to.x, to.y, to.floor)],
                "one committed sealed Somersault must publish effect11 at actual origin and destination"
            );
        }

        if matches!(case, Physical::ThreeWaveCommandCatchup) {
            let mut runtime = deps.runtime.lock().await;
            owner
                .states
                .tibiadrome
                .test_somersault(&mut runtime, session)?;
        }
        if exploding {
            let mut runtime = deps.runtime.lock().await;
            owner
                .states
                .tibiadrome
                .test_exploding_corpses(&mut runtime, session)?;
            assert!(runtime.permits_tibiadrome_health_loss(deps.actor, 25));
            let before = runtime.read_actor_position(deps.actor).map_err(debug)?;
            let origin = before.position();
            let other = crate::foundation::GameSessionId::decode(&id(94)).map_err(debug)?;
            assert!(
                runtime
                    .return_tibiadrome_player(deps.actor, other, before, origin)
                    .is_err(),
                "a terminal arena return cannot borrow another session"
            );
            assert_eq!(
                runtime
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                origin
            );
            runtime
                .relocate_arena_player(deps.actor, session, before, origin)
                .map_err(debug)?;
            assert!(
                runtime
                    .return_tibiadrome_player(deps.actor, session, before, origin)
                    .is_err(),
                "a terminal arena return compares the current position revision"
            );
            assert!(runtime.is_tibiadrome(deps.actor));
        }
        {
            let mut runtime = deps.runtime.lock().await;
            for target in &targets {
                // ARENA1 A4 / ARENA1-RL-20: round(base_hit * 1.039^wave).
                // These actors were spawned and scaled by the production Drome tick.
                assert_eq!(
                    runtime
                        .encounter_source_damage(*target, 1_000, 0)
                        .map_err(debug)?,
                    (
                        if starting_wave == 0 {
                            1_000
                        } else {
                            92_907_061
                        },
                        false
                    ),
                    "spawned wave must use its accepted source scaling"
                );
                let before = runtime.companion_snapshot(*target).map_err(debug)?;
                let base = runtime
                    .companion_policy(&before.state.policy.definition_key)
                    .map_err(debug)?;
                if starting_wave == 0 {
                    assert_eq!(before.maximum_health, base.maximum_health);
                }
                assert!(runtime.scale_tibiadrome_opponent(*target, 301).is_err());
                assert_eq!(
                    runtime.companion_snapshot(*target).map_err(debug)?,
                    before,
                    "out-of-range waves cannot mutate a live opponent"
                );
                for (wave, expected) in [
                    (0, 1_000),
                    (1, 1_039),
                    (10, 1_466),
                    (100, 45_873),
                    (300, 96_530_436),
                ] {
                    runtime
                        .scale_tibiadrome_opponent(*target, wave)
                        .map_err(debug)?;
                    assert_eq!(
                        runtime
                            .encounter_source_damage(*target, 1_000, 0)
                            .map_err(debug)?,
                        (expected, false)
                    );
                    if wave == 1 {
                        assert_eq!(
                            runtime
                                .companion_snapshot(*target)
                                .map_err(debug)?
                                .maximum_health,
                            (base.maximum_health * 1_039 + 500) / 1_000
                        );
                    }
                }
                runtime
                    .scale_tibiadrome_opponent(*target, starting_wave)
                    .map_err(debug)?;
                assert_eq!(
                    runtime.companion_snapshot(*target).map_err(debug)?,
                    before,
                    "scaling is based on the admitted profile, never the previous scaled HP"
                );
            }
        }
        {
            let mut runtime = deps.runtime.lock().await;
            let outsider_session =
                crate::foundation::GameSessionId::decode(&id(93)).map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(outsider_session)
                .map_err(debug)?;
            let outsider = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_first_entry_position(outsider)
                .map_err(debug)?;
            let visible = runtime.visible_entities();
            let target = *targets.first().ok_or("Drome opponent")?;
            let generation = visible
                .creatures
                .iter()
                .find(|c| c.actor == target)
                .ok_or("visible opponent")?
                .generation;
            let reference = oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: target.placement_identity(),
                generation,
            };
            let mut attack = owner.states.attack.lock().await;
            let room = owner.rooms().gate_monster_ai();
            assert_ne!(
                attack.set_target(
                    &runtime,
                    room,
                    outsider,
                    outsider_session,
                    owner.owner_now(),
                    Some(reference),
                    77
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
                "outsiders cannot clear another group's waves"
            );
            runtime.set_tibiadrome(outsider, true).map_err(debug)?;
            assert_eq!(
                attack.set_target(
                    &runtime,
                    room,
                    outsider,
                    outsider_session,
                    owner.owner_now(),
                    Some(reference),
                    78
                ),
                oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
                "the same physical target is legal for a participant"
            );
            runtime.remove_test_actor(outsider).map_err(debug)?;
        }
        let defeated_targets = targets.clone();
        for (index, target) in targets.into_iter().enumerate() {
            if starting_wave == 0 {
                fixture::fight(&mut owner, &mut admitted, deps.actor, target).await?;
            } else {
                use crate::foundation::runtime_actor_spell_types::{
                    OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
                };
                let mut runtime = deps.runtime.lock().await;
                let now = owner.owner_now();
                let batch = OwnerCombatBatch {
                    caster: deps.actor,
                    attacker: crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    current_lease_generation: fence.character_lease_generation,
                    command: crate::foundation::CommandRef::new(
                        session,
                        crate::foundation::CommandId::new(900 + u64::from(target.actor_local_id()))
                            .map_err(debug)?,
                    ),
                    occurrence: SpellOccurrenceBinding {
                        id: "srx3:drome-ceiling-lethal".into(),
                        revisions: ["r1", "r1", "r1", "r1", "r1"].map(str::to_owned),
                    },
                    binding: b"srx3-drome-ceiling-lethal".to_vec(),
                    anchor: None,
                    now_us: Some(now),
                    now_ms: now.get() / 1_000,
                    effects: vec![OwnerCombatEffect {
                        target,
                        sub_ordinal: 0,
                        change: OwnerCombatChange::Damage {
                            target_atom: runtime
                                .creature_spell_target_atom(target)
                                .map_err(debug)?,
                            magnitude: runtime.companion_snapshot(target).map_err(debug)?.health,
                        },
                    }],
                    deferred: None,
                };
                let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
                let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
                assert!(receipt.applied);
                assert_eq!(
                    receipt.effects[0]
                        .health
                        .ok_or("actual canonical lethal HP receipt")?
                        .health_after,
                    0,
                    "the real canonical batch must actually kill the scaled opponent"
                );
                let mut death = runtime.borrow_combat_death();
                let lethal = death.committed_lethal_receipt(target).map_err(debug)?;
                death.project_committed_lethal(lethal).map_err(debug)?;
            }
            if exploding && index == 0 {
                let mut runtime = deps.runtime.lock().await;
                let (_, corpse) = runtime
                    .borrow_combat_death()
                    .projected_death(target)
                    .map_err(debug)?;
                let before = runtime.read_actor_position(deps.actor).map_err(debug)?;
                runtime
                    .relocate_arena_player(deps.actor, session, before, corpse)
                    .map_err(debug)?;
                let health = owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get(&runtime, deps.actor, session)
                    .ok_or("Drome participant")?
                    .vitals()
                    .health;
                crate::gameplay_transport::tibiadrome::tick(&owner, &mut runtime);
                let after = owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get(&runtime, deps.actor, session)
                    .ok_or("Drome participant")?
                    .vitals()
                    .health;
                assert_eq!(
                    after,
                    health - health / 4,
                    "Exploding Corpses takes 25% of CURRENT health"
                );
                crate::gameplay_transport::tibiadrome::tick(&owner, &mut runtime);
                assert_eq!(
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .get(&runtime, deps.actor, session)
                        .ok_or("Drome participant")?
                        .vitals()
                        .health,
                    after,
                    "a retained native death cannot explode twice"
                );
            }
        }
        if matches!(case, Physical::ThreeWaveCommandCatchup) {
            // Manual combat.md:264: each of three actual waves increases the
            // starting level once even when command settlement catches up later.
            for wave in 2_u32..=3 {
                let observed = std::time::Instant::now()
                    + std::time::Duration::from_secs(u64::from(wave) * 20);
                let targets: Vec<_> = {
                    let mut runtime = deps.runtime.lock().await;
                    crate::gameplay_transport::tibiadrome::tick_at(&owner, &mut runtime, observed);
                    crate::gameplay_transport::tibiadrome::tick_at(
                        &owner,
                        &mut runtime,
                        observed + std::time::Duration::from_secs(9),
                    );
                    runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .filter(|creature| runtime.is_tibiadrome(creature.actor))
                        .map(|creature| creature.actor)
                        .collect()
                };
                assert_eq!(targets.len(), 4, "native next-wave spawning");
                {
                    let mut runtime = deps.runtime.lock().await;
                    owner
                        .states
                        .tibiadrome
                        .test_somersault(&mut runtime, session)?;
                }
                for target in targets {
                    fixture::fight(&mut owner, &mut admitted, deps.actor, target).await?;
                }
            }
            {
                let mut runtime = deps.runtime.lock().await;
                crate::gameplay_transport::tibiadrome::tick_at(
                    &owner,
                    &mut runtime,
                    std::time::Instant::now() + std::time::Duration::from_secs(80),
                );
            }
            // Deliberately use the real native command before drome_sync, so
            // its separate catch-up owner must observe all three native clears.
            let caught_up = drome_exchange(
                &owner,
                &mut admitted,
                oteryn_protocol_oteryn::arena::DromeAction::Status,
            )
            .await?;
            assert_eq!(
                (caught_up.level, caught_up.start),
                (3, 3),
                "three native victories grant three starting levels, not five"
            );
            let waves:i64=sqlx::query_scalar("SELECT (body->'progress'->>'waves')::bigint FROM game_character_tibiadrome WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(waves, 3);
            let latest = persisted_drome_record(&harness).await?;
            assert_eq!(latest.progress.lifetime_levels, Some(3));
            let earlier = before_clears
                .as_ref()
                .ok_or("actual pre-clear Drome snapshot")?;
            assert!(latest.active);
            assert_eq!(earlier.run, latest.run);
            assert!(earlier.completed < latest.completed);
            assert!(earlier.wave < latest.wave);
            replay_observed_drome_update(&owner, session, earlier).await?;
            assert_eq!(
                persisted_drome_record(&harness).await?,
                latest,
                "an older cadence observation cannot rewind the wave or duplicate credit"
            );
        }
        if matches!(case, Physical::PendingCorpseEffects) {
            // Manual combat.md:255,264: native defeat earns the wave even
            // while the canonical HP owner temporarily reserves corpse effects.
            let reserved = owner.states.spell_states.lock().await;
            for _ in 0..2 {
                assert!(owner.drome_sync(session, false).await);
                let progress: (i64,i64) = sqlx::query_as("SELECT (body->'progress'->>'level')::bigint,(body->'progress'->>'waves')::bigint FROM game_character_tibiadrome WHERE character_id=encode($1,'hex')::uuid")
                    .bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
                assert_eq!(
                    progress,
                    (1, 1),
                    "one native victory must settle once before corpse effects can acquire their owner"
                );
                let runtime = deps.runtime.lock().await;
                assert!(
                    defeated_targets
                        .iter()
                        .all(|target| runtime.read_actor_position(*target).is_ok()),
                    "retain corpse actors until their effects resolve; do not advance physical spawning"
                );
            }
            drop(reserved);
        }
        if matches!(case, Physical::DelayedObservation) {
            // Native lethal receipts retain their real owner timestamps; only
            // the observer is delayed past this wave's 120-second deadline.
            owner.clock_origin -= std::time::Duration::from_secs(121);
            let mut runtime = deps.runtime.lock().await;
            crate::gameplay_transport::tibiadrome::tick_at(
                &owner,
                &mut runtime,
                std::time::Instant::now() + std::time::Duration::from_secs(131),
            );
        }
        assert!(owner.drome_sync(session, false).await);
        if matches!(case, Physical::SharedLowerWave) {
            let settled = persisted_drome_record(&harness).await?;
            assert_eq!(
                settled.wave, 1,
                "cadence persists the next physical wave before a client status refresh"
            );
            assert_eq!(
                (
                    settled.progress.start,
                    settled.progress.level,
                    settled.completed
                ),
                (11, 1, 1),
                "cadence awards the native clear on top of the higher personal start"
            );
            assert_eq!(
                (settled.progress.waves, settled.progress.lifetime_levels),
                (1, Some(21))
            );
            assert!(owner.drome_sync(session, false).await);
            assert_eq!(persisted_drome_record(&harness).await?, settled);
        }
        let status = drome_exchange(
            &owner,
            &mut admitted,
            oteryn_protocol_oteryn::arena::DromeAction::Status,
        )
        .await?;
        if starting_wave == 299 {
            assert_eq!(
                (status.level, status.start, status.wave, status.phase),
                (300, 295, 300, 0)
            );
            assert!(status.cooldown > 0);
            let terminal = persisted_drome_record(&harness).await?;
            assert!(!terminal.active);
            assert_eq!(
                (terminal.wave, terminal.progress.level),
                (status.wave, status.level)
            );
            replay_observed_drome_update(&owner, session, &terminal).await?;
            assert_eq!(
                persisted_drome_record(&harness).await?,
                terminal,
                "terminal replay cannot extend cooldown or award credit again"
            );
            let runtime = deps.runtime.lock().await;
            assert!(
                !runtime
                    .visible_entities()
                    .creatures
                    .iter()
                    .any(|c| runtime.is_tibiadrome(c.actor))
            );
            return Ok(());
        }
        let expected = if matches!(case, Physical::ThreeWaveCommandCatchup) {
            3
        } else {
            1
        };
        if matches!(case, Physical::SharedLowerWave) {
            assert_eq!((status.level, status.start), (1, 11));
        } else {
            assert_eq!((status.level, status.start), (expected, expected));
        }
        if expected == 1 && !matches!(case, Physical::SharedLowerWave) {
            super::srx3_drome_fixtures::lifetime_highscore_job(
                std::sync::Arc::new(harness.root.clone()),
                &harness.pool,
                deps.admitted.world_id,
                fence.character_id,
            )
            .await?;
        }
        assert_eq!(
            owner
                .root
                .read_character_progression(&authority, fence.character_id)
                .await?
                .ok_or("progression")?
                .total_experience,
            xp_before,
            "Drome kills award no experience"
        );
        if grace {
            // Expire the actual combat-owner in-fight clock before expiry; the
            // newly applied modifier must still be live at the condition save.
            owner.clock_origin -= std::time::Duration::from_secs(61);
            {
                let runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let next = states
                    .get(&runtime, deps.actor, session)
                    .ok_or("Drome player")?
                    .try_after_drome_status(
                        crate::spell::cast::DromeStatus::Root,
                        owner.owner_now().get(),
                    )
                    .map_err(debug)?;
                assert!(states.commit(&runtime, deps.actor, session, next));
            }
            let deadline: i64 =
                sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint-1")
                    .fetch_one(&harness.pool)
                    .await?;
            sqlx::query("UPDATE game_durability_reconnect_sessions SET session_state=1,current_transport_ref=NULL,control_loss_epoch=1,predecessor_generation=current_generation,original_grace_deadline=$1 WHERE game_session_id=encode($2,'hex')::uuid")
                .bind(deadline).bind(session.as_bytes().as_slice()).execute(&harness.pool).await?;
            deps.runtime
                .lock()
                .await
                .record_control_loss(
                    deps.actor,
                    session,
                    crate::foundation::ControlLossMark {
                        epoch: 1,
                        grace_deadline: deadline,
                    },
                )
                .map_err(debug)?;
            assert_eq!(
                tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    owner.release_after_grace(admitted)
                )
                .await?,
                crate::gameplay_transport::connection::GraceExpiryResult::Released
            );
            let snapshot: Option<serde_json::Value> = sqlx::query_scalar("SELECT snapshot FROM game_character_condition_snapshots WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&harness.pool).await?;
            assert!(
                !snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.to_string().contains("drome.")),
                "temporary Drome effects must not survive grace expiry"
            );
            let stored: serde_json::Value = sqlx::query_scalar("SELECT body FROM game_character_tibiadrome WHERE character_id=encode($1,'hex')::uuid")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(stored.get("active"), Some(&serde_json::Value::Bool(false)));
            return Ok(());
        }
        let death = {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .apply_creature_damage_native(
                    &runtime,
                    deps.actor,
                    session,
                    u32::MAX,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("lethal Drome hit")?;
            states
                .player_death(&runtime, deps.actor, session)
                .ok_or("Drome death")?
        };
        let (_, vitals) = owner
            .respawn_after_death(deps.actor, session, death)
            .await
            .ok_or("arena return")?;
        assert_eq!((vitals.health, vitals.mana), (200, 100));
        assert!(owner.drome_sync(session, true).await);
        let deaths:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(
            deaths, 0,
            "Drome death never enters XP/skill/item/blessing loss"
        );
        let next = drome_exchange(
            &owner,
            &mut admitted,
            oteryn_protocol_oteryn::arena::DromeAction::Enter,
        )
        .await?;
        assert_eq!(next.disposition, 4);
        assert!(next.cooldown > 0);
        if matches!(case, Physical::RotationRestart) {
            use crate::gameplay_transport::connection::FreshAdmissionAuthority;
            use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction, DromeAction};

            assert_eq!(status.rank, 1, "the actual wave clear enters the rankings");
            {
                let runtime = deps.runtime.lock().await;
                assert_eq!(
                    runtime
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    source_map::ENTRY,
                );
                assert!(!runtime.is_tibiadrome(deps.actor));
                assert!(
                    runtime
                        .visible_entities()
                        .creatures
                        .iter()
                        .all(|creature| { !runtime.is_tibiadrome(creature.actor) }),
                    "defeat must remove the practice opponents"
                );
            }
            let mut settled = persisted_drome_record(&harness).await?;
            assert!(!settled.active);
            assert_eq!((settled.progress.level, settled.progress.waves), (1, 1));
            let current_rotation = settled.progress.rotation;
            settled.progress.rotation = current_rotation.checked_sub(1).ok_or("prior rotation")?;
            // Age the real score and matching progress into the previous rotation
            // without advancing PostgreSQL's wall clock. No scores or awards are seeded.
            let mut tx = harness.pool.begin().await?;
            let moved = sqlx::query(
                "UPDATE game_tibiadrome_scores SET rotation=$2 WHERE character_id=encode($1,'hex')::uuid AND rotation=$3 AND level=1",
            )
            .bind(id(41).as_slice())
            .bind(i64::from(settled.progress.rotation))
            .bind(i64::from(current_rotation))
            .execute(&mut *tx)
            .await?;
            assert_eq!(moved.rows_affected(), 1);
            sqlx::query(
                "UPDATE game_character_tibiadrome SET body=$2 WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .bind(serde_json::to_value(&settled)?)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;

            // Rebuild the Channel runtime and dispatch state against the same durable session.
            drop(owner);
            let mut restarted = Dependencies::new()?;
            fixture::runtime_at(&mut restarted, active, &pin, &world, source_map::ENTRY)?;
            admitted.runtime_actor = Some(restarted.actor);
            let mut owner = restarted.owner(&harness, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            let claim = wire::encode_match_request(ArenaAction::Drome(DromeAction::ClaimPotion))
                .map_err(debug)?;
            let claim_id = admitted.continuity.next_command_id;
            // The fresh Channel has no per-connection ingress queue. Invoke the
            // arena command owner with the retained durable session and next id.
            let bytes = owner
                .arena_match_command(admitted, claim_id, &claim)
                .await
                .ok_or("Drome potion claim after restart")?;
            let reward = wire::DromeResult::decode(&bytes).map_err(debug)?;
            assert_eq!(
                (
                    reward.disposition,
                    reward.level,
                    reward.points,
                    reward.potions
                ),
                (1, 0, 10, 2),
                "the first reward command after rollover must include settled rotation points"
            );
            let replay = owner
                .arena_match_command(admitted, claim_id, &claim)
                .await
                .ok_or("persisted Drome reward reply")?;
            assert_eq!(replay, bytes);
            let award: (i64, i32, i32) = sqlx::query_as(
                "SELECT rank,potions,claimed FROM game_tibiadrome_awards WHERE character_id=encode($1,'hex')::uuid AND rotation=$2",
            )
            .bind(id(41).as_slice())
            .bind(i64::from(settled.progress.rotation))
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(award, (1, 3, 1));
            let minted: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key BETWEEN 'oteryn:item.tibia.i36723' AND 'oteryn:item.tibia.i36742'",
            )
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(minted, 1);
            let receipt: Vec<u8> = sqlx::query_scalar(
                "SELECT d.reply FROM game_tibiadrome_receipts d JOIN game_reward_claim_mint_receipts m USING(game_session_id,command_id) WHERE d.game_session_id=encode($1,'hex')::uuid AND d.command_id=$2::text::numeric",
            )
            .bind(session.as_bytes().as_slice())
            .bind(claim_id.to_string())
            .fetch_one(&harness.pool)
            .await?;
            assert_eq!(receipt, bytes);
            assert_eq!(persisted_drome_record(&harness).await?.progress.points, 10);
        }
        Ok(())
    })
}

async fn assert_public_native_wave(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    harness: &Harness,
    entered: oteryn_protocol_oteryn::arena::DromeResult,
    exercise_combat: bool,
) -> TestResult {
    use crate::durability::tibiadrome::{PREPARATION_SECONDS, ROTATION_SECONDS, monster_count};
    use oteryn_gameplay_entities::runtime_actor_carrier::tibiadrome_modifiers::{
        DromeModifier, drome_rotation_modifiers,
    };
    use oteryn_protocol_oteryn::arena as wire;

    let rotation = (entered.rotation_ends / ROTATION_SECONDS)
        .checked_sub(1)
        .ok_or("active rotation boundary")?;
    let selection = drome_rotation_modifiers(rotation);
    let expected = selection.map(|modifier| match modifier {
        DromeModifier::Somersault => 1,
        DromeModifier::GoingDownWithMe => 2,
        DromeModifier::ExplodingCorpses => 3,
        DromeModifier::ThatEscalatedQuickly => 4,
        DromeModifier::TheFloorIsLava => 5,
        DromeModifier::BeamMeUp => 6,
        DromeModifier::TankedUp => 7,
        DromeModifier::SownSorrow => 8,
        DromeModifier::BadRoots => 9,
    });
    let payload = wire::encode_match_request(wire::ArenaAction::Drome(wire::DromeAction::Status))
        .map_err(debug)?;
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_secs(u64::from(PREPARATION_SECONDS) + 10);
    loop {
        let id = admitted.continuity.next_command_id;
        let (_, reply) = super::guild_wire_fixtures::exchange(
            owner,
            admitted,
            id,
            wire::COMMAND_TYPE_ARENA_MATCH,
            &payload,
        )
        .await?;
        let result = wire::DromeResult::decode(&reply).map_err(debug)?;
        assert_eq!(result.disposition, 1);
        assert_eq!(result.wave, entered.wave);
        assert_eq!(
            wire::decode_drome_hazards(&reply).map_err(debug)?.selected,
            expected
        );
        if result.phase == 2 {
            break;
        }
        assert_eq!(result.phase, 1);
        assert!(
            std::time::Instant::now() < deadline,
            "Drome wave did not start"
        );
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let record = persisted_drome_record(harness).await?;
    assert!(record.active && !record.preparing);
    assert_eq!(record.progress.rotation, rotation);
    let actor = admitted.runtime_actor.ok_or("participant")?;
    let targets = {
        let runtime = owner.runtime.lock().await;
        let targets: Vec<_> = runtime
            .visible_entities()
            .creatures
            .iter()
            .filter(|creature| runtime.is_tibiadrome(creature.actor))
            .map(|creature| creature.actor)
            .collect();
        assert_eq!(Some(targets.len()), monster_count(1));
        native_wave::assert_wave(&runtime, &targets, entered.wave)?;
        native_wave::assert_outfits(&runtime, &targets)?;
        targets
    };
    if exercise_combat {
        return native_wave::assert_combat(
            owner,
            harness,
            actor,
            admitted.game_session_id,
            &record,
            selection,
            &targets,
        )
        .await;
    }
    let left = drome_exchange(owner, admitted, wire::DromeAction::Leave).await?;
    assert_eq!((left.disposition, left.phase), (1, 0));
    assert!(left.cooldown > 0);
    let settled = persisted_drome_record(harness).await?;
    assert!(!settled.active);
    assert_eq!((settled.completed, settled.progress.waves), (0, 0));
    {
        let runtime = owner.runtime.lock().await;
        assert!(!runtime.is_tibiadrome(actor));
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            source_map::ENTRY
        );
        assert!(
            targets
                .iter()
                .all(|target| !runtime.contains_live_creature(*target))
        );
    }
    let retry = drome_exchange(owner, admitted, wire::DromeAction::Enter).await?;
    assert_eq!((retry.disposition, retry.phase), (4, 0));
    Ok(())
}

/// An accepted entry whose installation found busy owners is finished by the next command.
async fn assert_busy_install(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    late: Option<bool>,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_protocol_oteryn::arena as wire;
    let actor = admitted.runtime_actor.ok_or("participant")?;
    let session = admitted.game_session_id;
    let payload = wire::encode_match_request(wire::ArenaAction::Drome(wire::DromeAction::Enter))
        .map_err(debug)?;
    let drome = &owner.states.tibiadrome;
    let (answered, wait_answered) = tokio::sync::oneshot::channel::<()>();
    let command = *admitted;
    let enter = async {
        let answer = owner
            .arena_match_command(command, command.continuity.next_command_id, &payload)
            .await;
        let _ = answered.send(());
        answer
    };
    let busy = async {
        while drome
            .pending
            .lock()
            .map_err(|_| "pending entries")?
            .is_empty()
        {
            tokio::task::yield_now().await;
        }
        let held = owner.states.spell_states.lock().await;
        wait_answered.await.map_err(|_| "Enter ended")?;
        drop(held);
        TestResult::Ok(())
    };
    let (answer, held) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(enter, busy)
    })
    .await?;
    held?;
    assert!(answer.is_none(), "Enter cannot confirm an unfinished entry");
    assert!(!drome.test_is_live(session));
    if let Some(moved_on) = late {
        let battle = {
            let mut pending = drome.pending.lock().map_err(|_| "pending entries")?;
            let entry = pending.get_mut(&session).ok_or("the accepted entry")?;
            entry.staged = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(600))
                .ok_or("a time before")?;
            entry.live.battle.clone()
        };
        if moved_on {
            let mut battle = battle.lock().map_err(|_| "battle")?;
            (battle.wave, battle.completed, battle.clears) = (5, 4, 5);
            battle.preparing = false;
        }
        let other = crate::foundation::GameSessionId::decode(&id(94)).map_err(debug)?;
        owner
            .quests()
            .settle_left_drome_entries(other)
            .await
            .ok_or("the entries of others")?;
        assert!(drome.test_is_live(session), "the accepted entry plays");
        assert!(owner.runtime.lock().await.is_tibiadrome(actor));
        assert!(
            drome
                .pending
                .lock()
                .map_err(|_| "pending entries")?
                .is_empty()
        );
        let battle = battle.lock().map_err(|_| "battle")?;
        assert_eq!(battle.wave, if moved_on { 5 } else { 0 });
        return Ok(());
    }
    // The Enter had no connection, so no ingress owns its continuity: ask the owner itself.
    admitted.continuity.next_command_id += 1;
    let command = *admitted;
    let status = owner
        .arena_match_command(
            command,
            command.continuity.next_command_id,
            &wire::encode_match_request(wire::ArenaAction::Drome(wire::DromeAction::Status))
                .map_err(debug)?,
        )
        .await
        .ok_or("the next command finishes the entry")?;
    let status = wire::DromeResult::decode(&status).map_err(debug)?;
    assert_eq!((status.disposition, status.phase), (1, 1));
    assert!(drome.test_is_live(session));
    assert!(owner.runtime.lock().await.is_tibiadrome(actor));
    assert!(
        drome
            .pending
            .lock()
            .map_err(|_| "pending entries")?
            .is_empty()
    );
    Ok(())
}

/// A second participant joins a preparing battle only from its gathering area (3 tiles).
/// Elsewhere in the hall its Enter is an ordinary refusal; the connection stays served.
async fn assert_join_distance(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    distance: i32,
    failed_join: Option<&Harness>,
) -> TestResult {
    use crate::durability::tibiadrome::ROTATION_SECONDS;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_protocol_oteryn::arena as wire;
    let status = drome_exchange(owner, admitted, wire::DromeAction::Status).await?;
    assert_eq!((status.disposition, status.phase), (1, 0));
    let rotation = (status.rotation_ends / ROTATION_SECONDS)
        .checked_sub(1)
        .ok_or("active rotation boundary")?;
    let actor = admitted.runtime_actor.ok_or("joining participant")?;
    let session = admitted.game_session_id;
    let center = crate::foundation::MovementLocalPosition {
        x: source_map::ENTRY.x + distance,
        ..source_map::ENTRY
    };
    let first_session = crate::foundation::GameSessionId::decode(&id(94)).map_err(debug)?;
    {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(first_session)
            .map_err(debug)?;
        let first = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(first)
            .map_err(debug)?;
        let expected = runtime.read_actor_position(first).map_err(debug)?;
        runtime
            .relocate_arena_player(first, first_session, expected, center)
            .map_err(debug)?;
        owner.states.tibiadrome.test_seed_preparing_battle(
            first_session,
            first,
            center,
            rotation,
        )?;
    }
    if let Some(harness) = failed_join {
        let shared = owner
            .states
            .tibiadrome
            .live
            .lock()
            .map_err(|_| "live battles")?
            .get(&first_session)
            .ok_or("first participant")?
            .battle
            .clone();
        {
            let mut battle = shared.lock().map_err(|_| "shared battle")?;
            battle.wave = 10;
            battle.completed = 9;
        }
        sqlx::query("ALTER TABLE game_character_tibiadrome ADD CHECK ((body->>'active')::boolean IS NOT TRUE)")
            .execute(&harness.pool).await?;
        let payload =
            wire::encode_match_request(wire::ArenaAction::Drome(wire::DromeAction::Enter))
                .map_err(debug)?;
        assert!(
            owner
                .arena_match_command(*admitted, admitted.continuity.next_command_id, &payload)
                .await
                .is_none()
        );
        let battle = shared.lock().map_err(|_| "shared battle")?;
        assert_eq!((battle.wave, battle.completed), (10, 9));
        assert!(!owner.states.tibiadrome.test_is_live(session));
        return Ok(());
    }
    let entered = drome_exchange(owner, admitted, wire::DromeAction::Enter).await?;
    let runtime = owner.runtime.lock().await;
    if distance <= 3 {
        assert_eq!((entered.disposition, entered.phase), (1, 1));
        assert!(runtime.is_tibiadrome(actor));
        assert!(owner.states.tibiadrome.test_is_live(session));
    } else {
        assert_eq!((entered.disposition, entered.phase), (2, 0));
        assert!(!runtime.is_tibiadrome(actor));
        assert!(!owner.states.tibiadrome.test_is_live(session));
    }
    assert!(
        owner.states.tibiadrome.test_is_live(first_session),
        "the first participant's preparing battle is untouched"
    );
    Ok(())
}

async fn drome_exchange(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    action: oteryn_protocol_oteryn::arena::DromeAction,
) -> TestResult<oteryn_protocol_oteryn::arena::DromeResult> {
    use oteryn_protocol_oteryn::arena as wire;
    let id = admitted.continuity.next_command_id;
    let (_, bytes) = super::guild_wire_fixtures::exchange(
        owner,
        admitted,
        id,
        wire::COMMAND_TYPE_ARENA_MATCH,
        &wire::encode_match_request(wire::ArenaAction::Drome(action))
            .map_err(super::fixture::debug)?,
    )
    .await?;
    wire::DromeResult::decode(&bytes).map_err(super::fixture::debug)
}

async fn observe_drome_death(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    wave_start: Option<std::time::Instant>,
) -> TestResult {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::actor_spell::{
        CAPABILITY_DEATH_OCCURRENCE_V1, STATE_DOMAIN_ACTOR_VITALS, decode_actor_vitals_delta,
    };
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};

    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_DEATH_OCCURRENCE_V1)
    );
    let session = admitted.game_session_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
    };
    let observing = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let runtime_occurrence = {
            let mut runtime = owner.runtime.lock().await;
            let opponents_present = |runtime: &crate::foundation::ChannelRuntimeV1| {
                runtime
                    .visible_entities()
                    .creatures
                    .iter()
                    .any(|creature| runtime.is_tibiadrome(creature.actor))
            };
            if wave_start.is_some() {
                assert!(
                    opponents_present(&runtime),
                    "the wave must be active before defeat"
                );
            }
            let mut states = owner.states.spell_states.lock().await;
            assert!(runtime.is_tibiadrome(actor));
            let hit = states
                .apply_creature_damage_native(
                    &runtime,
                    actor,
                    session,
                    u32::MAX,
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                        owner.owner_now().get(),
                    ),
                )
                .ok_or("lethal Drome hit")?;
            assert_eq!(hit.damage.health_after, 0);
            let occurrence = states
                .player_death(&runtime, actor, session)
                .ok_or("Drome death")?
                .occurrence;
            drop(states);
            if let Some(wave_start) = wave_start {
                crate::gameplay_transport::tibiadrome::tick_at(
                    owner,
                    &mut runtime,
                    wave_start
                        + std::time::Duration::from_secs(u64::from(
                            crate::durability::tibiadrome::WAVE_SECONDS,
                        )),
                );
                assert!(
                    !opponents_present(&runtime),
                    "the deadline must retire the uncleared wave"
                );
            }
            occurrence
        };
        let mut observed = false;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id != STATE_DOMAIN_ACTOR_VITALS {
                continue;
            }
            let vitals = decode_actor_vitals_delta(delta.payload, true).map_err(debug)?;
            if observed {
                assert_eq!((vitals.health, vitals.mana), (200, 100));
                assert_eq!(vitals.death_occurrence_id, None);
                return Ok(());
            }
            assert_eq!(
                vitals.health, 0,
                "Drome defeat must arrive before restored vitals"
            );
            let occurrence = vitals
                .death_occurrence_id
                .ok_or("negotiated Drome occurrence")?;
            assert_eq!(occurrence[6] >> 4, 8);
            assert!(
                crate::durability::character_death::PlayerDeathOccurrence::from_bytes(occurrence)
                    .is_err()
            );
            let mut receipt_namespace = occurrence;
            receipt_namespace[6] = 0x70 | (receipt_namespace[6] & 0x0f);
            assert_eq!(&receipt_namespace, runtime_occurrence.as_bytes());
            observed = true;
        }
    };
    let (result, ()): (TestResult, ()) =
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::join!(biased; observing, serving)
        })
        .await?;
    result
}
