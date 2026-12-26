impl DurabilityRoot {
    /// Commit one build change. Exact occurrence replay returns the retained receipt without
    /// reacquiring session authority; the same occurrence with another binding conflicts, and the
    /// binding is compared before replay. A new occurrence is fenced like an XP award, must start
    /// from the stored build (and stance, for a prune), and is refused while a death's respawn is
    /// pending. `after` must hold its progress within its levels under `formula`, and a vocation
    /// choice must be exactly the writer's own conversion of `before` (SKILLS-0 §3.3).
    /// Runtime callers reach it only through a
    /// [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
    pub async fn commit_character_build(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: BuildChangeRequest,
        formula: &dyn BuildFormula,
    ) -> Result<BuildCommitOutcome> {
        self.commit_character_build_with_kit(authority, node, fence, request, formula, None)
            .await
    }

    pub(super) async fn commit_character_build_with_kit(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: BuildChangeRequest,
        formula: &dyn BuildFormula,
        kit: Option<super::starter_grant::NewhavenKit<'_>>,
    ) -> Result<BuildCommitOutcome> {
        self.commit_character_build_on_pass(authority, node, fence, request, formula, kit, None)
            .await
    }

    #[allow(clippy::too_many_arguments, reason = "the existing build proof and a staged holder")]
    pub(in crate::durability) async fn commit_character_build_on_pass(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: BuildChangeRequest,
        formula: &dyn BuildFormula,
        mut kit: Option<super::starter_grant::NewhavenKit<'_>>,
        pass: Option<super::db::IssuedSemanticPass>,
    ) -> Result<BuildCommitOutcome> {
        if kit.is_some()
            && (request.cause != BuildCause::VocationChoice
                || request.before.vocation() != NO_VOCATION)
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if fence.character_lease_generation == 0
            || !request.cause.admits_runtime_scope(fence.runtime_scope)
            || !request.cause.admits(&request.before, &request.after)
            || !normalized(formula, &request.after)
            || request.pruned_stance.as_deref().is_some_and(|stance| {
                request.cause == BuildCause::Training || !valid_revision(stance)
            })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        if request.cause.converts()
            && convert_vocation(formula, &request.before, &request.after.vocation)? != request.after
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let policy_digest = formula.digest();
        let content_revision = formula.content_revision().to_owned();
        let binding = command_binding(&fence, &request, &policy_digest);
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();

        let pass = match pass {
            Some(pass) => pass,
            None => self.issue_semantic_pass_in_turn().await?,
        };
        pass.run_with_context(&mut kit, move |holder, deadline, kit| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;

                    let vocation = request.after.vocation().to_owned();
                    let outcome = apply_build_in_transaction(
                        &mut tx,
                        &node,
                        &fence,
                        request,
                        policy_digest,
                        content_revision,
                        binding,
                        None,
                    )
                    .await?;
                    if outcome.is_ok() {
                        if let Some(kit) = kit
                            && super::starter_grant::grant_newhaven_in_transaction(
                                &mut tx,
                                &recovery,
                                &node,
                                &fence.item_fence(),
                                &vocation,
                                kit,
                            )
                            .await?
                                == super::starter_grant::NewhavenStarterOutcome::NotAdmitted
                        {
                            return Ok(Err(CharacterProgressionError::InvalidInput));
                        }
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(outcome)
                })
            })
            .await?
    }

    /// Resolve an ambiguous build commit by its occurrence (A13 §4.2). This proves only what
    /// committed and never reacquires gameplay authority.
    pub async fn reconcile_character_build(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        occurrence: BuildOccurrence,
    ) -> Result<Option<CommittedBuildChange>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let record = load_receipt(&mut tx, occurrence)
                        .await?
                        .as_ref()
                        .map(decode_receipt)
                        .transpose()?;
                    crate::durability::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(record))
                })
            })
            .await?
    }

    /// Reads this session's trained build and Platform account loyalty in one fenced
    /// transaction. Neither the skill owner nor the account projection is mutated.
    pub async fn read_loyalty_build_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::item_transfer::CurrentCharacterItemFence,
        command: crate::foundation::CommandRef,
        content_digest: [u8; 32],
    ) -> Result<(DurableBuildState, u32)> {
        let (build, points, _) = self
            .read_skill_display_state(authority, node, fence, command, content_digest)
            .await?;
        Ok((build, points))
    }

    /// NX-7: level/XP, trained build and account loyalty from one fenced transaction.
    pub async fn read_skill_display_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::item_transfer::CurrentCharacterItemFence,
        command: crate::foundation::CommandRef,
        content_digest: [u8; 32],
    ) -> Result<(DurableBuildState, u32, Option<SkillDisplayProgression>)> {
        let (build, loyalty, progression) = self
            .read_fenced_skill_state(authority, node, fence, command, content_digest, None)
            .await?;
        Ok((build, loyalty.points, progression))
    }

    /// The committed build and Platform revision used by combat admission and refresh.
    /// Named House residents prove the origin Channel pin and current House custody.
    pub async fn read_combat_loyalty_build(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::item_transfer::CurrentCharacterItemFence,
        content_digest: [u8; 32],
        house_origin: Option<crate::foundation::ChannelId>,
    ) -> Result<(DurableBuildState, CombatLoyaltyProjection)> {
        // The scope fence needs the session identity. The read consumes no command.
        let command_id = crate::foundation::CommandId::new(1)
            .map_err(|_| CharacterProgressionError::InvalidInput)?;
        let command = crate::foundation::CommandRef::new(fence.game_session_id, command_id);
        let (build, loyalty, _) = self
            .read_fenced_skill_state(
                authority,
                node,
                fence,
                command,
                content_digest,
                house_origin,
            )
            .await?;
        Ok((build, loyalty))
    }

    /// The build and loyalty one login projects, from a read connection. The login proves the
    /// Character revision again before it publishes them.
    pub async fn observe_combat_loyalty_build(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::item_transfer::CurrentCharacterItemFence,
        content_digest: [u8; 32],
    ) -> Result<(DurableBuildState, CombatLoyaltyProjection)> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fence.runtime_scope
        else {
            return self
                .read_combat_loyalty_build(authority, node, fence, content_digest, None)
                .await;
        };
        if content_digest == [0; 32] {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let fence = *fence;
        self.run_pooled_read(&mut (), move |connection, deadline, ()| {
            Box::pin(async move {
                use super::character_equipment::{EquipmentError, assert_equipment_content};
                let mut tx =
                    crate::durability::db::begin_observation_transaction(connection, deadline)
                        .await?;
                super::character_authority::observe_recovery_fence(&mut tx, &recovery).await?;
                if super::character_progression::observe_item_only_fence(&mut tx, &fence, &node)
                    .await?
                    .is_err()
                {
                    return Ok(Err(CharacterProgressionError::AuthorityRejected));
                }
                match assert_equipment_content(
                    &mut tx,
                    world_id.as_bytes(),
                    channel_id.as_bytes(),
                    content_digest,
                )
                .await
                {
                    Ok(()) => {}
                    Err(EquipmentError::Rejected(_)) => {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    Err(EquipmentError::Durability(error)) => return Err(error),
                    Err(EquipmentError::Database(error)) => return Err(error.into()),
                }
                let (build, loyalty, _) = load_skill_state(&mut tx, fence.character_id).await?;
                crate::durability::db::commit_semantic_read(tx, deadline).await?;
                Ok(Ok((build, loyalty)))
            })
        })
        .await?
    }

    async fn read_fenced_skill_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: &super::item_transfer::CurrentCharacterItemFence,
        command: crate::foundation::CommandRef,
        content_digest: [u8; 32],
        house_origin: Option<crate::foundation::ChannelId>,
    ) -> Result<(
        DurableBuildState,
        CombatLoyaltyProjection,
        Option<SkillDisplayProgression>,
    )> {
        use super::character_equipment::{
            EquipmentError, HouseEquipmentAccess, assert_house_equipment_content,
        };
        if content_digest == [0; 32] {
            return Err(CharacterProgressionError::AuthorityRejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let fence = *fence;
        self.issue_owned_pass_in_turn(super::db::pass_locks::PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let current = match (fence.runtime_scope, house_origin) {
                        (RuntimeScopeRefV1::Instance { .. }, Some(origin)) => {
                            match assert_house_equipment_content(&mut tx, &node, &fence, *origin.as_bytes(), content_digest, HouseEquipmentAccess::Service).await {
                                Ok(()) => true,
                                Err(EquipmentError::Rejected(_)) => false,
                                Err(EquipmentError::Durability(error)) => return Err(error),
                                Err(EquipmentError::Database(error)) => return Err(error.into()),
                            }
                        }
                        (RuntimeScopeRefV1::Channel { .. }, Some(_)) => false,
                        (RuntimeScopeRefV1::Channel { world_id, channel_id }, None) => {
                            // Same lock order as the existing equipment read; activation
                            // cannot advance between its proof and the projection read.
                            sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:content-activation:' || encode($1::bytea, 'hex')::uuid::text || ':' || encode($2::bytea, 'hex')::uuid::text, 0))")
                                .bind(world_id.as_bytes().as_slice())
                                .bind(channel_id.as_bytes().as_slice())
                                .execute(&mut *tx).await?;
                            if !super::item_transfer::character_item_fence_for_scope_is_current(
                                &mut tx, &node, &fence, command, fence.character_id, fence.runtime_scope,
                            ).await? {
                                return Ok(Err(CharacterProgressionError::AuthorityRejected));
                            }
                            let digest: Option<Vec<u8>> = sqlx::query_scalar(
                                "SELECT server_artifact_digest FROM game_content_activations WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1",
                            ).bind(world_id.as_bytes().as_slice()).bind(channel_id.as_bytes().as_slice())
                                .fetch_optional(&mut *tx).await?;
                            digest.as_deref() == Some(content_digest.as_slice())
                        }
                        (RuntimeScopeRefV1::Instance { .. }, None) => {
                            // Private activities use their own assignment and immutable
                            // content binding; an origin Channel never grants authority.
                            super::item_transfer::assert_activity_item_content(
                                &mut tx, &node, &fence, command, content_digest,
                            ).await?
                        }
                    };
                    if !current {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let (build, loyalty, progression) =
                        load_skill_state(&mut tx, fence.character_id).await?;
                    crate::durability::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok((build, loyalty, progression)))
                })
            })
            .await?
    }

    /// Qualification-only read of reconciled birth provenance. Build receipts that
    /// preserve the vocation, including admission settlement, do not invalidate it.
    pub async fn has_unchanged_bootstrap_vocation(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        vocation: &str,
    ) -> Result<bool> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let vocation = vocation.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let unchanged = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM game_character_roots r \
                           JOIN game_character_operation_receipts o USING (character_id) \
                          WHERE r.character_id = encode($1,'hex')::uuid \
                            AND r.creation_vocation = $2 \
                            AND substring(o.command_binding FROM 1 FOR 1) = decode('04','hex') \
                            AND NOT EXISTS (SELECT 1 FROM game_character_build_receipts b \
                                WHERE b.character_id = r.character_id \
                                  AND b.vocation_before <> b.vocation_after))",
                    )
                    .bind(character_id.as_bytes().as_slice())
                    .bind(vocation)
                    .fetch_one(&mut *tx)
                    .await?;
                    crate::durability::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(unchanged))
                })
            })
            .await?
    }

    /// The admission load (A13 §4.1): the build row a new runtime actor starts from, or the seed
    /// when the Character has none. It writes nothing. A stored value outside the bounds fails
    /// closed with `Unavailable(InvalidStoredState)`.
    pub async fn read_character_build_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<DurableBuildState> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let state = read_current_build_state(&mut tx, character_id).await?;
                    crate::durability::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(state))
                })
            })
            .await?
    }

    /// One fenced holder pass for the build and offline stamina used by training admission.
    /// Both values are decoded from the same locked row and returned only after the read commits.
    /// An error names the step that failed.
    pub async fn read_training_admission_projection(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> std::result::Result<(DurableBuildState, u16), (&'static str, CharacterProgressionError)> {
        use super::offline_training_state::OfflineTrainingState;

        let recovery = authority
            .record_for(self)
            .map_err(|_| ("loop_training_build", CharacterProgressionError::AuthorityRejected))?;
        let pass = self
            .issue_semantic_pass_in_turn().await
            .map_err(|error| ("loop_training_build", error.into()))?;
        let mut step = "loop_training_build";
        let result = pass
            .run_with_context(&mut step, move |holder, deadline, step| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let row = sqlx::query(concat!(
                        "SELECT b.vocation, ", family_columns!("b.", ""),
                        ", ", durable_build_binding_column!(),
                        ", b.stamina_minutes, b.offline_pool_s, b.offline_skill
                         FROM game_character_build_state b
                         WHERE b.character_id = encode($1,'hex')::uuid FOR UPDATE OF b"
                    ))
                    .bind(character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let (build, offline) = match row {
                        Some(row) => {
                            let build = DurableBuildState::stored_with_mana_policy(&row)?;
                            *step = "loop_training_stamina";
                            (build, OfflineTrainingState::decode(&row)?)
                        }
                        None => (DurableBuildState::default(), OfflineTrainingState::default()),
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok((build, offline.stamina_minutes))
                })
            })
            .await;
        result.map_err(|error| (step, error.into()))
    }

    /// Keep the Character revision bracket and its owned reads in one holder pass.
    pub async fn read_character_cast_inputs(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
    ) -> Result<CharacterCastInputs> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let Some(inputs) =
                        read_cast_inputs_in_transaction(&mut tx, character_id).await?
                    else {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(inputs))
                })
            })
            .await?
    }
}

/// `None` when the Character has no live root.
pub(in crate::durability) async fn read_cast_inputs_in_transaction(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    character_id: CharacterId,
) -> std::result::Result<Option<CharacterCastInputs>, DurabilityError> {
    let character = *character_id.as_bytes();
    let Some(before) = read_current_character_in_transaction(tx, character).await? else {
        return Ok(None);
    };
    let build = read_current_build_state(tx, character_id).await?;
    let progression = read_current_progression(tx, character_id).await?;
    let Some(after) = read_current_character_in_transaction(tx, character).await? else {
        return Ok(None);
    };
    Ok(Some(CharacterCastInputs {
        before,
        build,
        progression,
        after,
    }))
}

async fn load_skill_state(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    character: CharacterId,
) -> std::result::Result<
    (
        DurableBuildState,
        CombatLoyaltyProjection,
        Option<SkillDisplayProgression>,
    ),
    DurabilityError,
> {
    let row = sqlx::query(concat!(
        "SELECT b.vocation, ", family_columns!("b.", ""),
        ", ", durable_build_binding_column!(), ", COALESCE(l.loyalty_points,0)::bigint AS loyalty_points, COALESCE(l.platform_revision,0)::bigint AS platform_revision, p.level, p.total_experience, p.profile_revision, p.ruleset_revision, p.content_revision ",
        "FROM game_character_roots r ",
        "LEFT JOIN game_character_build_state b USING(character_id) ",
        "LEFT JOIN game_account_loyalty_projections l ON l.account_id=r.account_id ",
        "LEFT JOIN game_character_progression_state p USING(character_id) ",
        "WHERE r.character_id=encode($1,'hex')::uuid"
    )).bind(character.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    let build = if row.try_get::<Option<String>, _>("vocation")?.is_some() {
        DurableBuildState::stored_with_mana_policy(&row)?
    } else {
        DurableBuildState::default()
    };
    let points = u32::try_from(row.try_get::<i64, _>("loyalty_points")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let platform_revision = u64::try_from(row.try_get::<i64, _>("platform_revision")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let loyalty = CombatLoyaltyProjection { points, platform_revision };
    let progression = row.try_get::<Option<i64>, _>("level")?.map(|level| {
        Ok::<_, DurabilityError>(SkillDisplayProgression {
            level: u32::try_from(level).map_err(|_| DurabilityError::InvalidStoredState)?,
            experience: u64::try_from(row.try_get::<i64, _>("total_experience")?).map_err(|_| DurabilityError::InvalidStoredState)?,
            profile_revision: row.try_get("profile_revision")?,
            ruleset_revision: row.try_get("ruleset_revision")?,
            content_revision: row.try_get("content_revision")?,
        })
    }).transpose()?;
    Ok((build, loyalty, progression))
}

pub(in crate::durability) async fn read_current_build_state(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    character_id: CharacterId,
) -> std::result::Result<DurableBuildState, DurabilityError> {
    Ok(sqlx::query(concat!(
        "SELECT b.vocation, ", family_columns!("b.", ""),
        ", ", durable_build_binding_column!(), " FROM game_character_build_state b
          WHERE b.character_id = encode($1,'hex')::uuid"
    ))
    .bind(character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .map(|row| DurableBuildState::stored_with_mana_policy(&row))
    .transpose()?
    .unwrap_or_default())
}

/// The complete intent (A13 §4.2 "Occurrence key"): character, expected revision, occurrence,
/// cause, before and after values, the stance fields and the formula table digest. Retry-local
/// authority (session, connection, lease and scope generations) is excluded so a replay after a
/// lost response matches.
fn command_binding(
    fence: &CurrentCharacterGameplayFence,
    request: &BuildChangeRequest,
    policy_digest: &[u8; 32],
) -> Vec<u8> {
    let mut semantic = vec![COMMAND_BINDING_VERSION];
    semantic.extend_from_slice(&request.occurrence.0);
    semantic.extend_from_slice(fence.character_id.as_bytes());
    semantic.extend_from_slice(&fence.expected_character_revision.get().to_be_bytes());
    semantic.extend_from_slice(request.cause.key().as_bytes());
    semantic.push(0);
    request.before.encode(&mut semantic);
    request.after.encode(&mut semantic);
    match &request.pruned_stance {
        None => semantic.push(0),
        Some(stance) => {
            semantic.push(1);
            semantic.push(u8::try_from(stance.len()).unwrap_or(u8::MAX));
            semantic.extend_from_slice(stance.as_bytes());
        }
    }
    semantic.extend_from_slice(policy_digest);
    let digest: [u8; 32] = Sha256::digest(&semantic).into();
    let mut binding = Vec::with_capacity(33);
    binding.push(COMMAND_BINDING_VERSION);
    binding.extend_from_slice(&digest);
    binding
}

async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    occurrence: BuildOccurrence,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(concat!(
        "SELECT build_occurrence_id::text, command_binding, character_id::text, \
                original_character_revision::text, committed_character_revision::text, cause, \
                vocation_before, ",
        "ARRAY[",
        family_columns!("", "_before"),
        "]::bigint[] AS families_before",
        ", vocation_after, ",
        "ARRAY[",
        family_columns!("", "_after"),
        "]::bigint[] AS families_after",
        ", stance_before FROM game_character_build_receipts \
          WHERE build_occurrence_id = encode($1,'hex')::uuid"
    ))
    .bind(occurrence.0.as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedBuildChange, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let binding: Vec<u8> = row.try_get("command_binding")?;
    let (legacy_before, legacy_after) = mana_policies(Some(&binding));
    Ok(CommittedBuildChange {
        occurrence: BuildOccurrence(uuid_text(row.try_get("build_occurrence_id")?)?),
        character_id: CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
            .map_err(invalid)?,
        original_character_revision: CharacterRevision::new(numeric_u64(
            row,
            "original_character_revision",
        )?)
        .map_err(invalid)?,
        committed_character_revision: CharacterRevision::new(numeric_u64(
            row,
            "committed_character_revision",
        )?)
        .map_err(invalid)?,
        cause: BuildCause::parse(row.try_get("cause")?)
            .ok_or(DurabilityError::InvalidStoredState)?,
        before: DurableBuildState::stored_array(row, "vocation_before", "families_before")?
            .ok_or(DurabilityError::InvalidStoredState)?
            .with_legacy_mana(legacy_before),
        after: DurableBuildState::stored_array(row, "vocation_after", "families_after")?
            .ok_or(DurabilityError::InvalidStoredState)?
            .with_legacy_mana(legacy_after),
        pruned_stance: row.try_get("stance_before")?,
    })
}
