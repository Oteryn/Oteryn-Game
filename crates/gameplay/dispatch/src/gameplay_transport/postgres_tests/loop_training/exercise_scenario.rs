fn exercise_scenario(case: ExerciseCase, admin: Option<String>) -> TestResult {
    use oteryn_gameplay_domain::domain::character_build::BuildFormula;
    run(async |configured_admin| {
        let _neutral = test_clock::set(Schedule::parse(r#"{"events":[]}"#).map_err(debug)?, 0);
        let admin = admin.unwrap_or(configured_admin);
        let node_boot = matches!(case, ExerciseCase::NodeBoot);
        let legacy_mana = matches!(case, ExerciseCase::LegacyMana);
        let terminal_readback = matches!(case, ExerciseCase::TerminalReadback);
        let second_start = matches!(case, ExerciseCase::SecondStart);
        let level_boundary = matches!(case, ExerciseCase::BusyLevelStop);
        let split_boundary = matches!(
            case,
            ExerciseCase::SplitBoundary
                | ExerciseCase::BusyLevelStop
                | ExerciseCase::BusySplitRelease
                | ExerciseCase::BusySplitStop
                | ExerciseCase::BusySplitTurn
        );
        let tag = match case {
            ExerciseCase::LegacyMana => "exercise_legacy_mana",
            ExerciseCase::BusySplitRelease => "exercise_busy_split_release",
            ExerciseCase::BusySplitStop => "exercise_busy_split_stop",
            ExerciseCase::BusyLevelStop => "exercise_busy_level_stop",
            ExerciseCase::BusySplitTurn => "exercise_busy_split_turn",
            ExerciseCase::Shutdown => "exercise_shutdown",
            ExerciseCase::TerminalReadback => "loop_training_terminal_readback",
            ExerciseCase::SecondStart => "exercise_second_start",
            ExerciseCase::SplitBoundary => "exercise_split_boundary",
            ExerciseCase::PeriodicBoundary => "exercise_periodic_boundary",
            ExerciseCase::CancelledReadback => "exercise_cancelled_readback",
            _ => "loop_training_exercise",
        };
        let h = Harness::create_with_admission_seed(admin, tag, !node_boot, false).await?;
        eprintln!("POSTGRES_STARTED LOOP-TRAIN-1 exercise");
        // Use the actual node-boot interpretation, including its content revision. Do not
        // rebind the production training formula to the fixture's usual content-1.
        let interpretation =
            include_str!("../../../../../../../tools/qualification/node_boot/run.sh")
                .lines()
                .find_map(|line| {
                    line.strip_prefix("readonly INTERPRETATION=(")?
                        .strip_suffix(')')
                })
                .ok_or("node-boot interpretation")?;
        let revisions: Vec<_> = if node_boot {
            interpretation.split_whitespace().collect()
        } else {
            vec!["profile-1", "ruleset-1", "content-1", "starter-1"]
        };
        assert_eq!(revisions.len(), 4);
        // Replace only the fresh admin fixture root, before admission or progression exists.
        if node_boot {
            h.root
                .configure_character_interpretation(
                    revisions[0],
                    revisions[1],
                    revisions[2],
                    revisions[3],
                )
                .await
                .map_err(|e| format!("node-boot interpretation: {e:?}"))?;
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_roots SET profile_revision=$1,ruleset_revision=$2,content_revision=$3,starter_template_revision=$4 WHERE character_id=encode($5,'hex')::uuid")
            .bind(revisions[0]).bind(revisions[1]).bind(revisions[2]).bind(revisions[3])
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
            // Keep the historical fixture's creation proof consistent with its root;
            // open_character_authority below still performs the full recovery checks.
            sqlx::query("UPDATE game_character_operation_receipts o SET command_binding=decode('02','hex') \
                || uuid_send(o.issuer_decision_id) || int8send(o.intent_source_revision) \
                || uuid_send(o.operation_id) || uuid_send(o.account_id) || uuid_send(r.world_id) \
                || int8send(o.issued_at_source) || int8send(o.expires_at_source) \
                || int2send(octet_length(r.profile_revision)::int2) || convert_to(r.profile_revision,'UTF8') \
                || int2send(octet_length(r.ruleset_revision)::int2) || convert_to(r.ruleset_revision,'UTF8') \
                || int2send(octet_length(r.content_revision)::int2) || convert_to(r.content_revision,'UTF8') \
                || int2send(octet_length(r.starter_template_revision)::int2) || convert_to(r.starter_template_revision,'UTF8') \
                || int2send(octet_length(r.name)::int2) || convert_to(r.name,'UTF8') \
                FROM game_character_roots r WHERE o.character_id=r.character_id AND r.character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_character_bootstrap_intent_floors f SET intent_binding=o.command_binding FROM game_character_operation_receipts o WHERE f.issuer_decision_id=o.issuer_decision_id")
                .execute(&mut *tx).await?;
            tx.commit().await?;
        }
        prepare_current_session(&h)
            .await
            .map_err(|e| format!("node-boot admission setup: {e}"))?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = if node_boot {
            let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../content/spells.manifest.json");
            let mut input =
                crate::content::native_gameplay::NativeGameplayInput::from_manifest(&manifest)
                    .map_err(debug)?;
            // This test uses its tiny training map; gameplay and training bytes stay shipped.
            input.source_world = None;
            crate::content::native_gameplay::test_support::try_activate_input(
                deps.admitted.world_id,
                &input,
            )
            .map_err(debug)?
        } else {
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        };
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let world = super::world::training_world(
            index,
            deps.admitted,
            [1, 1],
            u32::from(second_start),
            STATUE_KEY,
        )?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let cells = if second_start {
            use crate::content::{LogicalCell, ProjectV2DefinitionRef, ProjectV2Family};
            cells.with_bundle_house_for_test(
                ProjectV2DefinitionRef {
                    family: ProjectV2Family::House,
                    key: "oteryn:content.house.training-room".into(),
                    revision: "definition-r1".into(),
                },
                [
                    LogicalCell { x: 1, y: 0, z: 7 },
                    LogicalCell { x: 2, y: 0, z: 7 },
                ]
                .into(),
                LogicalCell { x: 0, y: 0, z: 7 },
            )
        } else {
            cells
        };
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            world.map_revision_digest(),
            (1, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 1,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let mut rates = TrainingRates::from_json(include_bytes!(
            "../../../../../../../rulesets/training/crystal-201189f-v1.json"
        ))
        .map_err(debug)?;
        rates.enabled = true;
        std::sync::Arc::get_mut(&mut owner.states)
            .expect("W02: isolated fixture state")
            .training
            .config = Some(Arc::new(rates));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session(admitted.game_session_id)
                .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        admitted.item_fence = Some(fence);
        deps.bind_lease(fence).await?;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 21, 54])
                .ok_or("selection")?;
        assert!(admitted.continuity.selected_capabilities.contains(54));
        // A pre-training build may already have non-default 0141 stamina. Establish
        // its ordinary build through the real writer before seeding that legacy value.
        let gameplay = crate::durability::character_progression::CurrentCharacterGameplayFence {
            character_id: fence.character_id,
            game_session_id: fence.game_session_id,
            connection_generation: fence.connection_generation,
            character_lease_generation: fence.character_lease_generation,
            runtime_scope: fence.runtime_scope,
            scope_ownership_generation: fence.scope_ownership_generation,
            expected_character_revision: h
                .root
                .read_current_character(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .revision,
        };
        // Node provisioning initializes a fresh Character from the served progression's
        // policy_for(root interpretation), then prepares its vocation under that context.
        if node_boot {
            let policy = active
                .progression()
                .ok_or("progression")?
                .policy_for(revisions[0], revisions[1], revisions[2])
                .map_err(debug)?;
            h.root
                .initialize_character_progression(
                    &authority,
                    &h.node,
                    gameplay,
                    crate::durability::character_progression::ProgressionInitializationRequest {
                        context: policy.context.clone(),
                        policy_revision: policy.policy_revision.clone(),
                        reward_revision: policy.reward_revision.clone(),
                        policy,
                    },
                )
                .await
                .map_err(|e| format!("node-boot progression initialization: {e:?}"))?;
        }
        let formula = crate::content::training_formula::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            revisions[2],
        )
        .map_err(debug)?;
        let before = h
            .root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        let after =
            crate::durability::character_build::convert_vocation(&formula, &before, if legacy_mana { "monk" } else { "knight" })
                .map_err(debug)?;
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        slot.commit_build(
            &h.root,
            &authority,
            &h.node,
            gameplay,
            crate::durability::character_build::BuildChangeRequest {
                occurrence: crate::durability::character_build::BuildOccurrence::from_bytes(id(78))
                    .map_err(debug)?,
                cause: crate::durability::character_build::BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            &formula,
            None,
        )
        .await
        .map_err(|e| format!("node-boot vocation preparation: {e:?}"))?;
        let next_sword_level = if level_boundary || matches!(case, ExerciseCase::FastExercise(FastExerciseCase::Limit)) {
            use crate::durability::character_build::{
                BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState,
            };
            let before = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let mut skills = before.skills();
            let sword_level = skills[2].0;
            let next_level = sword_level + 1;
            let required = formula
                .required(before.vocation(), 3, next_level)
                .ok_or("next sword level")?;
            let tries = required
                .checked_sub(10)
                .ok_or("sword level requires at least ten tries")?;
            skills[2] = if level_boundary { (sword_level, tries) } else { (50, 0) };
            let after = DurableBuildState::new(before.vocation(), before.magic(), skills)
                .map_err(debug)?;
            slot.commit_build(
                &h.root,
                &authority,
                &h.node,
                gameplay,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(79)).map_err(debug)?,
                    cause: BuildCause::Training,
                    before,
                    after,
                    pruned_stance: None,
                },
                &formula,
                None,
            )
            .await
            .map_err(|e| format!("sword level boundary preparation: {e:?}"))?;
            Some(next_level)
        } else {
            None
        };
        drop(slot);
        if legacy_mana {
            let gameplay = owner.current_quest_fence(admitted.game_session_id).await
                .map_err(|()| "legacy exercise fence")?.ok_or("legacy exercise fence")?;
            super::super::legacy_mana_fixture::training(
                (&h.root, &authority, &h.node), &h.pool, gameplay,
                crate::durability::character_build::BuildOccurrence::from_bytes(id(79))?,
                &formula, (2, 1825),
            ).await?;
        }
        sqlx::query("UPDATE game_character_build_state SET stamina_minutes=2339 WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).execute(&h.pool).await?;
        owner.admit_loop_training(&mut admitted).await;
        assert_eq!(admitted.first_entry, FirstEntryOutcome::Positioned);
        let stamina: i32 =
            sqlx::query_scalar("SELECT stamina_minutes FROM game_character_build_state")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(
            stamina, 2339,
            "first training marker preserves legacy stamina"
        );
        if terminal_readback {
            // Give this negative readback case a real native training build, so
            // an illicit rebase would observably change the live state.
            let build = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, deps.actor, admitted.game_session_id)
                .ok_or("live trainer")?;
            *state = crate::spell::cast::PlayerSpellState::new(
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::from_key(build.vocation())
                        .ok_or("training vocation")?,
                    magic_level: u32::from(build.magic().0),
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                0,
                0,
            )
            .ok_or("native trainer state")?;
            state.make_playable(owner.owner_now()).map_err(debug)?;
            state.load_owned_build(&build).map_err(debug)?;
            state
                .enable_owned_training(&build, native.training_formula().ok_or("formula")?)
                .map_err(debug)?;
        }
        // Existing fixture builders provision custody; production dispatch owns every tested write.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "{}{}",
            crate::durability::item_fee_burn::test_support::item(
                70,
                "oteryn:item.tibia.i2854",
                "definition-r1",
                1
            ),
            crate::durability::item_fee_burn::test_support::item(
                72,
                if legacy_mana { "oteryn:item.tibia.i28556" } else { "oteryn:item.tibia.i28552" },
                "definition-r1",
                1
            )
        )))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        let dummy = ItemKey::MapBase {
            bundle_digest: world.base().digest(),
            placement_key: crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 2,
                    y: 0,
                    floor: -7,
                },
                2,
            )
            .ok_or("placement")?,
            reset_epoch: 0,
        };
        let weapon = ItemKey::Instance(id(72));
        let mut items = SessionItemView::resume(ItemViewContinuity::default()).with_map_view();
        let (wh, dh) = if matches!(case, ExerciseCase::AtomicStop | ExerciseCase::Projection) {
        items
            .snapshot(
                owner
                    .observe_character_inventory(deps.actor, admitted.game_session_id)
                    .await
                    .ok_or("training inventory")?,
                None,
            )
            .map_err(debug)?;
        use crate::gameplay_transport::world_map::{MapUpdate, SessionMapView};
        use oteryn_protocol_oteryn::world_map::{MapOrigin, decode_world_map_snapshot};
        let Some(MapUpdate::Snapshot(snapshot)) = owner
            .observe_world_map(deps.actor, &mut SessionMapView::default().with_training_targets(true), &mut items)
            .await
            .ok_or("training map")?
            .map_err(debug)?
        else {
            return Err("training map snapshot".into());
        };
        let snapshot = decode_world_map_snapshot(&snapshot.payload).map_err(debug)?;
        let dh = snapshot
            .tiles
            .iter()
            .flat_map(|tile| &tile.items)
            .find_map(|item| match item.origin {
                MapOrigin::Handle(handle) if items.resolve(handle) == Some(dummy) => Some(handle),
                _ => None,
            })
            .ok_or("authored dummy MapBase handle")?;
        if matches!(case, ExerciseCase::Projection) {
            // The authored dummy projects on the actor's runtime wire floor with
            // its training handle before START can name it.
            assert_eq!(snapshot.header.origin.floor, 7, "exercise actor's wire floor");
            let definition = index
                .definition_ref("Item", "oteryn:item.tibia.i28558", "definition-r1")
                .ok_or("exercise dummy definition")?;
            assert!(
                snapshot.tiles.iter().flat_map(|tile| &tile.items).any(|item| {
                    item.origin == MapOrigin::Handle(dh)
                        && item.definition
                            == oteryn_protocol_oteryn::world_map::MapDefinition::Item(definition)
                }),
                "authored exercise dummy must carry its training handle",
            );
            eprintln!("POSTGRES_CASE_COMPLETED exercise_dummy_projects_at_the_runtime_floor_before_start");
            return Ok(());
        }
        (items.table().handle(&weapon).ok_or("exercise weapon handle")?, dh)
        } else {
        items
            .map_view(&[weapon, dummy], |table| {
                Ok((
                    table.handle(&weapon).ok_or(
                        crate::gameplay_transport::item_view::ItemViewError::LimitExceeded,
                    )?,
                    table.handle(&dummy).ok_or(
                        crate::gameplay_transport::item_view::ItemViewError::LimitExceeded,
                    )?,
                ))
            })
            .map_err(debug)?
        };
        let mut start = vec![8, 1];
        field(&mut start, 16, wh.get());
        field(&mut start, 24, dh.get());
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1,
            item_fence: Some(fence),
        };
        if matches!(case, ExerciseCase::AtomicStop) {
            assert_dummy_refuses_move(&owner, deps.actor, command, dh, &mut items).await?;
            assert_eq!(items.resolve(dh), Some(dummy));
            let mut bad_target = vec![8, 1];
            field(&mut bad_target, 16, wh.get());
            field(&mut bad_target, 24, wh.get());
            assert_eq!(
                crate::gameplay_transport::loop_training::wire::dispatch(
                    &owner,
                    admitted,
                    command,
                    COMMAND_TYPE_EXERCISE_TRAINING,
                    &bad_target,
                    Some(&items),
                )
                .await,
                Some(TrainingResult::REFUSED)
            );
            assert_eq!(owner.idle_training(admitted).await, Some(false));
        }
        let mut without = admitted;
        without.continuity.selected_capabilities = SelectedCapabilities::NONE;
        assert_eq!(
            boxed_training_command(&owner, without, command, 67, &start, Some(&items))
                .await
                .ok_or("capability refusal")?
                .disposition,
            4
        );
        let mut stale = admitted;
        let mut stale_fence = fence;
        stale_fence.connection_generation =
            crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
        stale.item_fence = Some(stale_fence);
        assert_eq!(
            boxed_training_command(
                &owner,
                stale,
                UseCommand {
                    item_fence: Some(stale_fence),
                    ..command
                },
                67,
                &start,
                Some(&items)
            )
            .await
            .ok_or("stale refusal")?
            .disposition,
            4
        );
        // Freeze the fixture clock before the Run chooses its first tick.
        // No clock guard may hold an Arc during the config take/restore below.
        owner.states.test_owner_time.store(
            owner.owner_now().get().saturating_add(1),
            std::sync::atomic::Ordering::Relaxed,
        );
        let exercise_event = matches!(case, ExerciseCase::AtomicStop);
        let boundary = match case {
            _ if split_boundary => Some(1_788_508_800), // September opening
            ExerciseCase::AtomicStop
            | ExerciseCase::PeriodicBoundary
            | ExerciseCase::CancelledReadback => Some(1_788_508_800),
            ExerciseCase::TerminalReadback => Some(1_795_424_400), // November closing
            _ => None,
        };
        let schedule = oteryn_gameplay_foundation::scheduled_events::content_schedule();
        let periodic_boundary = matches!(case, ExerciseCase::PeriodicBoundary | ExerciseCase::CancelledReadback);
        let lead = if level_boundary {
            0
        } else if split_boundary || periodic_boundary {
            3
        } else {
            1
        };
        let started_at = owner.owner_now().get();
        let exercise_clock = match case {
            ExerciseCase::FastExercise(fast) => Some(test_clock::set(schedule.clone(), fast.start())),
            _ => boundary.map(|edge| test_clock::set(schedule.clone(), edge - lead)),
        };
        let begin = boxed_training_command(&owner, admitted, command, 67, &start, Some(&items));
        let result = if second_start {
            crate::gameplay_transport::connection::with_connection_trace(
                EXERCISE_TIMING_TRACE,
                begin,
            )
            .await
        } else {
            begin.await
        }
        .ok_or("known start")?;
        assert_eq!(result.disposition, 1, "{result:?}");
        assert_eq!(result.charges, 500);
        if legacy_mana {
            owner.states.test_owner_time.fetch_add(2_000_000, std::sync::atomic::Ordering::Relaxed);
            let stopped = crate::gameplay_transport::loop_training::wire::dispatch(
                &owner, admitted, UseCommand { command_id: 2, ..command },
                COMMAND_TYPE_EXERCISE_TRAINING, &[8, 3], Some(&items),
            ).await.ok_or("exercise stop")?;
            assert_eq!((stopped.disposition, stopped.charges), (2, 499));
            let paid: i64 = sqlx::query_scalar("SELECT gain FROM game_character_exercise_receipts")
                .fetch_one(&h.pool).await?;
            assert_eq!(paid, 600);
            let build = h.root.read_character_build_state(&authority, fence.character_id).await?;
            assert_eq!(build.magic(), (3, 4));
            eprintln!("LEGACY_MANA_EXERCISE_POSTGRES_CASE_EXECUTED magic={:?}", build.magic());
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        drop(exercise_clock);
        if let ExerciseCase::FastExercise(fast) = case {
            prove_fast_exercise(fast, &h, &owner, admitted, command, &items, started_at).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        include!("exercise_finish.rs")
    })
}
