use super::super::db::commit_semantic_read;
use super::*;
use crate::durability::activity_handoff::boss_room::ROOM_RULES;

/// The names one memorial shows. They fill at most half of the chat lines a session holds.
const MEMORIAL_NAMES: i64 = 200;

pub(super) fn bind_world_context(
    binding: &mut [u8; 33],
    context: &super::super::quest_world_callback::QuestWorldToolContext,
    callback: Option<&oteryn_gameplay_quests::quest::world_callbacks::Callback>,
) -> Result<()> {
    let bytes = serde_json::to_vec(&(context, callback))
        .map_err(|_| CharacterProgressionError::InvalidInput)?;
    let digest = Sha256::new()
        .chain_update(*binding)
        .chain_update(bytes)
        .finalize();
    binding[1..].copy_from_slice(&digest);
    Ok(())
}

/// A later visit on another server replaces the live track value. Each fenced
/// visit also retains its run marker at the same index as its key in the receipt.
pub(super) async fn restore_spike_visits(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    tracks: &mut BTreeMap<String, i64>,
) -> StoredResult<()> {
    use oteryn_gameplay_quests::quest::spike_visits::{is_visit, run_marker};

    let marker = run_marker();
    let candidates: Vec<&str> = tracks
        .iter()
        .filter(|(key, value)| **value > 1 && **value != marker && is_visit(key))
        .map(|(key, _)| key.as_str())
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let visited = sqlx::query_scalar::<_, String>(
        "SELECT DISTINCT visit.site
         FROM game_character_quest_receipts r
         CROSS JOIN LATERAL unnest(r.track_keys, r.values_after) AS visit(site, marker)
         WHERE r.character_id = encode($1,'hex')::uuid
           AND r.quest_key = $4
           AND $3 = ANY(r.values_after)
           AND visit.site = ANY($2::text[]) AND visit.marker = $3",
    )
    .bind(character.as_bytes().as_slice())
    .bind(candidates)
    .bind(marker)
    .bind(super::writer::WRITER.spike)
    .fetch_all(&mut **tx)
    .await?;
    for key in visited {
        tracks.insert(key, marker);
    }
    Ok(())
}

impl DurabilityRoot {
    /// A memorial lists the newest [`MEMORIAL_NAMES`] characters who earned the base outfit in
    /// this world.
    pub async fn quest_memorial_names(
        &self,
        node: &NodeIncarnationProof,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        quest: String,
    ) -> std::result::Result<Vec<String>, DurabilityError> {
        let node = node.clone();
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                if super::super::character_progression::observe_item_only_fence(tx, &fence, &node)
                    .await?
                    .is_err()
                {
                    return Err(DurabilityError::Unavailable);
                }
                let world = fence.runtime_scope.world_id();
                let grants: Vec<&str> = oteryn_gameplay_quests::quest::reward_callbacks::embedded_callbacks()
                    .map_err(|_| DurabilityError::InvalidStoredState)?
                    .iter()
                    .filter(|row| row.quest == quest && row.outfit.as_ref().is_some_and(|grant| grant.addons == 0))
                    .map(|row| row.key.as_str())
                    .collect();
                let names = sqlx::query_scalar(
                    "SELECT name FROM (SELECT c.name, q.character_id FROM game_character_quest_states q
                         JOIN game_character_roots c USING (character_id)
                         WHERE c.world_id=encode($1,'hex')::uuid AND c.lifecycle=1
                           AND q.quest_key=$2
                           AND (q.completed_character_revision IS NOT NULL OR EXISTS (
                               SELECT 1 FROM game_character_quest_receipts r
                               WHERE r.character_id=q.character_id AND r.quest_key=q.quest_key
                                 AND r.transition_key=ANY($3::text[])))
                         ORDER BY (SELECT max(r.committed_at) FROM game_character_quest_receipts r
                                    WHERE r.character_id=q.character_id AND r.quest_key=q.quest_key
                                      AND (r.completes OR r.transition_key=ANY($3::text[]))) DESC NULLS LAST,
                                  q.character_id
                         LIMIT $4) newest ORDER BY character_id",
                )
                .bind(world.as_bytes().as_slice())
                .bind(quest)
                .bind(grants)
                .bind(MEMORIAL_NAMES)
                .fetch_all(&mut **tx)
                .await?;
                Ok(names)
            })
        })
        .await
    }

    /// Time used by quest SET_NOW and elapsed predicates, including the fixture override.
    pub async fn quest_clock_seconds(&self) -> std::result::Result<i64, DurabilityError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(clock) = self.quest_test_clock_handle() {
            let now = clock.load(std::sync::atomic::Ordering::Acquire);
            if now >= 0 {
                return Ok(now);
            }
        }
        self.run_unfenced_look(|tx| {
            Box::pin(async move {
                Ok(
                    sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
                        .fetch_one(&mut **tx)
                        .await?,
                )
            })
        })
        .await
    }

    /// Historical selected item USE is answered by an immutable custody proof
    /// and its exact ingress without reacquiring gameplay authority.
    pub async fn reconcile_quest_carried_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        intent: Vec<u8>,
    ) -> Result<Option<bool>> {
        self.read_quest_tool_receipt(authority, character, command, intent, None)
            .await
    }

    /// Wait for the original ground USE writer before interpreting an absent tool receipt.
    pub async fn reconcile_quest_ground_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        request: QuestTransitionRequest,
        intent: Vec<u8>,
    ) -> Result<Option<bool>> {
        let QuestCause::Use(command) = request.cause else {
            return Err(CharacterProgressionError::InvalidInput);
        };
        self.read_quest_tool_receipt(authority, character, command, intent, Some(request))
            .await
    }

    async fn read_quest_tool_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        intent: Vec<u8>,
        request: Option<QuestTransitionRequest>,
    ) -> Result<Option<bool>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            if let Some(request) = &request {
                lock_receipt_key(&mut tx, character, request).await?;
            }
            let rows = sqlx::query(
                "SELECT proof,item_instance_id,ingress FROM (
                    SELECT c.proof,c.item_instance_id,NULL::bytea AS ingress
                    FROM game_quest_callback_consumptions c
                    LEFT JOIN game_quest_reward_sources s USING(character_id,cause_id,cause_ordinal,transition_key)
                    CROSS JOIN LATERAL (SELECT convert_from(c.proof,'UTF8')::jsonb AS body) p
                    WHERE c.character_id=encode($1,'hex')::uuid AND c.cause_id=encode($2,'hex')::uuid
                      AND c.cause_ordinal=$3::text::numeric
                      AND (
                        ((s.plan ? 'carried_item' OR s.plan ? 'recipe_source')
                          AND c.before_item->>'definition_production_key'=coalesce(s.plan->>'carried_item',s.plan->>'recipe_source'))
                        OR (p.body #>> '{callback,item_on_target,selected_instance}'='true' AND c.location_kind<>'ground'
                          AND (p.body #> '{context,selected_tool,recipe_target}' IS NULL
                            OR p.body #> '{context,selected_tool,source}'=to_jsonb(ARRAY(
                              SELECT get_byte(uuid_send(c.item_instance_id),n)
                              FROM generate_series(0,15) bytes(n) ORDER BY n
                            ))))
                        OR (c.location_kind='ground'
                          AND p.body #>> '{callback,effects,survey,role}'='probe')
                      )
                    UNION ALL
                   SELECT NULL::bytea,p.item_instance_id,p.ingress FROM game_quest_carried_presence p
                    WHERE p.character_id=encode($1,'hex')::uuid AND p.cause_id=encode($2,'hex')::uuid
                      AND p.cause_ordinal=$3::text::numeric
                   UNION ALL
                    SELECT r.proof,r.item_instance_id,NULL::bytea FROM game_quest_world_tool_reads r
                    WHERE r.character_id=encode($1,'hex')::uuid AND r.cause_id=encode($2,'hex')::uuid
                      AND r.cause_ordinal=$3::text::numeric
                    UNION ALL
                    SELECT e.proof,e.item_instance_id,NULL::bytea FROM game_world_change_escort_actions e
                    WHERE e.character_id=encode($1,'hex')::uuid AND e.cause_id=encode($2,'hex')::uuid
                      AND e.cause_ordinal=$3::text::numeric AND NOT e.returned
                    UNION ALL
                    SELECT t.proof,t.item_instance_id,NULL::bytea FROM game_quest_corpse_transforms t
                    WHERE t.character_id=encode($1,'hex')::uuid AND t.cause_id=encode($2,'hex')::uuid
                      AND t.cause_ordinal=$3::text::numeric
                ) bound_tool_proofs LIMIT 2",
            )
                .bind(character.as_bytes().as_slice()).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_all(&mut *tx).await?;
            let answer=match rows.as_slice() {
                [] => sqlx::query_scalar(
                    "SELECT CASE WHEN retained_detector IS NOT NULL THEN detector_intent = $4
                                 ELSE plan #>> '{temporary_creature_use,intent_sha256}' =
                                      encode(sha256($4),'hex') END
                     FROM game_quest_reward_sources
                     WHERE character_id=encode($1,'hex')::uuid AND cause_id=encode($2,'hex')::uuid
                       AND cause_ordinal=$3::text::numeric
                       AND (retained_detector IS NOT NULL OR plan ? 'temporary_creature_use')",
                )
                .bind(character.as_bytes().as_slice())
                .bind(command.game_session_id().as_bytes().as_slice())
                .bind(command.command_id().get().to_string())
                .bind(&intent)
                .fetch_optional(&mut *tx)
                .await?,
                [row]=>{
                    if let Some(stored) = row.try_get::<Option<Vec<u8>>, _>("ingress")? {
                        Some(stored == intent)
                    } else {
                        let proof:serde_json::Value=serde_json::from_slice(&row.try_get::<Vec<u8>,_>("proof")?).map_err(|_|DurabilityError::InvalidStoredState)?;
                        let (selected_source, selected_intent) = if let Some(survey) = proof.pointer("/context/survey") {
                            let use_: super::super::quest_world_callback::SurveyUse = serde_json::from_value(survey.clone())
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            (use_.source, use_.intent)
                        } else if let Some(carried) = proof.get("carried_use") {
                            let use_: super::super::reward_claim_mint::QuestCarriedUse = serde_json::from_value(carried.clone())
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            (use_.source, use_.intent)
                        } else {
                            let selected = proof.pointer("/context/selected_tool").ok_or(DurabilityError::InvalidStoredState)?;
                            let tool: super::super::quest_world_callback::SelectedQuestTool = serde_json::from_value(selected.clone())
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            (tool.source, tool.intent)
                        };
                        let source:sqlx::types::Uuid=row.try_get("item_instance_id")?;
                        if selected_source!=*source.as_bytes() {return Err(DurabilityError::InvalidStoredState);}
                        Some(selected_intent==intent)
                    }
                },
                _=>return Err(DurabilityError::InvalidStoredState),
            };
            if answer.is_none() && let Some(request) = &request
                && load_receipt(&mut tx, character, request).await?.is_some()
            {
                return Err(DurabilityError::InvalidStoredState);
            }
            commit_semantic_read(tx,deadline).await?;
            Ok(Ok(answer))
        })).await?
    }
    /// A cancelled sundial USE may only recover its original receipt; creating a
    /// new admission requires the Channel reservation on the staged player and boss.
    pub async fn reconcile_tomb_entry(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
        context: &super::super::quest_world_callback::QuestWorldToolContext,
    ) -> Result<Option<CommittedQuestTransition>> {
        if callback.key != oteryn_gameplay_quests::quest::koshei_amulet::TOMB_ENTRY {
            return Err(CharacterProgressionError::InvalidInput);
        }
        self.reconcile_world_callback_use(authority, character, command, callback, context)
            .await
    }

    /// Recover only a receipt with the exact original World use proof.
    pub async fn reconcile_world_callback_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
        context: &super::super::quest_world_callback::QuestWorldToolContext,
    ) -> Result<Option<CommittedQuestTransition>> {
        let request = QuestTransitionRequest {
            transition_key: callback.key.clone(),
            cause: QuestCause::Use(command),
        };
        let mut binding = request_binding(character, &request);
        bind_world_context(&mut binding, context, Some(callback))?;
        self.reconcile_quest_binding(authority, character, request, binding)
            .await
    }

    /// Resolve an ambiguous quest commit by its receipt key. This proves only what committed and
    /// never reacquires gameplay authority.
    pub async fn reconcile_character_quest_transition(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        request: QuestTransitionRequest,
    ) -> Result<Option<CommittedQuestTransition>> {
        let binding = request_binding(character, &request);
        self.reconcile_quest_binding(authority, character, request, binding)
            .await
    }

    /// Recover the selected branch from the original NPC exchange's immutable
    /// source receipt, under the same recovery fence as the quest receipt.
    pub async fn reconcile_weighted_npc_exchange(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        request: QuestTransitionRequest,
    ) -> Result<Option<Vec<String>>> {
        if !matches!(request.cause, QuestCause::Command(_)) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let binding = request_binding(character, &request);
        self.reconcile_quest_binding_with_reply(authority, character, request, binding, true)
            .await
            .map(|receipt| receipt.map(|(_, reply)| reply))
    }

    /// A retained native handover freezes its original source fingerprint. This reads
    /// history under recovery authority; it never debits an Item or reauthorizes gameplay.
    pub async fn reconcile_benevola_handover(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        handover: super::super::world_event::changes::counters::benevola::BenevolaHandover,
    ) -> Result<Option<CommittedQuestTransition>> {
        if !handover.valid() {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let request = QuestTransitionRequest {
            transition_key: super::super::world_event::changes::counters::benevola::HANDOVER.into(),
            cause: QuestCause::Command(handover.command),
        };
        let mut binding = request_binding(character, &request);
        handover.bind(&mut binding)?;
        self.reconcile_quest_binding(authority, character, request, binding)
            .await
    }

    /// Receipt-only reconciliation of the exact retained essence source binding.
    pub async fn reconcile_rotten_essence_use(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterGameplayFence,
        input: &super::rotten_essence::RottenEssenceUse,
    ) -> Result<Option<CommittedQuestTransition>> {
        let request = input.request(&fence)?;
        let binding = input.binding(fence.character_id, &request);
        self.reconcile_quest_binding(authority, fence.character_id, request, binding)
            .await
    }

    /// Resolve an original numbered-door observation under its receipt key and captured opening.
    pub async fn reconcile_native_quest_door(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        command: CommandRef,
        opening: &super::native_doors::NativeQuestDoorOpening,
    ) -> Result<Option<CommittedQuestTransition>> {
        let request = QuestTransitionRequest {
            transition_key: opening.transition.clone(),
            cause: QuestCause::Command(command),
        };
        let mut binding = request_binding(character, &request);
        opening.bind(&mut binding);
        self.reconcile_quest_binding(authority, character, request, binding)
            .await
    }

    async fn reconcile_quest_binding(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        request: QuestTransitionRequest,
        binding: [u8; 33],
    ) -> Result<Option<CommittedQuestTransition>> {
        self.reconcile_quest_binding_with_reply(authority, character, request, binding, false)
            .await
            .map(|receipt| receipt.map(|(transition, _)| transition))
    }

    async fn reconcile_quest_binding_with_reply(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        request: QuestTransitionRequest,
        binding: [u8; 33],
        weighted: bool,
    ) -> Result<Option<(CommittedQuestTransition, Vec<String>)>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_receipt_key(&mut tx, character, &request).await?;
                    let Some(row) = load_receipt(&mut tx, character, &request).await? else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
                        return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                    }
                    let committed = decode_receipt(&row)?;
                    let reply = if weighted {
                        let (cause, ordinal) = request.cause.key();
                        let reply: Option<sqlx::types::Json<Vec<String>>> = sqlx::query_scalar(
                            "SELECT plan #> '{weighted_outcome,reply}' FROM game_quest_reward_sources
                             WHERE character_id=encode($1,'hex')::uuid AND cause_id=encode($2,'hex')::uuid
                               AND cause_ordinal=$3::text::numeric AND transition_key=$4",
                        )
                        .bind(character.as_bytes().as_slice()).bind(cause.as_slice())
                        .bind(ordinal.to_string()).bind(&request.transition_key)
                        .fetch_one(&mut *tx).await?;
                        reply.ok_or(DurabilityError::InvalidStoredState)?.0
                    } else {
                        Vec::new()
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(Some((committed, reply))))
                })
            })
            .await?
    }

    /// The first proven Makeshift consume command for each of `transitions`, read in one
    /// semantic pass.
    pub(super) async fn read_makeshift_consumes(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        transitions: [&'static str; 2],
    ) -> Result<[Option<CommandRef>; 2]> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                let mut commands = [None, None];
                for (slot, transition) in commands.iter_mut().zip(transitions) {
                    let row = sqlx::query(
                        "SELECT i.game_session_id::text AS session_id, i.command_id::text AS command_id
                           FROM game_item_consume_transform_records i
                          WHERE i.character_id = encode($1,'hex')::uuid
                            AND i.consume_source AND i.effects->>'kind' = 'cosmetic'
                            AND i.recipe IN ('oteryn:item-cosmetic.i27655.v1',
                                             'oteryn:item-cosmetic.i27656.v1', 'oteryn:item-cosmetic.i27657.v1')
                            AND game_makeshift_item_quest_proven(i.character_id, i.game_session_id, i.command_id, $2)
                          ORDER BY i.occurred_at, i.game_session_id, i.command_id LIMIT 1",
                    )
                    .bind(character.as_bytes().as_slice())
                    .bind(transition)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let cause = row.map(|row| {
                        QuestCause::stored(
                            "use",
                            uuid_text(row.try_get("session_id")?)?,
                            numeric_u64(&row, "command_id")?,
                        )
                    }).transpose()?;
                    *slot = match cause {
                        Some(QuestCause::Use(command)) => Some(command),
                        None => None,
                        _ => return Err(DurabilityError::InvalidStoredState),
                    };
                }
                commit_semantic_read(tx, deadline).await?;
                Ok(commands)
            }))
            .await
            .map_err(Into::into)
    }

    /// The admission load (§7, §12.3): tracks, quest states and open obligations of one
    /// Character. It writes nothing. Over `QUESTSTATE0-RL-01`, `-05`, `-07` or `-08`, or with a
    /// stored value out of shape, it fails closed with `Unavailable(InvalidStoredState)`.
    pub async fn read_character_quest_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
    ) -> Result<QuestStateCopy> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let id = character.as_bytes().as_slice();
                    // One coherent copy: every quest writer and every claim that inserts an
                    // obligation holds `character_root` FOR UPDATE until it commits, so with the
                    // root held FOR SHARE no quest relation of this Character can change between
                    // the reads below. Hold the current World save row too: a save
                    // must not advance the history views between the epoch read and
                    // their subsequent scoped progress reads.
                    let root = sqlx::query(
                        "SELECT r.character_revision::text, \
                                (SELECT a.reset_epoch::text FROM game_world_reset_active a WHERE a.world_id=r.world_id FOR SHARE OF a) AS save_event_epoch \
                           FROM game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid FOR SHARE OF r",
                    )
                    .bind(id)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let pirate_repeat_reported = sqlx::query_scalar::<_, bool>(
                        "SELECT EXISTS(SELECT 1 FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid
                         AND quest_key=$3 AND transition_key=$2)",
                    ).bind(id).bind(PIRATE_REPEAT_REPORT).bind(super::writer::WRITER.grizzly).fetch_one(&mut *tx).await?;
                    let bound = |limit: usize| i64::try_from(limit + 1).unwrap_or(i64::MAX);
                    let over = |rows: &[sqlx::postgres::PgRow], limit: usize| rows.len() > limit;
                    let tracks = sqlx::query(
                        "SELECT track_key, value FROM game_character_quest_tracks \
                          WHERE character_id = encode($1,'hex')::uuid \
                          ORDER BY track_key LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(QUESTSTATE0_RL_01.min(QUESTSTATE0_RL_08_TRACKS)))
                    .fetch_all(&mut *tx)
                    .await?;
                    let states = sqlx::query(
                        "SELECT quest_key, pinned_content_revision, definition_hash, \
                                completed_character_revision IS NOT NULL AS completed \
                           FROM game_character_quest_states \
                          WHERE character_id = encode($1,'hex')::uuid \
                          ORDER BY quest_key LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(QUESTSTATE0_RL_05.min(QUESTSTATE0_RL_08_STATES)))
                    .fetch_all(&mut *tx)
                    .await?;
                    // A current cycle spans multiple saves. Read latest values per
                    // track through the existing counter-qualified receipt view,
                    // independently matching the Character's current World.
                    let counter_progress_limit = QUESTSTATE0_RL_08_TRACKS + QUESTSTATE0_RL_08_STATES;
                    let counter_progress = sqlx::query(
                        "SELECT DISTINCT ON (p.quest_key,t.track_key) p.quest_key, \
                                p.occurrence_generation::text AS occurrence_generation, \
                                bool_or(p.completes) OVER (PARTITION BY p.quest_key) AS completed, \
                                t.track_key,t.value \
                           FROM game_current_counter_quest_progress p \
                           JOIN game_character_roots c ON c.character_id=p.character_id AND c.world_id=p.world_id \
                           LEFT JOIN LATERAL unnest(p.track_keys,p.values_after) AS t(track_key,value) ON true \
                          WHERE p.character_id=encode($1,'hex')::uuid \
                          ORDER BY p.quest_key,t.track_key,p.committed_character_revision DESC LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(counter_progress_limit))
                    .fetch_all(&mut *tx)
                    .await?;
                    // Keep completion-only receipts: LEFT LATERAL retains one
                    // row when the receipt has no tracks. Counter-qualified
                    // history is read above with its longer-lived cycle ID.
                    let save_progress_limit = QUESTSTATE0_RL_08_TRACKS + QUESTSTATE0_RL_08_STATES;
                    let save_progress = sqlx::query(
                        "SELECT DISTINCT ON (p.quest_key,t.track_key) p.quest_key,p.reset_epoch::text, \
                                bool_or(p.completes) OVER (PARTITION BY p.quest_key) AS completed, \
                                t.track_key,t.value \
                           FROM game_current_event_quest_progress p \
                           JOIN game_character_roots c ON c.character_id=p.character_id AND c.world_id=p.world_id \
                           LEFT JOIN game_character_counter_quest_scopes s ON s.character_id=p.character_id AND s.committed_character_revision=p.committed_character_revision AND s.world_id=p.world_id \
                           LEFT JOIN LATERAL unnest(p.track_keys,p.values_after) AS t(track_key,value) ON true \
                          WHERE p.character_id=encode($1,'hex')::uuid AND s.character_id IS NULL \
                          ORDER BY p.quest_key,t.track_key,p.committed_character_revision DESC LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(save_progress_limit))
                    .fetch_all(&mut *tx)
                    .await?;
                    // Defaults describe the pinned definition, not an active
                    // occurrence. A matching reset receipt can come from any
                    // previous World; current progress above still matches the
                    // Character's current World and active save independently.
                    let restart_profiles = sqlx::query(
                        "SELECT DISTINCT ON (p.quest_key) p.quest_key,p.transition_key,p.track_keys,p.values_after \
                           FROM game_character_event_quest_progress p \
                           JOIN game_character_quest_receipts r USING(character_id,committed_character_revision) \
                           JOIN game_character_quest_states q ON q.character_id=p.character_id AND q.quest_key=p.quest_key \
                          WHERE p.character_id=encode($1,'hex')::uuid \
                            AND p.transition_key LIKE 'oteryn:quest-transition/save-event-restart/%' \
                            AND r.definition_hash=q.definition_hash AND r.pinned_content_revision=q.pinned_content_revision \
                          ORDER BY p.quest_key,p.committed_character_revision DESC LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(QUESTSTATE0_RL_08_STATES))
                    .fetch_all(&mut *tx)
                    .await?;
                    let obligations = sqlx::query(
                        "SELECT claim_game_session_id::text, claim_command_id::text, \
                                transition_key, state \
                           FROM game_character_quest_obligations \
                          WHERE character_id = encode($1,'hex')::uuid \
                            AND state IN ('PENDING', 'WAITING_MIGRATION') \
                          ORDER BY created_at, game_character_quest_obligations.claim_game_session_id, game_character_quest_obligations.claim_command_id \
                          LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(QUESTSTATE0_RL_07))
                    .fetch_all(&mut *tx)
                    .await?;
                    let xp_obligations = sqlx::query(
                        "SELECT reward_occurrence_id::text, amount \
                           FROM game_character_quest_xp_obligations \
                          WHERE character_id = encode($1,'hex')::uuid \
                          ORDER BY created_at, game_character_quest_xp_obligations.reward_occurrence_id LIMIT $2",
                    )
                    .bind(id)
                    .bind(bound(QUESTGATE0_RL_10))
                    .fetch_all(&mut *tx)
                    .await?;
                    // The native death owner retains every real Primal damager, including
                    // capped/no-op Hazard results. Read its immutable proof under the same
                    // root lock; no second completion writer or revision change is needed.
                    let primal_completed: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_character_primal_hazard_receipts WHERE character_id=encode($1,'hex')::uuid)",
                    )
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
                    // Crystal primal_menace_killed.lua:10-17 awards storage47855
                    // to every damaging player. The existing Hazard receipt is
                    // the committed source-qualified contributor proof, including
                    // kills that cannot advance an already unlocked Hazard level.
                    // Keep this readonly projection in the same root-locked copy.
                    let primal_killed: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_character_primal_hazard_receipts \
                          WHERE character_id=encode($1,'hex')::uuid)",
                    )
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?;
                    let progress: Option<(i16, bool)> = sqlx::query_as(
                        "SELECT satisfied,returned_at IS NOT NULL FROM game_carried_quest_demands
                         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 ORDER BY season DESC LIMIT 1",
                    ).bind(id).bind(oteryn_gameplay_quests::quest::carried_demand::DEMONS_LULLABY.quest)
                        .fetch_optional(&mut *tx).await?;
                    if over(&tracks, QUESTSTATE0_RL_01.min(QUESTSTATE0_RL_08_TRACKS))
                        || over(&states, QUESTSTATE0_RL_05.min(QUESTSTATE0_RL_08_STATES))
                        || over(&counter_progress, counter_progress_limit)
                        || over(&save_progress, save_progress_limit)
                        || over(&restart_profiles, QUESTSTATE0_RL_08_STATES)
                        || over(&obligations, QUESTSTATE0_RL_07)
                        || over(&xp_obligations, QUESTGATE0_RL_10)
                    {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    let mut copy = QuestStateCopy {
                        pirate_repeat_reported,
                        character_revision: root
                            .as_ref()
                            .map(|row| {
                                CharacterRevision::new(numeric_u64(row, "character_revision")?)
                                    .map_err(|_| DurabilityError::InvalidStoredState)
                            })
                            .transpose()?,
                        save_event_snapshot_valid: true,
                        save_event_epoch: root.as_ref().map(|row|row.try_get::<Option<String>,_>("save_event_epoch"))
                            .transpose()?.flatten().map(|epoch|epoch.parse::<u64>().map_err(|_|DurabilityError::InvalidStoredState)).transpose()?,
                        ..QuestStateCopy::default()
                    };
                    if root.is_some() {
                        // Both durable owners serialize under the same Character root.
                        // Use a fresh statement snapshot after that lock is acquired.
                        let (paid, completed): (i16, i16) = sqlx::query_as(
                            "SELECT COALESCE((SELECT rank FROM game_arena_entry_receipts
                                      WHERE character_id=encode($1,'hex')::uuid
                                      ORDER BY committed_character_revision DESC LIMIT 1),0)::smallint,
                                    COALESCE((SELECT (body->>'completed')::smallint FROM game_character_arena_matches
                                      WHERE character_id=encode($1,'hex')::uuid),0)::smallint",
                        )
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?;
                        let rank = |value| {
                            u8::try_from(value)
                                .ok()
                                .filter(|rank| *rank <= 3)
                                .ok_or(DurabilityError::InvalidStoredState)
                        };
                        copy.observe_arena_journal(rank(paid)?, rank(completed)?);
                    }
                    use oteryn_gameplay_quests::quest::crystal_warlord;
                    let grants: Vec<String> = sqlx::query_scalar(
                        "SELECT u.unlock_key FROM game_character_roots c
                         JOIN game_account_appearance_unlocks u USING (account_id)
                         JOIN game_account_appearance_unlock_receipts r
                           USING (account_id, unlock_key, grant_occurrence_id)
                         WHERE c.character_id = encode($1,'hex')::uuid
                           AND u.unlock_key = ANY($2::text[]) AND r.source_kind = 'item_action'",
                    )
                    .bind(id)
                    .bind(crystal_warlord::GRANTS.as_slice())
                    .fetch_all(&mut *tx)
                    .await?;
                    copy.crystal_warlord_grants =
                        crystal_warlord::GRANTS.map(|grant| grants.iter().any(|earned| earned == grant));
                    for row in &tracks {
                        copy.tracks
                            .insert(row.try_get("track_key")?, row.try_get("value")?);
                    }
                    restore_spike_visits(&mut tx, character, &mut copy.tracks).await?;
                    if let Some((count, returned)) = progress {
                        copy.tracks.insert(
                            oteryn_gameplay_quests::quest::carried_demand::LULLABY_TRACK.into(),
                            i64::from(count) + 1 + i64::from(returned),
                        );
                    }
                    commit_semantic_read(tx, deadline).await?;
                    if primal_killed {
                        let first_kill = copy
                            .tracks
                            .entry(ROOM_RULES.primal_first_kill.into())
                            .or_insert(1);
                        *first_kill = (*first_kill).max(1);
                    }
                    for row in &counter_progress {
                        let quest: String = row.try_get("quest_key")?;
                        if !matches!(quest.as_str(),
                            oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST
                            | oteryn_gameplay_quests::quest::shared_world_progress::DEEPLING_QUEST) {
                            continue;
                        }
                        let generation = numeric_u64(row, "occurrence_generation")?;
                        let progress = copy.counter_quests.entry(quest.clone()).or_insert_with(|| CounterQuestProgress {
                            occurrence_generation: generation,
                            completed: false,
                            tracks: BTreeMap::new(),
                        });
                        if generation == 0 || progress.occurrence_generation != generation {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        progress.completed |= row.try_get::<bool,_>("completed")?;
                        match (row.try_get::<Option<String>,_>("track_key")?,row.try_get::<Option<i64>,_>("value")?) {
                            (Some(track),Some(value)) => {
                                if oteryn_gameplay_quests::quest::shared_world_progress::counter_progress_track(&quest, &track) {
                                    progress.tracks.insert(track,value);
                                }
                            },
                            (None,None) => {},
                            _ => return Err(DurabilityError::InvalidStoredState),
                        }
                    }
                    if copy.counter_quests.len() > QUESTSTATE0_RL_08_STATES
                        || copy.counter_quests.values().map(|progress|progress.tracks.len()).sum::<usize>() > QUESTSTATE0_RL_08_TRACKS {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    for row in &save_progress {
                        let quest: String = row.try_get("quest_key")?;
                        // Legacy counter history without a qualified cycle must
                        // never acquire daily scope by falling back to this view.
                        if matches!(quest.as_str(),
                            oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST
                            | oteryn_gameplay_quests::quest::shared_world_progress::DEEPLING_QUEST) {
                            continue;
                        }
                        let epoch = numeric_u64(row,"reset_epoch")?;
                        let progress = copy.save_events.entry(quest).or_insert_with(|| SaveEventQuestProgress {
                            reset_epoch: epoch,completed:false,tracks:BTreeMap::new(),
                        });
                        if progress.reset_epoch != epoch { return Err(DurabilityError::InvalidStoredState); }
                        progress.completed |= row.try_get::<bool,_>("completed")?;
                        match (row.try_get::<Option<String>,_>("track_key")?,row.try_get::<Option<i64>,_>("value")?) {
                            (Some(track),Some(value)) => {progress.tracks.insert(track,value);}
                            (None,None) => {},
                            _ => return Err(DurabilityError::InvalidStoredState),
                        }
                    }
                    if copy.save_events.len() > QUESTSTATE0_RL_08_STATES
                        || copy.save_events.values().map(|progress|progress.tracks.len()).sum::<usize>() > QUESTSTATE0_RL_08_TRACKS {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    for row in &restart_profiles {
                        let quest: String = row.try_get("quest_key")?;
                        let reset: String = row.try_get("transition_key")?;
                        let keys: Vec<String> = row.try_get("track_keys")?;
                        let defaults: Vec<i64> = row.try_get("values_after")?;
                        if reset != oteryn_gameplay_quests::quest::shared_world_progress::save_event_restart_key(&quest)
                            || keys.is_empty() || keys.len() != defaults.len() {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        copy.save_restart_defaults.insert(quest,keys.into_iter().zip(defaults).collect());
                    }
                    if copy.save_restart_defaults.values().map(BTreeMap::len).sum::<usize>() > QUESTSTATE0_RL_08_TRACKS {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    oteryn_gameplay_quests::quest::monk_shrines::derive_count(&mut copy.tracks);
                    if primal_completed {
                        copy.tracks
                            .entry(super::super::character_hazard::PRIMAL_MENACE_KILLED_TRACK.into())
                            .and_modify(|value| *value = (*value).max(1))
                            .or_insert(1);
                    }
                    if copy.tracks.len() > QUESTSTATE0_RL_08_TRACKS {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    for row in &states {
                        copy.states.insert(
                            row.try_get("quest_key")?,
                            QuestStateRecord {
                                pinned_content_revision: row.try_get("pinned_content_revision")?,
                                definition_hash: row
                                    .try_get::<Vec<u8>, _>("definition_hash")?
                                    .try_into()
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                                completed: row.try_get("completed")?,
                            },
                        );
                    }
                    for row in &obligations {
                        copy.obligations.push(QuestObligationRecord {
                            claim: CommandRef::new(
                                GameSessionId::decode(&uuid_text(
                                    row.try_get("claim_game_session_id")?,
                                )?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                                CommandId::new(numeric_u64(row, "claim_command_id")?)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            ),
                            transition_key: row.try_get("transition_key")?,
                            waiting_migration: row.try_get::<String, _>("state")?
                                == "WAITING_MIGRATION",
                        });
                    }
                    for row in &xp_obligations {
                        copy.xp_obligations.push(QuestXpObligation {
                            occurrence: ExperienceRewardOccurrence::from_bytes(uuid_text(
                                row.try_get("reward_occurrence_id")?,
                            )?)
                            .map_err(|_| DurabilityError::InvalidStoredState)?,
                            amount: row.try_get("amount")?,
                        });
                    }
                    Ok(Ok(copy))
                })
            })
            .await?
    }
}

pub(super) async fn insert_xp_obligation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    request: &QuestTransitionRequest,
    amount: i64,
    pin: &str,
) -> StoredResult<QuestXpObligation> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT substring(int8send(\
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint) FROM 3) \
         || substring(uuid_send(gen_random_uuid()) FROM 7)",
    )
    .fetch_one(&mut **tx)
    .await?;
    let mut occurrence: [u8; 16] = bytes
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    occurrence[6] = 0x70 | (occurrence[6] & 0x0f);
    occurrence[8] = 0x80 | (occurrence[8] & 0x3f);
    let occurrence = ExperienceRewardOccurrence::from_bytes(occurrence)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let (cause_id, ordinal) = request.cause.key();
    let written = sqlx::query(
        "INSERT INTO game_character_quest_xp_obligations(reward_occurrence_id, character_id, \
           cause_id, cause_ordinal, transition_key, amount, pinned_content_revision, created_at) \
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid, \
           $4::text::numeric(20,0), $5, $6, $7, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint)",
    )
    .bind(occurrence.as_bytes().as_slice())
    .bind(character.as_bytes().as_slice())
    .bind(cause_id.as_slice())
    .bind(ordinal.to_string())
    .bind(&request.transition_key)
    .bind(amount)
    .bind(pin)
    .execute(&mut **tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(QuestXpObligation { occurrence, amount })
}

/// Version byte plus SHA-256 over the request only (§5.1): the Character, the cause (kind, id,
/// ordinal) and the transition key. The fence, the revision and the definition are not inputs,
/// so a retry after a reconnect, a revision move or a content change replays.
pub(in super::super) fn request_binding(
    character: CharacterId,
    request: &QuestTransitionRequest,
) -> [u8; 33] {
    let (id, ordinal) = request.cause.key();
    let mut semantic = b"oteryn:quest-transition:request-binding\0".to_vec();
    semantic.push(REQUEST_BINDING_VERSION);
    semantic.extend_from_slice(character.as_bytes());
    semantic.extend_from_slice(request.cause.kind().as_bytes());
    semantic.push(0);
    semantic.extend_from_slice(&id);
    semantic.extend_from_slice(&ordinal.to_be_bytes());
    // Checked keys cannot contain NUL.
    semantic.extend_from_slice(request.transition_key.as_bytes());
    semantic.push(0);
    let mut binding = [REQUEST_BINDING_VERSION; 33];
    binding[1..].copy_from_slice(&Sha256::digest(&semantic));
    binding
}

pub(super) async fn lock_receipt_key(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    request: &QuestTransitionRequest,
) -> StoredResult<()> {
    let (id, ordinal) = request.cause.key();
    let mut key = character.as_bytes().to_vec();
    key.extend_from_slice(&id);
    key.extend_from_slice(&ordinal.to_be_bytes());
    key.extend_from_slice(request.transition_key.as_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:character-quest-receipt:' || encode($1, 'hex'), 0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn load_receipt(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    request: &QuestTransitionRequest,
) -> StoredResult<Option<sqlx::postgres::PgRow>> {
    let (id, ordinal) = request.cause.key();
    // The receipt and, while pending, the quest XP obligation it wrote (QUEST-GATE-0 §5.5).
    Ok(sqlx::query(
        "SELECT r.character_id::text, r.cause_kind, r.cause_id::text, \
                r.cause_ordinal::text, r.transition_key, r.quest_key, r.request_binding, \
                r.pinned_content_revision, r.definition_hash, r.completes, r.track_keys, \
                r.values_before, r.values_after, r.original_character_revision::text, \
                r.committed_character_revision::text, \
                CASE WHEN r.transition_key = 'oteryn:quest-callback/great-dragon-hunt-hoard' \
                     AND r.cause_kind = 'use' THEN ( \
                    SELECT i.definition_production_key FROM game_reward_claim_mint_receipts m \
                    JOIN game_item_instances i USING (item_instance_id) \
                    WHERE m.character_id = r.character_id AND m.game_session_id = r.cause_id \
                      AND m.command_id = r.cause_ordinal AND m.created_xact_id = r.created_xact_id) END AS hoard_reward, \
                x.reward_occurrence_id::text AS xp_occurrence, x.amount AS xp_amount, \
                (SELECT (convert_from(c.proof,'UTF8')::jsonb->>'reward_roll')::integer \
                   FROM game_quest_callback_consumptions c \
                  WHERE c.character_id=r.character_id AND c.cause_id=r.cause_id \
                    AND c.cause_ordinal=r.cause_ordinal AND c.transition_key=r.transition_key \
                    AND convert_from(c.proof,'UTF8')::jsonb ? 'reward_roll' LIMIT 1) AS reward_roll \
           FROM game_character_quest_receipts r \
           LEFT JOIN game_character_quest_xp_obligations x \
             ON x.character_id = r.character_id AND x.cause_id = r.cause_id \
            AND x.cause_ordinal = r.cause_ordinal AND x.transition_key = r.transition_key \
          WHERE r.character_id = encode($1,'hex')::uuid \
            AND r.cause_id = encode($2,'hex')::uuid \
            AND r.cause_ordinal = $3::text::numeric(20,0) AND r.transition_key = $4",
    )
    .bind(character.as_bytes().as_slice())
    .bind(id.as_slice())
    .bind(ordinal.to_string())
    .bind(&request.transition_key)
    .fetch_optional(&mut **tx)
    .await?)
}

pub(super) fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> StoredResult<CommittedQuestTransition> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let keys: Vec<String> = row.try_get("track_keys")?;
    let before: Vec<i64> = row.try_get("values_before")?;
    let after: Vec<i64> = row.try_get("values_after")?;
    if before.len() != keys.len() || after.len() != keys.len() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let original = CharacterRevision::new(numeric_u64(row, "original_character_revision")?)
        .map_err(invalid)?;
    let committed = CharacterRevision::new(numeric_u64(row, "committed_character_revision")?)
        .map_err(invalid)?;
    if original.get().checked_add(1) != Some(committed.get()) {
        return Err(DurabilityError::InvalidStoredState);
    }
    let experience = match (
        row.try_get::<Option<&str>, _>("xp_occurrence")?,
        row.try_get::<Option<i64>, _>("xp_amount")?,
    ) {
        (Some(occurrence), Some(amount)) => Some(QuestXpObligation {
            occurrence: ExperienceRewardOccurrence::from_bytes(uuid_text(occurrence)?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            amount,
        }),
        (None, None) => None,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(CommittedQuestTransition {
        hoard_reward: row.try_get("hoard_reward")?,
        reward_roll: row.try_get("reward_roll")?,
        character_id: CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
            .map_err(invalid)?,
        cause: QuestCause::stored(
            row.try_get("cause_kind")?,
            uuid_text(row.try_get("cause_id")?)?,
            numeric_u64(row, "cause_ordinal")?,
        )?,
        transition_key: row.try_get("transition_key")?,
        quest_key: row.try_get("quest_key")?,
        original_character_revision: original,
        committed_character_revision: committed,
        pinned_content_revision: row.try_get("pinned_content_revision")?,
        definition_hash: row
            .try_get::<Vec<u8>, _>("definition_hash")?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        completes: row.try_get("completes")?,
        changes: keys
            .into_iter()
            .zip(before)
            .zip(after)
            .map(|((track, before), after)| QuestTrackChange {
                track,
                before,
                after,
            })
            .collect(),
        experience,
    })
}

/// The production session copy (QUEST-STATE-0 §7).
impl oteryn_gameplay_quests::quest::log::QuestLogFacts for QuestStateCopy {
    fn pirate_repeat_reported(&self) -> bool {
        self.pirate_repeat_reported
    }

    fn track_value(&self, track: &str) -> Option<i64> {
        use oteryn_gameplay_quests::quest::{arena_completion::JOURNAL_TRACKS, crystal_warlord};

        if let Some(index) = crystal_warlord::TRACKS.iter().position(|key| *key == track) {
            return Some(i64::from(self.crystal_warlord_grants[index]));
        }

        if let Some(index) = JOURNAL_TRACKS.iter().position(|key| *key == track) {
            // Crystal 201189f8 halvar.lua:100–107 and movements_arena_pit.lua:44–47.
            let rank = index + 1;
            let value = if rank <= usize::from(self.arena_completed_rank) {
                2
            } else {
                i64::from(rank <= usize::from(self.arena_paid_rank))
            };
            return Some(value.max(self.tracks().get(track).copied().unwrap_or(0)));
        }
        for (quest, defaults) in &self.save_restart_defaults {
            if let Some(initial) = defaults.get(track) {
                return self.save_event_snapshot_valid.then(|| {
                    self.save_events
                        .get(quest)
                        .and_then(|progress| progress.tracks.get(track))
                        .copied()
                        .unwrap_or(*initial)
                });
            }
        }
        for helper in [
            oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST,
            oteryn_gameplay_quests::quest::shared_world_progress::DEEPLING_QUEST,
        ] {
            if oteryn_gameplay_quests::quest::shared_world_progress::counter_progress_track(
                helper, track,
            ) {
                return self.save_event_snapshot_valid.then(|| {
                    self.counter_quests
                        .get(helper)
                        .and_then(|progress| progress.tracks.get(track))
                        .copied()
                        .unwrap_or(0)
                });
            }
        }
        self.tracks().get(track).copied()
    }

    fn quest_state(
        &self,
        quest: &str,
    ) -> Option<oteryn_gameplay_quests::quest::log::QuestLogState<'_>> {
        use oteryn_gameplay_quests::quest::carried_demand::{DEMONS_LULLABY, LULLABY_TRACK};
        if quest == DEMONS_LULLABY.quest {
            return (self.tracks.get(LULLABY_TRACK).copied()? == DEMONS_LULLABY.last_stage())
                .then_some(oteryn_gameplay_quests::quest::log::QuestLogState {
                    pinned_content_revision: "",
                    completed: true,
                });
        }
        let state = self.states().get(quest)?;
        if let Some(helper) =
            oteryn_gameplay_quests::quest::authored_bindings::counter_helper_quest(quest)
        {
            let personal =
                oteryn_gameplay_quests::quest::world_change_journals::hive_journal_completion(
                    quest,
                    self.tracks(),
                );
            if personal.is_none() && !self.save_event_snapshot_valid {
                return None;
            }
            let shared = self.save_event_snapshot_valid
                && self
                    .counter_quests
                    .get(helper)
                    .is_some_and(|progress| progress.completed);
            return Some(oteryn_gameplay_quests::quest::log::QuestLogState {
                pinned_content_revision: &state.pinned_content_revision,
                completed: personal.unwrap_or(shared),
            });
        }
        let scoped = self.save_restart_defaults.contains_key(quest);
        if scoped && !self.save_event_snapshot_valid {
            return None;
        }
        Some(oteryn_gameplay_quests::quest::log::QuestLogState {
            pinned_content_revision: &state.pinned_content_revision,
            completed: if scoped {
                self.save_events
                    .get(quest)
                    .is_some_and(|progress| progress.completed)
            } else {
                state.completed
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_quests::quest::log::QuestLogFacts;

    #[test]
    fn spike_visits_survive_another_process_crediting_the_same_site()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        use oteryn_gameplay_quests::quest::spike_visits::run_marker;
        use sqlx::Connection;

        let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
            return Ok(());
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let mut conn = sqlx::PgConnection::connect(&admin).await?;
                let mut tx = conn.begin().await?;
                sqlx::query(
                    "CREATE TEMP TABLE game_character_quest_receipts (
                        character_id uuid, quest_key text, track_keys text[], values_after bigint[])",
                )
                .execute(&mut *tx)
                .await?;

                let character = CharacterId::from_bytes([
                    0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1,
                ])?;
                let prefix = "oteryn:quest-progress/quest/u10_20/spike_task_quest/";
                let sites = [
                    format!("{prefix}undercover/a_wyrm"),
                    format!("{prefix}middle_mushroom/32163-32711-11"),
                    format!("{prefix}undercover/a_drillworm"),
                ];
                let current = run_marker();
                let other = if current == 2 { 3 } else { 2 };
                for (keys, marker) in [(&sites[..2], current), (&sites[..], other)] {
                    sqlx::query(
                        "INSERT INTO game_character_quest_receipts VALUES
                         (encode($1,'hex')::uuid,'oteryn:quest.spike_task',$2,$3)",
                    )
                    .bind(character.as_bytes().as_slice())
                    .bind(keys)
                    .bind(vec![marker; keys.len()])
                    .execute(&mut *tx)
                    .await?;
                }
                let mut tracks = sites.iter().map(|key| (key.clone(), other)).collect();
                restore_spike_visits(&mut tx, character, &mut tracks).await?;
                assert_eq!(tracks[&sites[0]], current);
                assert_eq!(tracks[&sites[1]], current);
                assert_eq!(tracks[&sites[2]], other);
                Ok(())
            })
    }

    #[test]
    fn hive_checkpoint_shows_the_unfinished_personal_journal() -> std::result::Result<(), String> {
        let quest = "oteryn:quest.authored.hive_born_world_change";
        let phase = "oteryn:quest-progress/world-change-journal/hive_born/phase";
        let helper = oteryn_gameplay_quests::quest::shared_world_progress::HIVE_QUEST;
        let mut copy = QuestStateCopy {
            save_event_snapshot_valid: true,
            ..QuestStateCopy::default()
        };
        copy.states.insert(
            quest.into(),
            QuestStateRecord {
                pinned_content_revision: "content-1".into(),
                definition_hash: [0; 32],
                completed: false,
            },
        );
        copy.counter_quests.insert(
            helper.into(),
            CounterQuestProgress {
                occurrence_generation: 1,
                completed: true,
                tracks: BTreeMap::new(),
            },
        );
        assert!(copy.quest_state(quest).is_some_and(|state| state.completed));
        copy.tracks.insert(phase.into(), 4);
        let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(|error| format!("{error:?}"))?;
        let logs = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&state)?;
        let index = logs
            .content
            .titles(&copy)
            .into_iter()
            .find(|(_, title)| title.contains("Hive Born"))
            .ok_or("Hive journal in the quest list")?
            .0;
        let line = logs.content.line(&copy, index).ok_or("Hive quest line")?;
        assert!(line.missions.iter().any(|mission| !mission.done));
        assert!(
            !line.completed,
            "shared completion cannot finish the personal journal"
        );
        copy.tracks.insert(phase.into(), 7);
        assert!(
            logs.content
                .line(&copy, index)
                .is_some_and(|line| line.completed)
        );
        Ok(())
    }
}
