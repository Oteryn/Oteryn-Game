//! Fenced death commit, including promotion and held-blessing settlement.
use super::super::character_progression::assert_gameplay_fence_with_account;
use super::super::pvp_death_consequences::{RetroDeath, apply_pvp_death_in_transaction};
use super::super::spell_field_policy::{FieldWorldType, read_world_field_policy_in_transaction};
use super::*;
use crate::domain::death::DeathExperienceRule;

impl DurabilityRoot {
    #[allow(
        clippy::too_many_arguments,
        reason = "existing fenced death inputs plus the owner decision root"
    )]
    pub(in crate::durability) async fn commit_character_death_inner<const N: usize>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: CharacterDeathRequest<N>,
        formula: Option<&dyn BuildFormula>,
        premium: Option<&dyn promotion::DeathPremiumOwner>,
        selection_root: Option<[u8; 32]>,
    ) -> Result<RuntimeDeathOutcome> {
        validate_request(&fence, &request)?;
        let charm_loss = premium.and_then(|owner| owner.charm_loss()).cloned();
        if charm_loss
            .as_ref()
            .is_some_and(|loss| !loss.valid_for(request.occurrence))
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recent_damage = premium.and_then(|owner| owner.recent_damage());
        let binding = command_binding(&fence, &request)?;
        let policy_digest = policy_digest(&request.policy)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let durability = self.clone();

        let mut owners = (formula, premium);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut owners, move |holder, deadline, owners| {
                Box::pin(async move {
                    let (formula, premium) = owners;
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;

                    sqlx::query(
                        "SELECT pg_advisory_xact_lock(hashtextextended(\
                         'oteryn:character-death:' || encode($1, 'hex'), 0))",
                    )
                    .bind(request.occurrence.0.as_slice())
                    .execute(&mut *tx)
                    .await?;

                    if let Some(row) = load_receipt(&mut tx, request.occurrence).await? {
                        let stored: Vec<u8> = row.try_get("command_binding")?;
                        let (retained_charm, stored_base) = promotion::split_charm_loss(&stored)?;
                        if retained_charm.as_ref().is_some_and(|loss| !loss.valid_for(request.occurrence)) {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        if charm_loss.as_ref().is_some_and(|loss| retained_charm.as_ref() != Some(loss)) {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        let committed = decode_receipt(&row)?;
                        let expected = match &committed.build_loss {
                            None => binding.clone(),
                            Some(build) => {
                                if formula.is_some_and(|formula| formula.digest() != build.formula_digest) {
                                    return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                                }
                                build_command_binding(&binding, build)
                            }
                        };
                        let expected = match &committed.items {
                            Some(items) => items::binding(&expected, items),
                            None => expected,
                        };
                        if stored_base != expected {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(RuntimeDeathOutcome::AlreadyCommitted(committed)));
                    }

                    // Resolve Premium in this transaction, before the Character row lock,
                    // matching the promotion and Wheel latch-before-Character lock order.
                    let premium = match *premium {
                        Some(owner) => owner.current(&mut tx).await?,
                        None => false,
                    };

                    // The exact native scope that owns the session issued this death.
                    if fence.runtime_scope != request.death_cell.runtime_scope
                    {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let (root, account_id) = match assert_gameplay_fence_with_account(&mut tx, &fence, &node).await? {
                        Ok(facts) => facts,
                        Err(error) => return Ok(Err(error)),
                    };
                    let root_revision = root.revision;

                    // The character_root row lock taken by the fence serializes
                    // every Character writer, so these reads need no row lock
                    // (0016 grants the runtime no UPDATE on either relation).
                    let pending: Option<String> = sqlx::query_scalar(
                        "SELECT death_occurrence_id::text FROM game_character_pending_respawns \
                          WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    if pending.is_some() {
                        return Ok(Err(CharacterProgressionError::RespawnPending));
                    }

                    let state = sqlx::query(
                        "SELECT character_revision::text, level, total_experience, \
                                profile_revision, ruleset_revision, content_revision, \
                                simulation_revision, evidence_revision, declaration_revision, \
                                policy_revision, reward_revision, EXISTS(
                                    SELECT 1 FROM game_character_pvp_ledger l
                                    WHERE l.victim_character_id = encode($1,'hex')::uuid
                                      AND l.last_at >= clock_timestamp() - interval '5 minutes'
                                ) AS live_pvp \
                           FROM game_character_progression_state \
                          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(state) = state else {
                        return Ok(Err(CharacterProgressionError::MissingProgressionState));
                    };
                    if numeric_u64(&state, "character_revision")? != root_revision
                        || !stored_context_matches(
                            &state,
                            &request.context,
                            &request.policy_revision,
                            &request.reward_revision,
                        )
                        || !state_matches_root(&state, &root)
                    {
                        return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                    }

                    let held: Vec<String> = sqlx::query_scalar(
                        "SELECT blessing_key COLLATE \"C\" FROM game_character_blessings \
                          WHERE character_id = encode($1,'hex')::uuid ORDER BY 1 LIMIT 33",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_all(&mut *tx)
                    .await?;
                    if held != request.held_blessings {
                        return Ok(Err(CharacterProgressionError::HeldBlessingsMismatch));
                    }

                    let level = u32::try_from(state.try_get::<i64, _>("level")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let world = if (!request.pvp_contributors.is_empty() || state.try_get::<bool, _>("live_pvp")?)
                        && matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
                    {
                        match read_world_field_policy_in_transaction(
                            &mut tx, &durability, fence.runtime_scope,
                            fence.scope_ownership_generation.get(),
                        ).await {
                            Ok(policy) => policy.map(|policy| policy.bind(&tx).mode()),
                            Err(DurabilityError::Unavailable) if !request.pvp_contributors.is_empty() => None,
                            Err(error) => return Err(error),
                        }
                    } else {
                        None
                    };
                    let live_contributors;
                    let contributors = if request.pvp_contributors.is_empty() {
                        live_contributors = match super::super::pvp_live::death_contributors_in_transaction(
                            &mut tx, fence.character_id,
                            world.map_or(oteryn_gameplay_combat_rules::pvp::WorldPvpType::Open, FieldWorldType::combat_type),
                            fence.scope_ownership_generation.get(),
                        ).await {
                            Ok(contributors) => contributors,
                            Err(error) => return Ok(Err(error)),
                        };
                        live_contributors.as_slice()
                    } else {
                        request.pvp_contributors.as_slice()
                    };
                    // Freeze all historical killer names before any public
                    // revision/head lock is acquired by progression/root triggers.
                    let public_players=public_cause::prepare_names(&mut tx,fence.character_id,contributors,request.public_cause).await?;
                    // Protection follows the PvP death rule. Frags, points and the ledger below
                    // keep the contributor rule.
                    let pvp_death = !contributors.is_empty()
                        && oteryn_gameplay_combat_rules::pvp::death::pvp_death(
                            public_players.final_blow_by_player,
                            public_players.damage,
                            recent_damage,
                        );
                    let retro_world = world.map(FieldWorldType::combat_type).filter(|world| world.is_retro());
                    let adventurer_applied = retro_world.is_none() && adventurer::applies(
                        &mut tx, &durability, fence, level, pvp_death,
                    ).await?;
                    let snapshot = CurrentProgressionSnapshot {
                        level,
                        total_experience: ExactI64::new(state.try_get("total_experience")?),
                        skill_progression: (),
                        magic_progression: (),
                    };
                    let twist_key = oteryn_gameplay_combat_rules::pvp::death::TWIST_OF_FATE_KEY;
                    let has_twist = held.iter().any(|key| key == twist_key);
                    let regular_blessings = u8::try_from(
                        held.len().saturating_sub(usize::from(has_twist)),
                    )
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let promoted_with_current_premium =
                        promotion::benefit(&mut tx, fence.character_id, premium).await?;
                    let operation = |regular_blessings| ProgressionOperation::ApplyDeathExperienceLoss {
                        death_occurrence: request.occurrence,
                        death_policy_revision: request.policy.death_policy_revision.clone(),
                        declared_difference_revision: request
                            .policy
                            .declared_difference_revision
                            .clone(),
                        regular_blessings,
                        promoted_with_current_premium,
                    };
                    let opponent_levels = if pvp_death && !adventurer_applied && matches!(world, Some(FieldWorldType::Pvp)) {
                        unfair_fight_opponent_levels(&mut tx, fence, contributors).await?
                    } else { 0 };
                    let stage = |regular_blessings| {
                        crate::domain::progression::calculate_progression_with_opponents(
                            &snapshot,
                            &request.context,
                            &request.policy_revision,
                            &operation(regular_blessings),
                            &request.policy,
                            crate::domain::progression::DeathLossModifiers {
                                bless_reduction_percent: charm_loss.as_ref().map_or(0, |loss| loss.percent),
                                death_rule: world.map_or(DeathExperienceRule::Standard, FieldWorldType::death_experience_rule),
                                opponent_levels,
                            },
                        )
                    };
                    let mut staged = match stage(regular_blessings) {
                        Ok(staged) => staged,
                        Err(error) => {
                            return Ok(Err(CharacterProgressionError::Calculation(error)));
                        }
                    };
                    // What the Store's Death Redemption can give back: the experience that
                    // all regular blessings would have saved at this death.
                    let redeemable = if adventurer_applied
                        || retro_world.is_some_and(|world| world.is_hardcore())
                    {
                        0
                    } else {
                        match stage(crate::domain::death::MAX_REGULAR_BLESSINGS) {
                            Ok(blessed) => {
                                staged.death_experience_lost.get()
                                    - blessed.death_experience_lost.get()
                            }
                            Err(error) => {
                                return Ok(Err(CharacterProgressionError::Calculation(error)));
                            }
                        }
                    };
                    if adventurer_applied {
                        staged.level_after = staged.level_before;
                        staged.experience_after = staged.experience_before;
                        staged.death_experience_lost = ExactI64::new(0);
                    }
                    let committed_revision = root_revision
                        .checked_add(1)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    let build_before = load_death_build(&mut tx, fence.character_id).await?;
                    let build_loss = match prepare_death_build_loss(
                        *formula,
                        build_before,
                        &request.context.content,
                        staged.experience_before,
                        staged.death_experience_lost,
                    ) {
                        Ok(build) => build,
                        Err(error) => return Ok(Err(error)),
                    };
                    let binding = build_loss.as_ref().map_or_else(
                        || binding.clone(),
                        |build| build_command_binding(&binding, build),
                    );

                    // Memory must not count further kills from the value that changes here.
                    crate::durability::experience_gate::direct_write(
                        Some(&node),
                        fence.character_id.as_bytes(),
                    )?;
                    let root_update = sqlx::query(
                        "UPDATE game_character_roots SET character_revision = $2::text::numeric(20,0) \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $3::text::numeric(20,0)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(committed_revision.to_string())
                    .bind(root_revision.to_string())
                    .execute(&mut *tx)
                    .await?;
                    if root_update.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let progression_update = sqlx::query(
                        "UPDATE game_character_progression_state \
                            SET character_revision = $2::text::numeric(20,0), level = $3, \
                                total_experience = $4, harmony = 0, \
                                serene_forced_remaining_micros = 0 \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND character_revision = $5::text::numeric(20,0)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(committed_revision.to_string())
                    .bind(i64::from(staged.level_after))
                    .bind(staged.experience_after.get())
                    .bind(root_revision.to_string())
                    .execute(&mut *tx)
                    .await?;
                    if progression_update.rows_affected() != 1 {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    // The condition owner clears every persistent instance on death.
                    // Invalidate the old logout image in the same fenced transaction.
                    sqlx::query("DELETE FROM game_character_condition_snapshots WHERE character_id=encode($1,'hex')::uuid")
                        .bind(fence.character_id.as_bytes().as_slice())
                        .execute(&mut *tx).await?;
                    if let Some(build) = &build_loss {
                        update_death_build(
                            &mut tx,
                            fence.character_id,
                            request.occurrence,
                            committed_revision,
                            build,
                        ).await?;
                    }
                    let committed_at: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM statement_timestamp())*1000)::bigint",
                    )
                    .fetch_one(&mut *tx)
                    .await?;
                    let skull: Option<i16> = sqlx::query_scalar(
                        "SELECT skull FROM game_character_pvp_state \
                         WHERE character_id = encode($1,'hex')::uuid \
                           AND skull > 0 AND skull_until > clock_timestamp()",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;

                    let effective_red_or_black = skull.is_some()
                        && !(pvp_death && retro_world.is_some_and(|world| world.is_hardcore()));
                    let black_skull = effective_red_or_black && skull == Some(2);
                    let disposition = oteryn_gameplay_combat_rules::pvp::death::blessing_disposition(
                        pvp_death,
                        effective_red_or_black,
                        adventurer_applied,
                        usize::from(regular_blessings),
                        has_twist && retro_world.is_none(),
                    );
                    let after_disposition = match disposition {
                        oteryn_gameplay_combat_rules::pvp::death::BlessingDisposition::KeepAll => held.clone(),
                        oteryn_gameplay_combat_rules::pvp::death::BlessingDisposition::ConsumeRegular => held.iter().filter(|key| key.as_str() == twist_key).cloned().collect(),
                        oteryn_gameplay_combat_rules::pvp::death::BlessingDisposition::ConsumeTwist => held.iter().filter(|key| key.as_str() != twist_key).cloned().collect(),
                    };
                    let candidates: Vec<String> = held.iter().filter(|key| !after_disposition.contains(key)).cloned().collect();
                    let stacked: Vec<String> = sqlx::query_scalar(
                        "SELECT blessing_key FROM game_character_blessing_extra_charges
                         WHERE character_id=encode($1,'hex')::uuid AND blessing_key=ANY($2) ORDER BY blessing_key COLLATE \"C\"",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(&candidates)
                    .fetch_all(&mut *tx)
                    .await?;
                    let blessings_after: Vec<String> = held.iter()
                        .filter(|key| after_disposition.contains(key) || stacked.contains(key))
                        .cloned().collect();
                    let items = match selection_root {
                        Some(root) => Some(items::select(
                            &mut tx, fence.character_id, &request, level,
                            regular_blessings, adventurer_applied, effective_red_or_black, root,
                            committed_at,
                        ).await?),
                        None => None,
                    };
                    let binding = match &items {
                        Some(items) => items::binding(&binding, items),
                        None => binding,
                    };
                    let binding = promotion::bind_charm_loss(&binding, charm_loss.as_ref())?;
                    let death_world = request.death_cell.runtime_scope.world_id();
                    let (death_kind, death_channel, death_instance) = match request.death_cell.runtime_scope {
                        RuntimeScopeRefV1::Channel { channel_id, .. } => (1_i16, Some(channel_id.as_bytes().to_vec()), None),
                        RuntimeScopeRefV1::Instance { instance_id, .. } => (2_i16, None, Some(instance_id.to_vec())),
                    };
                    let receipt = sqlx::query(
                        "INSERT INTO game_character_death_receipts(\
                           death_occurrence_id, command_binding, policy_digest, character_id, \
                           original_character_revision, committed_character_revision, \
                           level_before, level_after, experience_before, experience_after, \
                           experience_lost, blessings_before, blessings_after, \
                           amulet_of_loss_item_id, lost_item_ids, item_selection_root, death_world_id, \
                           death_channel_id, death_spatial_position, death_map_revision, \
                           respawn_position, death_policy_revision, profile_revision, \
                           ruleset_revision, content_revision, simulation_revision, \
                           evidence_revision, declaration_revision, policy_revision, \
                           reward_revision, committed_at, \
                           vocation, magic_level_before, mana_spent_before, fist_level_before, fist_tries_before, club_level_before, club_tries_before, sword_level_before, sword_tries_before, axe_level_before, axe_tries_before, distance_level_before, distance_tries_before, shielding_level_before, shielding_tries_before, fishing_level_before, fishing_tries_before, magic_level_after, mana_spent_after, fist_level_after, fist_tries_after, club_level_after, club_tries_after, sword_level_after, sword_tries_after, axe_level_after, axe_tries_after, distance_level_after, distance_tries_after, shielding_level_after, shielding_tries_after, fishing_level_after, fishing_tries_after, death_scope_kind, death_instance_id, death_scope_generation, stacked_blessings_consumed, black_skull, unfair_reduction_percent) \
                         VALUES (encode($1,'hex')::uuid, $2, $3, encode($4,'hex')::uuid, \
                           $5::text::numeric(20,0), $6::text::numeric(20,0), ($7::bigint[])[1], ($7::bigint[])[2], $9, $10, \
                           $11, $12, $13, $25::text::uuid, $26::text[]::uuid[], $27, encode($14,'hex')::uuid, \
                           encode($15,'hex')::uuid, $16, $17, $18, $19, ($20::text[])[1], ($20::text[])[2], ($20::text[])[3], ($20::text[])[4], \
                           ($20::text[])[5], ($20::text[])[6], ($20::text[])[7], ($20::text[])[8], $21, $22, ($23::bigint[])[1]::integer, ($23::bigint[])[2], ($23::bigint[])[3]::integer, ($23::bigint[])[4], ($23::bigint[])[5]::integer, ($23::bigint[])[6], ($23::bigint[])[7]::integer, ($23::bigint[])[8], ($23::bigint[])[9]::integer, ($23::bigint[])[10], ($23::bigint[])[11]::integer, ($23::bigint[])[12], ($23::bigint[])[13]::integer, ($23::bigint[])[14], ($23::bigint[])[15]::integer, ($23::bigint[])[16], ($24::bigint[])[1]::integer, ($24::bigint[])[2], ($24::bigint[])[3]::integer, ($24::bigint[])[4], ($24::bigint[])[5]::integer, ($24::bigint[])[6], ($24::bigint[])[7]::integer, ($24::bigint[])[8], ($24::bigint[])[9]::integer, ($24::bigint[])[10], ($24::bigint[])[11]::integer, ($24::bigint[])[12], ($24::bigint[])[13]::integer, ($24::bigint[])[14], ($24::bigint[])[15]::integer, ($24::bigint[])[16], $28, encode($29,'hex')::uuid, $30::text::numeric, $31, $32, $8::smallint)",
                    )
                    .bind(request.occurrence.0.as_slice())
                    .bind(&binding)
                    .bind(policy_digest.as_slice())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(root_revision.to_string())
                    .bind(committed_revision.to_string())
                    // WP3 permits at most 32 parameters. Bind the level pair together.
                    .bind(vec![i64::from(staged.level_before), i64::from(staged.level_after)])
                    .bind(crate::domain::progression::unfair_reduction_percent(staged.level_before, opponent_levels))
                    .bind(staged.experience_before.get())
                    .bind(staged.experience_after.get())
                    .bind(staged.death_experience_lost.get())
                    .bind(&held)
                    .bind(&blessings_after)
                    .bind(death_world.as_bytes().as_slice())
                    .bind(death_channel)
                    .bind(&request.death_cell.spatial_position)
                    .bind(&request.death_cell.map_revision)
                    .bind(&request.respawn_position)
                    .bind(&request.policy.death_policy_revision)
                    .bind(vec![
                        request.context.profile.as_str(), request.context.ruleset.as_str(),
                        request.context.content.as_str(), request.context.simulation.as_str(),
                        request.context.evidence.as_str(), request.context.declaration.as_str(),
                        request.policy_revision.as_str(), request.reward_revision.as_str(),
                    ])
                    .bind(committed_at);
                    let receipt = bind_death_build(receipt, build_loss.as_ref())
                        .bind(items.as_ref().and_then(|i| i.amulet.map(items::uuid)))
                        .bind(items.as_ref().map(|i| i.lost.iter().copied().map(items::uuid).collect::<Vec<_>>()).unwrap_or_default())
                        .bind(items.as_ref().map(|i| i.root.to_vec()))
                        .bind(death_kind)
                        .bind(death_instance)
                        .bind(fence.scope_ownership_generation.get().to_string())
                        .bind(&stacked)
                        .bind(black_skull);
                    receipt
                        .execute(&mut *tx)
                        .await?;
                    if redeemable > 0 {
                        sqlx::query(
                            "INSERT INTO game_character_death_redemptions(death_occurrence_id,character_id,redeemable_experience,died_at_ms)
                             VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4)",
                        )
                        .bind(request.occurrence.0.as_slice())
                        .bind(fence.character_id.as_bytes().as_slice())
                        .bind(redeemable)
                        .bind(committed_at)
                        .execute(&mut *tx)
                        .await?;
                    }
                    // M51, Crystal201189f svargrond_arena.lua:259-313:
                    // committed death ends this exact shared-pit occupancy. The
                    // fenced Character root serializes later admissions; replay
                    // returned above and cannot release a subsequent run.
                    if let RuntimeScopeRefV1::Channel { world_id, channel_id } = fence.runtime_scope {
                        sqlx::query("DELETE FROM game_svargrond_pit_leases WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid AND world_id=encode($3,'hex')::uuid AND channel_id=encode($4,'hex')::uuid AND scope_generation=$5::text::numeric")
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(fence.game_session_id.as_bytes().as_slice())
                            .bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
                            .bind(fence.scope_ownership_generation.get().to_string())
                            .execute(&mut *tx).await?;
                    }
                    if let Err(error) =
                        apply_pvp_death_in_transaction(
                            &mut tx,
                            fence.character_id,
                            request.death_cell.runtime_scope.world_id(),
                            request.occurrence.as_bytes(),
                            contributors,
                            request.pvp_contributors.is_empty(),
                            retro_world.map(|world| RetroDeath {
                                world,
                                frag_owners: public_players.frag_owners(),
                            }),
                        )
                        .await
                    {
                        return Ok(Err(error));
                    }
                    public_cause::capture(
                        &mut tx, request.occurrence,
                        pvp_death, request.public_cause, public_players,
                    ).await?;
                    super::super::guild_war::attribute_guild_war_frag_in_transaction(
                        &mut tx,
                        fence.character_id,
                        request.death_cell.runtime_scope.world_id(),
                        request.occurrence.as_bytes(),
                        contributors,
                    )
                    .await?;
                    if !stacked.is_empty() {
                        super::super::store::service_blessings::consume_extra_charges(
                            &mut tx, fence.character_id.as_bytes(), &stacked,
                        ).await?;
                    }
                    let consumed = sqlx::query(
                        "DELETE FROM game_character_blessings \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND NOT (blessing_key = ANY($2))",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(&blessings_after)
                    .execute(&mut *tx)
                    .await?;
                    if usize::try_from(consumed.rows_affected()).ok() != Some(held.len() - blessings_after.len()) {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    sqlx::query(
                        "INSERT INTO game_character_pending_respawns \
                         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(request.occurrence.0.as_slice())
                    .bind(&request.respawn_position)
                    .execute(&mut *tx)
                    .await?;

                    crate::durability::tutorial_death::reset_in_transaction(&mut tx, fence.character_id, &request.respawn_position).await?;
                    let committed = CommittedCharacterDeath {
                        occurrence: request.occurrence,
                        character_id: fence.character_id,
                        original_character_revision: fence.expected_character_revision,
                        committed_character_revision: CharacterRevision::new(committed_revision)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                        level_before: staged.level_before,
                        level_after: staged.level_after,
                        experience_before: staged.experience_before,
                        experience_after: staged.experience_after,
                        experience_lost: staged.death_experience_lost,
                        black_skull,
                        blessings_before: held,
                        blessings_after,
                        death_cell: request.death_cell.clone(),
                        respawn_position: request.respawn_position.clone(),
                        build_loss,
                        items,
                    };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(RuntimeDeathOutcome::Committed {
                        receipt: committed,
                        account_id,
                    }))
                })
            })
            .await?
    }
}

/// Snapshot the levels of damaging opponents under the existing admission fence.
async fn unfair_fight_opponent_levels(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: CurrentCharacterGameplayFence,
    contributors: &[crate::durability::pvp_death_consequences::PvpDeathContributor],
) -> std::result::Result<u64, DurabilityError> {
    use crate::durability::pvp_death_consequences::PvpContributorKind;

    let opponents: Vec<_> = contributors
        .iter()
        .filter(|c| c.kind == PvpContributorKind::Damage)
        .map(|c| c.character_id.as_bytes().to_vec())
        .collect();
    if opponents.is_empty() || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }) {
        return Ok(0);
    }
    let levels: i64 = sqlx::query_scalar(concat!(
        "SELECT COALESCE(sum(p.level), 0)::bigint FROM unnest($1::bytea[]) AS opponent(id) \
         JOIN game_character_roots r ON r.character_id = encode(opponent.id,'hex')::uuid \
         JOIN game_character_progression_state p USING(character_id) \
         WHERE r.world_id = encode($2,'hex')::uuid AND NOT EXISTS ( \
           SELECT 1 FROM game_guild_members attacker \
           JOIN game_guild_members victim ON victim.character_id=encode($3,'hex')::uuid \
           JOIN game_guild_wars w ON w.world_id=r.world_id AND ",
        crate::durability::guild_war::active_war_predicate!(),
        " AND ((w.declaring_guild=attacker.guild_id AND w.opposing_guild=victim.guild_id) \
            OR (w.opposing_guild=attacker.guild_id AND w.declaring_guild=victim.guild_id)) \
           WHERE attacker.character_id=r.character_id)",
    ))
    .bind(&opponents)
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    u64::try_from(levels).map_err(|_| DurabilityError::InvalidStoredState)
}
