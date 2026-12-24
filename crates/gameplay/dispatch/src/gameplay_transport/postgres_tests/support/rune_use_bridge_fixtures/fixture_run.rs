use super::*;

pub(super) async fn run_fixture(
    harness: &Harness,
    case: Case,
    trained_caster: bool,
    hold_reward_checkout: bool,
) -> TestResult {
    prepare_current_session(harness).await?;
    if case.player_target() {
        harness.seed_pvp_target().await?;
        super::super::appearance_change_postgres_fixtures::observer_visibility_tests::admit(harness)
            .await?;
    }
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room().clone();
    let start = if case == Case::Protection {
        MovementLocalPosition {
            x: 2,
            y: 0,
            floor: -7,
        }
    } else {
        CASTER
    };
    let target_position = if case == Case::Protection {
        MovementLocalPosition {
            x: 1,
            y: 0,
            floor: -7,
        }
    } else if case == Case::TooFar {
        MovementLocalPosition {
            x: 10,
            y: 10,
            floor: CASTER.floor,
        }
    } else {
        VICTIM
    };
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let stack_at = match case {
        Case::OffensiveRune(
            _,
            OffensiveTarget::Stack
            | OffensiveTarget::HiddenStack
            | OffensiveTarget::NativeHiddenStack,
        ) => Some(VICTIM),
        Case::OffensiveRune(_, OffensiveTarget::Bare) => Some(CASTER),
        _ => None,
    };
    let dependencies = Dependencies::with_content_and_capacity(
        channel_pin.clone(),
        room.clone(),
        native.spell_book().clone(),
        2 + usize::from(stack_at.is_some()),
    )?;
    let (actor, session) = (dependencies.actor, dependencies.admitted.game_session_id);
    let target_key = match case {
        Case::EngencTraining => "oteryn:creature.party_skeleton",
        Case::MagnoliaDeathHealing => "oteryn:creature.the_moonsnow_magnolia",
        _ => "oteryn:creature.rat",
    };
    let mut victim = None;
    {
        let mut runtime = dependencies.runtime.lock().await;
        // Keep damage/replay observations deterministic across the Forge population tick.
        let mut policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == target_key)
            .ok_or("target creature policy")?
            .as_ref()
            .clone();
        policy.forge_difficulty = None;
        let policies =
            crate::content::creature_policy::CompiledCreaturePolicies::from_active_artifact(
                native.source_digest(),
                vec![policy],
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
        if !case.player_target() {
            runtime
                .realize_native_qualification_spawn(
                    channel_pin.clone(),
                    target_key,
                    target_position,
                )
                .map_err(debug)?;
            let creature = runtime.visible_entities().creatures[0];
            if case == Case::MagnoliaDeathHealing {
                let maximum = runtime
                    .companion_policy(target_key)
                    .map_err(debug)?
                    .maximum_health;
                runtime
                    .set_test_creature_health(creature.actor, maximum / 2)
                    .map_err(debug)?;
            }
            if matches!(case, Case::HealingOwnSummon(_)) {
                runtime
                    .set_test_creature_health(creature.actor, 1)
                    .map_err(debug)?;
                let snapshot = runtime.companion_snapshot(creature.actor).map_err(debug)?;
                let assigned = runtime
                    .compare_assign_companion(actor, session, &snapshot)
                    .map_err(debug)?;
                let master = assigned.state.master.ok_or("summon master")?;
                assert_eq!((master.actor, master.session), (actor, session));
            }
            victim = Some(EntityRef {
                identity: creature.actor.placement_identity(),
                generation: creature.generation,
            });
        }
    }
    let mut owner = dependencies.owner(harness, &authority);
    owner.active_generation = Some(active);
    install_source_rune_rooms(&mut owner, &room);
    if case.player_target() {
        victim =
            Some(super::super::paralyze_rune_fixtures::initialize_player(&dependencies, &owner).await?);
    }
    let victim = victim.ok_or("rune target")?;
    let native_hidden_stack = matches!(
        case,
        Case::OffensiveRune(_, OffensiveTarget::NativeHiddenStack)
    );
    let _owner_clock = native_hidden_stack.then(|| owner.freeze_owner_clock_for_test());
    let hidden_at = native_hidden_stack.then(|| owner.owner_now());
    let stacked_rat = if let Some(at) = stack_at {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .realize_native_qualification_spawn(
                channel_pin,
                target_key,
                MovementLocalPosition { y: at.y + 1, ..at },
            )
            .map_err(debug)?;
        let rat = runtime.visible_entities().creatures[0].actor;
        if let Some(now) = hidden_at {
            hide_native_creature(&mut runtime, rat, now)?;
        }
        let before = runtime.read_actor_position(rat).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, at)
            .map_err(debug)?;
        let initial = runtime
            .live_creature_health(rat)
            .ok_or("live stacked rat")?;
        assert_eq!(
            runtime.current_top_actor_on_cell(at).map_err(debug)?,
            Some(rat)
        );
        Some((rat, initial))
    } else {
        None
    };
    let mut admitted = dependencies.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
        .current_session_at(session)
        .await?;
    admitted.item_fence = item_fence_of(current);
    if trained_caster {
        owner.admit_progression_session(&mut admitted).await;
        let progression = owner
            .progression_binding(session)
            .ok_or("caster progression")?;
        harness.root.commit_character_experience(
            &authority, &harness.node, current_fence(&owner, session).await?,
            crate::durability::character_progression::ExperienceAwardRequest {
                occurrence: crate::durability::character_progression::ExperienceRewardOccurrence::from_bytes(id(92)).map_err(debug)?,
                amount: oteryn_simulation_determinism::ExactI64::new(2_347_900),
                context: progression.context.clone(), policy_revision: progression.policy_revision.clone(),
                reward_revision: progression.reward_revision.clone(), policy: progression.policy.clone(),
            },
        ).await.map_err(debug)?;
    }
    let formula = native.training_formula().ok_or("training formula")?;
    let vocation = if matches!(case, Case::OffensiveRune(3182, _)) {
        "paladin"
    } else {
        "druid"
    };
    let build =
        convert_vocation(formula, &DurableBuildState::default(), vocation).map_err(debug)?;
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
                    after: build.clone(),
                    pruned_stance: None,
                },
                formula
            )
            .await
            .map_err(debug)?,
        BuildCommitOutcome::Committed(_)
    ));
    let build = if trained_caster {
        let trained =
            DurableBuildState::new(build.vocation(), (18, 0), build.skills()).map_err(debug)?;
        harness
            .root
            .commit_character_build(
                &authority,
                &harness.node,
                current_fence(&owner, session).await?,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(91)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before: build,
                    after: trained.clone(),
                    pruned_stance: None,
                },
                formula,
            )
            .await
            .map_err(debug)?;
        trained
    } else {
        build
    };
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
                        vocation: crate::spell::Vocation::from_key(build.vocation())
                            .ok_or("caster vocation")?,
                        level: if trained_caster { 54 } else { 50 },
                        magic_level: if trained_caster { 18 } else { 0 },
                        max_mana: if trained_caster { 2000 } else { 90 },
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    },
                    (0, 0),
                    owner.owner_now()
                )
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("present caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    assert!(owner.offered_capabilities().iter().all(|c| c.id != 22));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        if matches!(case, Case::CrossFloor { .. }) {
            BUNDLE_WORLD_OFFERED_CAPABILITIES
        } else {
            RUNE_USE_OFFERED
        },
        match case {
            Case::NoCapability => &[4, 6, 15],
            Case::CrossFloor { detail: true } => &[4, 6, 15, 22, CAPABILITY_REFUSAL_DETAIL_V1],
            _ => &[4, 6, 15, 22],
        },
    )
    .ok_or("injected selection")?;
    // Fixture data only. Admission, source policy, caster facts and payment below
    // are read by the real current owners, with all normal runtime fences.
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    let offensive_key;
    let source_key = if case == Case::UnqualifiedSource {
        "oteryn:item.tibia.i3607"
    } else if case == Case::IntenseHealingSelfTile {
        "oteryn:item.tibia.i3152"
    } else if let Case::HealingOwnSummon(source_key) = case {
        source_key
    } else if case == Case::EngencTraining {
        "oteryn:item.tibia.i17512"
    } else if matches!(
        case,
        Case::ParalyzeMonster | Case::ParalyzePlayer | Case::ParalyzeEquippedPlayer { .. }
    ) {
        "oteryn:item.tibia.i3165"
    } else if let Case::OffensiveRune(item, _) = case {
        offensive_key = format!("oteryn:item.tibia.i{item}");
        &offensive_key
    } else {
        "oteryn:item.tibia.i3174"
    };
    if case.uses_closed_sudden_death() {
        seed_main_backpack(
            harness,
            &[
                ("oteryn:item.tibia.i3155", 3),
                ("oteryn:item.tibia.i2854", 1),
            ],
        )
        .await?;
    } else {
        seed_main_backpack(harness, &[(source_key, 3)]).await?;
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    if case.uses_closed_sudden_death() {
        super::super::qengine_rewards_fixtures::into_bag(&owner, &admitted, id(71), id(72), 8000).await?;
    }
    if case.uses_closed_sudden_death()
        || matches!(
            case,
            Case::Replay
                | Case::ParalyzeMonster
                | Case::ParalyzePlayer
                | Case::ParalyzeEquippedPlayer { .. }
        )
    {
        // This direct fixture has no Channel maintenance loop. Finish the real
        // map owner setup before either the vitals timer or the first rune USE.
        assert!(
            AdmissionRetryBudget::for_root(&session, &harness.root)
                .retry_until(async || owner.ensure_source_map_initialized().await)
                .await,
            "source map is ready before serving rune commands"
        );
    }
    if case == Case::EngencTraining {
        super::super::engenc_ordinary_hits_fixtures::prepare_rune(&mut owner, session).await?;
        if hold_reward_checkout {
            // The reward turn after the reply is refused, and the connection's own cadences only
            // observe combat: the hit stays queued until a tick runs.
            let cast = ComposedFreshAdmission::with_fixture_attack_turns(serve_cast(
                &owner, harness, admitted, victim, case, None,
            ));
            tokio::time::timeout(
                std::time::Duration::from_secs(30),
                owner.with_cast_reward_holder_busy_for_test(cast),
            )
            .await???;
            return super::super::engenc_ordinary_hits_fixtures::assert_rune_on_next_tick(
                &owner,
                &harness.pool,
                actor,
                session,
            )
            .await;
        }
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(&owner, harness, admitted, victim, case, None),
        )
        .await??;
        super::super::engenc_ordinary_hits_fixtures::assert_rune(&harness.pool).await?;
        return Ok(());
    }
    if matches!(
        case,
        Case::ParalyzeMonster
            | Case::ParalyzePlayer
            | Case::ParalyzeEquippedPlayer { .. }
            | Case::OffensiveRune(..)
    ) {
        // Reuse the already admitted opponent and Open PvP policy of the paralysis case.
        let fixture = if matches!(case, Case::OffensiveRune(..)) {
            Case::ParalyzePlayer
        } else {
            case
        };
        super::super::paralyze_rune_fixtures::prepare_target_state(&owner, harness, victim, fixture)
            .await?;
        // These scenarios cast at the end of the committed login protection window.
        let _login_window = if case.player_target() {
            let decided_at =
                super::super::paralyze_rune_fixtures::login_protection_decided_at(harness, session)
                    .await?;
            let expires_at = decided_at
                .checked_add(10)
                .ok_or("login protection expiry")?;
            Some(crate::durability::pvp_live::login_protection_clock::at(
                expires_at,
            ))
        } else {
            None
        };
        if matches!(case, Case::OffensiveRune(_, OffensiveTarget::HiddenStack)) {
            super::super::paralyze_rune_fixtures::hide_player(&owner, victim).await?;
        }
        if let Some(now) = hidden_at {
            assert_eq!(
                owner.owner_now(),
                now,
                "native invisibility uses frozen owner time"
            );
        }
        let cast = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(&owner, harness, admitted, victim, case, None),
        );
        if hold_reward_checkout {
            owner
                .with_cast_reward_holder_busy_for_test(cast)
                .await???;
        } else {
            cast.await??;
        }
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        let refused = matches!(case, Case::ParalyzeEquippedPlayer { open_pvp: false });
        assert_eq!(
            quantity,
            if refused { 3 } else { 2 },
            "rune charge consumption"
        );
        if matches!(
            case,
            Case::ParalyzePlayer | Case::ParalyzeEquippedPlayer { .. }
        ) {
            let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND damage=0")
                .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(
                harm,
                i64::from(!refused),
                "paralysis records condition-only PvP aggression on commit"
            );
        }
        if matches!(case, Case::OffensiveRune(..)) {
            let harm: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_pvp_harm WHERE game_session_id=encode($1,'hex')::uuid AND damage>0")
                .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
            let hit_rat = matches!(case, Case::OffensiveRune(_, OffensiveTarget::HiddenStack));
            assert_eq!(
                harm,
                i64::from(!hit_rat),
                "only the bottom visible actor takes damage"
            );
            if let Some((rat, initial)) = stacked_rat {
                let remaining = owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(rat)
                    .unwrap_or(0);
                assert_eq!(
                    remaining < initial,
                    hit_rat,
                    "damage to the stacked rat follows tile visibility and order"
                );
            }
        }
        return Ok(());
    }
    if case == Case::IntenseHealingSelfTile {
        tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(&owner, harness, admitted, victim, case, None),
        )
        .await??;
        let (quantity, receipts): (i64, i64) = sqlx::query_as(
            "SELECT quantity, (SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($2,'hex')::uuid)
             FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(71).as_slice())
        .bind(session.as_bytes().as_slice())
        .fetch_one(&harness.pool)
        .await?;
        assert_eq!((quantity, receipts), (2, 1));
        return Ok(());
    }
    let victim_actor = owner.runtime.lock().await.visible_entities().creatures[0].actor;
    let initial_health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(victim_actor)
        .ok_or("live target")?;
    let (resumed, original) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        serve_cast(&owner, harness, admitted, victim, case, None),
    )
    .await??;
    if case.uses_closed_sudden_death() {
        let (remaining, receipts): (i64, i64) = sqlx::query_as(
            "SELECT i.quantity,(SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($2,'hex')::uuid)
             FROM game_item_instances i JOIN game_item_nested_entries n USING(item_instance_id)
             WHERE i.item_instance_id=encode($1,'hex')::uuid AND n.parent_item_instance_id=encode($3,'hex')::uuid"
        ).bind(id(71).as_slice()).bind(session.as_bytes().as_slice()).bind(id(72).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!((remaining, receipts), (2, 1));
        let health = owner
            .runtime
            .lock()
            .await
            .live_creature_health(victim_actor)
            .unwrap_or(0);
        if case == Case::MagnoliaDeathHealing {
            assert!(
                health > initial_health,
                "the Moonsnow Magnolia gains health from a committed Sudden Death rune"
            );
            eprintln!("POSTGRES_CASE_COMPLETED moonsnow_magnolia_sudden_death_healing");
        } else {
            assert!(health < initial_health);
        }
        return Ok(());
    }
    if case == Case::StaleSession {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id
        );
        assert_eq!(
            resumed.continuity.server_sequence,
            admitted.continuity.server_sequence
        );
        let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?;
        assert_eq!(
            current.session_state(),
            crate::foundation::GameSessionState::Active
        );
        let current = item_fence_of(current).ok_or("current stale-session item fence")?;
        let old = admitted.item_fence.ok_or("original admitted item fence")?;
        assert_eq!(
            current.connection_generation.get(),
            old.connection_generation.get() + 1
        );
        assert_ne!(current, old);
        // Independently exercise the real rune owner with the stale admitted fence.
        // A valid persisted source key prevents a malformed-key refusal standing in
        // for use_legacy_rune's first, current-session fence check.
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: session,
            command_id: admitted.continuity.next_command_id,
            item_fence: admitted.item_fence,
        };
        let refused = owner
            .use_rune(
                actor,
                command,
                original.clone(),
                Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                    71,
                ))),
                true,
                false,
            )
            .await
            .ok_or("stale rune owner returns a deterministic refusal")?;
        assert_eq!(refused.disposition, UseDisposition::Rejected);
    }
    if case == Case::LostContent {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id + 1
        );
    }
    if matches!(
        case,
        Case::BeforeCommit | Case::AfterCommit | Case::StaleRevision
    ) {
        assert_eq!(
            resumed.continuity.next_command_id,
            admitted.continuity.next_command_id + 1
        );
        assert!(!owner.states.command_ingress.resumable(&resumed));
        let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(quantity, if case == Case::AfterCommit { 2 } else { 3 });
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor),
            Some(initial_health),
            "no owner effect is installed before reconciliation"
        );
        if case == Case::StaleRevision {
            // Adversarial persisted-state substitution, using the fixture's seed role.
            // The normal Item guard deliberately rejects this direct write.
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_item_instances SET state_revision=state_revision+1 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
        }
        // A cancelled/expired pass can retire the sole holder before the next
        // connection's inventory snapshot. Exercise that state deterministically.
        if case == Case::BeforeCommit {
            owner.root.request_ready();
            assert!(owner.root.maintain_ready_once().await.map_err(debug)?);
            let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready())
                .map_err(debug)?;
            holder.close().await?;
            owner.root.request_ready();
            assert!(!owner.root.is_ready());
        }
        let (refused, _) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            serve_cast(
                &owner,
                harness,
                resumed,
                victim,
                case,
                Some(original.clone()),
            ),
        )
        .await??;
        assert_eq!(
            refused.continuity.next_command_id,
            resumed.continuity.next_command_id
        );
        let after_refusal: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(after_refusal, quantity);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor),
            Some(initial_health)
        );
        // Retain the family's original cancellation/reconciliation qualification. This
        // is owner reconciliation of its retained batch, not another client execution
        // or permission to resume the unresolved common ingress.
        let command = crate::gameplay_transport::connection::UseCommand {
            game_session_id: session,
            command_id: admitted.continuity.next_command_id,
            item_fence: admitted.item_fence,
        };
        let expected = if case == Case::StaleRevision {
            UseDisposition::Rejected
        } else {
            UseDisposition::Committed
        };
        let result = owner
            .use_rune(actor, command, original.clone(), None, true, false)
            .await
            .ok_or("owner reconciles its retained original")?;
        assert_eq!(result.disposition, expected);
        if case != Case::StaleRevision {
            let health = owner
                .runtime
                .lock()
                .await
                .live_creature_health(victim_actor);
            let replay = owner
                .use_rune(actor, command, original, None, true, false)
                .await
                .ok_or("owner retains its reconciled original")?;
            assert_eq!(replay.disposition, UseDisposition::Committed);
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .live_creature_health(victim_actor),
                health
            );
        }
        assert!(!owner.states.command_ingress.resumable(&resumed));
    }
    let (quantity, revision): (i64, String) = sqlx::query_as("SELECT quantity,state_revision::text FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(71).as_slice()).fetch_one(&harness.pool).await?;
    let committed = matches!(case, Case::Replay | Case::BeforeCommit | Case::AfterCommit);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_spell_item_receipts WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(id(50).as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(receipts, i64::from(committed));
    assert_eq!(quantity, if committed { 2 } else { 3 });
    assert_eq!(
        revision,
        if committed || case == Case::StaleRevision {
            "2"
        } else {
            "1"
        }
    );
    let health = owner
        .runtime
        .lock()
        .await
        .live_creature_health(victim_actor)
        .unwrap_or(0);
    if committed {
        assert!(health < initial_health);
    } else {
        assert_eq!(health, initial_health);
    }
    Ok(())
}
