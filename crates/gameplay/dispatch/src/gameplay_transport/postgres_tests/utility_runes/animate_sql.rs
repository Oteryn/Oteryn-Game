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
