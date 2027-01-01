//! Native death descendants join the existing XP transaction and shared Quest persistence.
use super::*;
use oteryn_gameplay_quests::quest::{
    death_objectives::{self, DeathObjective},
    kill_objectives::KillObjective,
};

/// Captured from a committed native death and a sealed objective or damage witness.
/// No wire command can construct the sealed death identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeObjectiveDeath {
    death: Vec<u8>,
    character: CharacterId,
    position: (i32, i32, i16),
    observed_revision: u64,
    phase: i64,
    spawn_origin: Option<(i32, i32, i16)>,
    damage_witness: Option<DamageWitness>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DamageWitness {
    Overlord,
    GraveBoss,
}

impl NativeObjectiveDeath {
    pub fn capture(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        target: crate::foundation::ExactActorRef,
        character: CharacterId,
        observed_revision: u64,
        phase: i64,
    ) -> Option<Self> {
        if observed_revision == 0 {
            return None;
        }
        let (death, at) = runtime.borrow_combat_death().projected_death(target).ok()?;
        Some(Self {
            death: super::super::party_kill_xp::encode_death_key(death),
            character,
            position: (at.x, at.y, at.floor),
            observed_revision,
            phase,
            spawn_origin: None,
            damage_witness: None,
        })
    }

    /// Damage eligibility is sealed independently of the optional quest cache.
    pub fn capture_overlord(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        target: crate::foundation::ExactActorRef,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Option<Self> {
        Self::capture_damage(runtime, target, actor, session, 0, DamageWitness::Overlord)
    }

    pub fn capture_grave_boss(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        target: crate::foundation::ExactActorRef,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        observed_revision: u64,
    ) -> Option<Self> {
        if observed_revision == 0 {
            return None;
        }
        Self::capture_damage(
            runtime,
            target,
            actor,
            session,
            observed_revision,
            DamageWitness::GraveBoss,
        )
    }

    fn capture_damage(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        target: crate::foundation::ExactActorRef,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
        observed_revision: u64,
        witness: DamageWitness,
    ) -> Option<Self> {
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        let character = CharacterId::from_bytes(*lease.character_id().as_bytes()).ok()?;
        if !runtime
            .all_source_player_damage_shares(target)
            .ok()?
            .iter()
            .any(|share| {
                share.actor == actor
                    && share.character.as_bytes() == character.as_bytes()
                    && share.total > 0
            })
        {
            return None;
        }
        let (death, at) = runtime.borrow_combat_death().projected_death(target).ok()?;
        Some(Self {
            death: super::super::party_kill_xp::encode_death_key(death),
            character,
            position: (at.x, at.y, at.floor),
            observed_revision,
            phase: 0,
            spawn_origin: None,
            damage_witness: Some(witness),
        })
    }

    /// Exact-origin goals additionally bind the immutable native spawn cell.
    pub fn capture_goal(
        runtime: &mut crate::foundation::ChannelRuntimeV1,
        target: crate::foundation::ExactActorRef,
        character: CharacterId,
        observed_revision: u64,
    ) -> Option<Self> {
        let origin = runtime.creature_death_spawn_cell(target)?;
        let mut source = Self::capture(runtime, target, character, observed_revision, 0)?;
        source.spawn_origin = Some((origin.x, origin.y, origin.floor));
        Some(source)
    }

    fn occurrence(
        &self,
    ) -> Result<super::super::character_progression::ExperienceRewardOccurrence> {
        let hash = Sha256::new()
            .chain_update(b"oteryn:quest-native-death:v1")
            .chain_update(&self.death)
            .chain_update(self.character.as_bytes())
            .finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&hash[..16]);
        id[6] = (id[6] & 15) | 0x70;
        id[8] = (id[8] & 63) | 0x80;
        super::super::character_progression::ExperienceRewardOccurrence::from_bytes(id)
    }

    pub(super) fn bind(&self, binding: &mut [u8; 33]) -> Result<()> {
        let hash = Sha256::new()
            .chain_update(*binding)
            .chain_update(&self.death)
            .chain_update(self.character.as_bytes())
            .chain_update(self.position.0.to_be_bytes())
            .chain_update(self.position.1.to_be_bytes())
            .chain_update(self.position.2.to_be_bytes())
            .chain_update(self.observed_revision.to_be_bytes())
            .chain_update(self.phase.to_be_bytes())
            .finalize();
        binding[1..].copy_from_slice(&hash);
        if let Some((x, y, floor)) = self.spawn_origin {
            let hash = Sha256::new()
                .chain_update(*binding)
                .chain_update(x.to_be_bytes())
                .chain_update(y.to_be_bytes())
                .chain_update(floor.to_be_bytes())
                .finalize();
            binding[1..].copy_from_slice(&hash);
        }
        if let Some(witness) = self.damage_witness {
            let domain: &[u8] = match witness {
                DamageWitness::Overlord => b"oteryn:overlord-damager:v1",
                DamageWitness::GraveBoss => b"oteryn:grave-boss-damager:v1",
            };
            let hash = Sha256::new()
                .chain_update(*binding)
                .chain_update(domain)
                .finalize();
            binding[1..].copy_from_slice(&hash);
        }
        Ok(())
    }
}

enum Binding {
    Overlord(&'static oteryn_gameplay_quests::quest::source_deaths::Rule),
    GraveBoss(&'static DeathObjective),
    Objective(KillObjective),
    Goal(&'static oteryn_gameplay_quests::quest::native_kill_goals::Goal),
}

impl Binding {
    fn resolve(key: &str) -> Result<Self> {
        if let Some(rule) = oteryn_gameplay_quests::quest::source_deaths::rule(key)
            && oteryn_gameplay_quests::quest::source_deaths::overlord(&rule.creature).is_some()
        {
            return Ok(Self::Overlord(rule));
        }
        if death_objectives::is_grave_boss(key) {
            return death_objectives::load()
                .map_err(|_| CharacterProgressionError::InvalidInput)?
                .iter()
                .find(|rule| rule.key == key)
                .map(Self::GraveBoss)
                .ok_or(CharacterProgressionError::InvalidInput);
        }
        if let Some(rule) = oteryn_gameplay_quests::quest::kill_objectives::binding(key) {
            return Ok(Self::Objective(rule));
        }
        oteryn_gameplay_quests::quest::native_kill_goals::load()
            .map_err(|_| CharacterProgressionError::InvalidInput)?
            .iter()
            .find(|goal| goal.key == key)
            .map(Self::Goal)
            .ok_or(CharacterProgressionError::InvalidInput)
    }

    fn quest(&self) -> &str {
        match self {
            Self::Overlord(rule) => &rule.quest,
            Self::GraveBoss(rule) => &rule.quest,
            Self::Objective(rule) => rule.quest,
            Self::Goal(goal) => &goal.quest,
        }
    }

    fn phase_track(&self) -> &str {
        match self {
            Self::Overlord(rule) => &rule.effects[0].track,
            Self::GraveBoss(rule) => &rule.stage,
            Self::Objective(rule) => rule.phase_track,
            Self::Goal(goal) => &goal.phase,
        }
    }

    fn damage_witness(&self) -> Option<DamageWitness> {
        match self {
            Self::Overlord(_) => Some(DamageWitness::Overlord),
            Self::GraveBoss(_) => Some(DamageWitness::GraveBoss),
            Self::Objective(_) | Self::Goal(_) => None,
        }
    }

    fn creatures(&self, source: &NativeObjectiveDeath) -> Vec<&str> {
        match self {
            Self::Overlord(rule) => vec![rule.creature.as_str()],
            Self::GraveBoss(rule)
                if rule.matches(
                    &rule.creature,
                    source.position.0,
                    source.position.1,
                    source.position.2,
                ) =>
            {
                vec![rule.creature.as_str()]
            }
            Self::Objective(rule)
                if source.phase == rule.phase_before
                    && rule.contains(source.position.0, source.position.1, source.position.2) =>
            {
                vec![rule.creature]
            }
            Self::Goal(goal) if source.phase == 0 => goal
                .origins
                .iter()
                .filter_map(|origin| {
                    (source.spawn_origin
                        == Some((
                            i32::from(origin.x),
                            i32::from(origin.y),
                            i16::from(origin.floor),
                        )))
                    .then_some(origin.creature.as_str())
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Called by the existing native XP transaction, with its Character slots and
/// scope/recovery authority held. A new write must observe that transaction's
/// own death audit; an exact receipt replay makes no fresh grant.
pub async fn apply_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    transition_key: &str,
    source: &NativeObjectiveDeath,
    catalogue: &QuestStateCatalogue,
) -> Result<Option<CommittedQuestTransition>> {
    apply_batch_in_transaction(tx, node, fence, &[(transition_key, source)], catalogue).await
}

/// Same-death, same-quest descendants share one bounded Quest receipt/revision.
/// The primary key and original binding remain unchanged for a single component.
/// A composite binding seals every sorted, closed component and native proof.
pub async fn apply_batch_in_transaction(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    requests: &[(&str, &NativeObjectiveDeath)],
    catalogue: &QuestStateCatalogue,
) -> Result<Option<CommittedQuestTransition>> {
    let limit = oteryn_gameplay_quests::quest::QUESTSTATE0_RL_02;
    if requests.is_empty() || requests.len() > limit {
        return Err(CharacterProgressionError::InvalidInput);
    }
    let mut components = requests.to_vec();
    components.sort_unstable_by_key(|(key, _)| *key);
    if components.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(CharacterProgressionError::InvalidInput);
    }
    let &(transition_key, source) = components
        .first()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let rule = Binding::resolve(transition_key)?;
    let mut rules = Vec::new();
    let mut transitions = Vec::new();
    for (key, proof) in &components {
        let component = Binding::resolve(key)?;
        let transition = catalogue
            .transition(key)
            .ok_or(CharacterProgressionError::InvalidInput)?;
        if component.damage_witness() != proof.damage_witness
            || component.quest() != rule.quest()
            || transition.quest != rule.quest()
            || transition.experience.is_some()
            || transition.completes
            || proof.death != source.death
            || proof.character != fence.character_id
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        rules.push(component);
        transitions.push(transition);
    }
    let request = QuestTransitionRequest {
        transition_key: transition_key.into(),
        cause: QuestCause::CreatureDeath(source.occurrence()?),
    };
    let mut binding = request_binding(fence.character_id, &request);
    source.bind(&mut binding)?;
    if components.len() > 1 {
        let mut hash = Sha256::new()
            .chain_update(b"oteryn:quest-native-components:v1")
            .chain_update(binding);
        for (key, proof) in &components {
            let component_request = QuestTransitionRequest {
                transition_key: (*key).into(),
                cause: request.cause,
            };
            let mut component_binding = request_binding(fence.character_id, &component_request);
            proof.bind(&mut component_binding)?;
            hash.update((key.len() as u64).to_be_bytes());
            hash.update(key.as_bytes());
            hash.update(component_binding);
        }
        binding[1..].copy_from_slice(&hash.finalize());
    }
    lock_receipt_key(tx, fence.character_id, &request).await?;
    if let Some(row) = load_receipt(tx, fence.character_id, &request).await? {
        if row
            .try_get::<Vec<u8>, _>("request_binding")
            .map_err(DurabilityError::from)?
            != binding
        {
            return Err(CharacterProgressionError::ConflictingOccurrence);
        }
        return Ok(Some(decode_receipt(&row)?));
    }
    if matches!(rule, Binding::Overlord(_)) {
        let death = boss_death_id(source, &fence)?;
        let previous: Option<Vec<u8>> = sqlx::query_scalar("SELECT request_binding FROM game_boss_death_quest_skips WHERE world_id=encode($1,'hex')::uuid AND death_id=encode($2,'hex')::uuid AND character_id=encode($3,'hex')::uuid AND quest_key=$4")
            .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(death.as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(rule.quest()).fetch_optional(&mut **tx).await.map_err(DurabilityError::from)?;
        if let Some(previous) = previous {
            if previous != binding {
                return Err(CharacterProgressionError::ConflictingOccurrence);
            }
            return Ok(None);
        }
    }
    let row = sqlx::query("SELECT character_revision::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await.map_err(DurabilityError::from)?;
    let mut current = fence;
    current.expected_character_revision =
        CharacterRevision::new(numeric_u64(&row, "character_revision")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    let root = assert_gameplay_fence(tx, &current, node).await??;
    for ((_, proof), component) in components.iter().zip(&rules) {
        if !authorize(tx, &current, &request, component, proof).await? {
            if matches!(component, Binding::GraveBoss(_)) {
                return Ok(None);
            }
            return Err(CharacterProgressionError::AuthorityRejected);
        }
    }
    let progression = sqlx::query("SELECT character_revision::text, level, total_experience, profile_revision, ruleset_revision, content_revision, simulation_revision, evidence_revision, declaration_revision, policy_revision, reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await.map_err(DurabilityError::from)?;
    if numeric_u64(&progression, "character_revision")? != root.revision
        || !state_matches_root(&progression, &root)
        || progression
            .try_get::<String, _>("content_revision")
            .map_err(DurabilityError::from)?
            != catalogue.content_revision()
    {
        return Err(CharacterProgressionError::ProgressionContextMismatch);
    }
    let state = sqlx::query("SELECT pinned_content_revision, definition_hash, completed_character_revision IS NOT NULL AS completed FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).bind(rule.quest()).fetch_optional(&mut **tx).await.map_err(DurabilityError::from)?;
    let state_exists = state.is_some();
    let (hash, pin) = if let Some(state) = state {
        let hash: [u8; 32] = state
            .try_get::<Vec<u8>, _>("definition_hash")
            .map_err(DurabilityError::from)?
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if catalogue.definition_hash(rule.quest()) != Some(hash)
            && (matches!(rule, Binding::Overlord(_) | Binding::GraveBoss(_))
                || !state
                    .try_get::<bool, _>("completed")
                    .map_err(DurabilityError::from)?)
        {
            if matches!(rule, Binding::GraveBoss(_)) {
                if oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                    catalogue,
                    rule.quest(),
                    &hash,
                )
                .is_none()
                {
                    return Ok(None);
                }
            } else if !matches!(rule, Binding::Overlord(_)) {
                return Err(CharacterProgressionError::ProgressionContextMismatch);
            } else if oteryn_gameplay_quests::quest::npc_rules::legacy_defaults(
                catalogue,
                rule.quest(),
                &hash,
            )
            .is_none()
            {
                let death = boss_death_id(source, &current)?;
                sqlx::query("INSERT INTO game_boss_death_quest_skips(world_id,death_id,character_id,quest_key,definition_hash,request_binding,reason) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,$5,$6,'incompatible_definition') ON CONFLICT(world_id,death_id,character_id,quest_key) DO NOTHING")
                    .bind(current.runtime_scope.world_id().as_bytes().as_slice()).bind(death.as_slice()).bind(current.character_id.as_bytes().as_slice()).bind(rule.quest()).bind(hash.as_slice()).bind(binding.as_slice()).execute(&mut **tx).await.map_err(DurabilityError::from)?;
                return Ok(None);
            }
        }
        (
            hash,
            state
                .try_get::<String, _>("pinned_content_revision")
                .map_err(DurabilityError::from)?,
        )
    } else {
        if !matches!(rule, Binding::Overlord(_))
            || !capacity::new_state_fits(tx, fence.character_id).await?
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        (
            catalogue
                .definition_hash(rule.quest())
                .ok_or(CharacterProgressionError::InvalidInput)?,
            catalogue.content_revision().to_owned(),
        )
    };
    let transition = *transitions
        .first()
        .ok_or(CharacterProgressionError::InvalidInput)?;
    let mut keys: Vec<&str> = transitions
        .iter()
        .flat_map(|transition| {
            transition
                .effects
                .iter()
                .map(|effect| effect.track.as_str())
        })
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let rows = sqlx::query("SELECT track_key, quest_key, value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[]) ORDER BY track_key FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).bind(&keys).fetch_all(&mut **tx).await.map_err(DurabilityError::from)?;
    let mut stored = BTreeMap::new();
    for row in &rows {
        if row
            .try_get::<String, _>("quest_key")
            .map_err(DurabilityError::from)?
            != rule.quest()
        {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        stored.insert(
            row.try_get::<String, _>("track_key")
                .map_err(DurabilityError::from)?,
            row.try_get("value").map_err(DurabilityError::from)?,
        );
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM transaction_timestamp()))::bigint")
            .fetch_one(&mut **tx)
            .await
            .map_err(DurabilityError::from)?;
    let mut merged: BTreeMap<String, QuestTrackChange> = BTreeMap::new();
    for component in &transitions {
        let evaluated = match catalogue.evaluate(component, &stored, now) {
            Ok(changes) => changes,
            Err(QuestRefusal::StageMismatch | QuestRefusal::OutOfRange) => continue,
            Err(_) => return Err(CharacterProgressionError::InvalidInput),
        };
        for change in evaluated {
            if let Some(previous) = merged.get(&change.track) {
                if previous.before != change.before || previous.after != change.after {
                    return Err(CharacterProgressionError::InvalidInput);
                }
            } else {
                merged.insert(change.track.clone(), change);
            }
        }
    }
    if merged.is_empty() {
        // A retained capture may have capped while awaiting this death's XP
        // turn. Seal the no-grant result now: a later XP replay cannot rely on
        // a fresh-death audit or retroactively re-evaluate old eligibility.
        let phase = rule.phase_track();
        let definition = catalogue
            .track(phase)
            .ok_or(CharacterProgressionError::InvalidInput)?;
        let value = stored.get(phase).copied().unwrap_or(definition.initial);
        if !(definition.min..=definition.max).contains(&value) {
            return Err(DurabilityError::InvalidStoredState.into());
        }
        merged.insert(
            phase.into(),
            QuestTrackChange {
                track: phase.into(),
                before: value,
                after: value,
            },
        );
    }
    if merged.len() > limit {
        return Err(CharacterProgressionError::InvalidInput);
    }
    let changes: Vec<_> = merged.into_values().collect();
    let changed_keys: Vec<_> = changes.iter().map(|change| change.track.as_str()).collect();
    let present = changes
        .iter()
        .filter(|change| stored.contains_key(&change.track))
        .count();
    if !capacity::tracks_fit(tx, fence.character_id, &changed_keys, present).await? {
        return Err(CharacterProgressionError::InvalidInput);
    }
    super::persist::persist(
        tx,
        super::persist::QuestWrite {
            character: fence.character_id,
            root_revision: root.revision,
            request: &request,
            transition,
            pin: &pin,
            hash: &hash,
            changes: &changes,
            binding: &binding,
            state_exists,
        },
    )
    .await?;
    let row = load_receipt(tx, fence.character_id, &request)
        .await?
        .ok_or(DurabilityError::InvalidStoredState)?;
    Ok(Some(decode_receipt(&row)?))
}

async fn authorize(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    rule: &Binding,
    source: &NativeObjectiveDeath,
) -> StoredResult<bool> {
    if (!matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        && !matches!(rule, Binding::GraveBoss(_)))
        || source.character != fence.character_id
        || rule.creatures(source).is_empty()
        || !super::super::party_kill_xp::death_matches_fence(&source.death, fence)
        || !matches!(request.cause, QuestCause::CreatureDeath(id)
            if source.occurrence().is_ok_and(|expected| id == expected))
    {
        return Ok(false);
    }
    if let Binding::GraveBoss(objective) = rule {
        let death = boss_death_id(source, fence)?;
        // The canonical receipt must belong to this transaction. When the
        // private table is admitted, the chest constraint also checks the
        // successful, nonempty recipient census against the rows at commit.
        return sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_boss_death_settlements d
             JOIN game_character_quest_states q ON q.character_id=encode($4,'hex')::uuid
                AND q.quest_key=$5 AND q.started_character_revision <= $6::text::numeric
             WHERE d.world_id=encode($1,'hex')::uuid AND d.death_id=encode($2,'hex')::uuid
               AND d.boss_key=$3 AND d.created_xact_id=pg_current_xact_id()
               AND (NOT d.personal_rewards OR EXISTS(
                 SELECT 1 FROM game_boss_reward_deaths r
                  WHERE (r.world_id,r.death_id)=(d.world_id,d.death_id)
                    AND r.settlement_outcome=1 AND r.eligible_count>0)))",
        )
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(death.as_slice())
        .bind(&objective.creature)
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&objective.quest)
        .bind(source.observed_revision.to_string())
        .fetch_one(&mut **tx)
        .await
        .map_err(DurabilityError::from);
    }
    if matches!(rule, Binding::Overlord(_)) {
        let death = boss_death_id(source, fence)?;
        return sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_boss_death_settlements WHERE world_id=encode($1,'hex')::uuid AND death_id=encode($2,'hex')::uuid AND created_xact_id=pg_current_xact_id() AND boss_key=ANY($3::text[])) OR EXISTS(SELECT 1 FROM game_party_kill_xp_receipts WHERE death_key=$4 AND created_xact_id=pg_current_xact_id() AND creature_key=ANY($3::text[]))")
            .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(death.as_slice()).bind(rule.creatures(source)).bind(&source.death).fetch_one(&mut **tx).await.map_err(DurabilityError::from);
    }
    // A shared-XP bystander is never the personal objective principal. Zero-stamina
    // deaths still have this native member audit and do not require an XP grant.
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_kill_xp_receipts d \
        JOIN game_party_kill_xp_members m USING(death_key) \
        JOIN game_character_quest_states q ON q.character_id=m.character_id \
        WHERE d.death_key=$1 AND d.created_xact_id=pg_current_xact_id() AND d.principal_id=encode($2,'hex')::uuid \
        AND m.character_id=d.principal_id AND d.creature_key=ANY($3::text[]) AND q.quest_key=$4 \
        AND q.started_character_revision <= $5::text::numeric)")
        .bind(&source.death).bind(fence.character_id.as_bytes().as_slice())
        .bind(rule.creatures(source)).bind(rule.quest()).bind(source.observed_revision.to_string())
        .fetch_one(&mut **tx).await.map_err(DurabilityError::from)
}

fn boss_death_id(
    source: &NativeObjectiveDeath,
    fence: &CurrentCharacterGameplayFence,
) -> StoredResult<[u8; 16]> {
    let start = source
        .death
        .len()
        .checked_sub(12)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let actor = u32::from_be_bytes(
        source.death[start..start + 4]
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    let generation = u64::from_be_bytes(
        source.death[start + 4..]
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?,
    );
    Ok(
        crate::durability::boss_encounter::reward_chest::scoped_death_id(
            fence.runtime_scope,
            fence.scope_ownership_generation.get(),
            actor,
            generation,
        ),
    )
}
