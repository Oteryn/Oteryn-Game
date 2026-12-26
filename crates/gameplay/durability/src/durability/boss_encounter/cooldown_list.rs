//! Bounded, current-session-fenced read of the shared cooldown owner.
use super::super::admission_authority_guards::AdmissionGuardStore;
use super::super::character_authority::ReconciledCharacterAuthority;
use super::super::character_progression::observe_item_only_fence;
use super::super::item_transfer::CurrentCharacterItemFence;
use super::*;
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
};
use oteryn_protocol_oteryn::boss_encounter::{
    BossCooldownEntry, BossRewardChestEntry, BosstiaryProgressEntry, COOLDOWN_PAGE_SIZE,
    REWARD_CHEST_PAGE_SIZE, decode_cooldown_query, decode_reward_chest_query,
    encode_bosstiary_list, encode_reward_chest,
};

impl super::super::DurabilityRoot {
    /// Reads the admitted Character's own unexpired personal reward groups. This uses the same
    /// current session/lease/scope proof as the cooldown view; an expired row is deliberately
    /// invisible even if the bounded expiry worker has not retired its items yet.
    pub async fn read_boss_reward_chest(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        self.read_boss_character_view(authority, node, fence, BossView::Rewards(None))
            .await
    }

    /// The opaque continuation must name this Character's retained group. Even an
    /// expired or emptied cursor keeps its position; it never grants another owner's
    /// group or changes the immutable ordering of the remaining live entitlements.
    pub async fn read_boss_reward_chest_page(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        query: &[u8],
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        let Ok(after) = decode_reward_chest_query(query) else {
            return Ok(None);
        };
        self.read_boss_character_view(authority, node, fence, BossView::Rewards(after))
            .await
    }

    /// Read only this admitted Character's page under retained session identity use,
    /// retained eligibility/presence publications, current recovery, session, lease,
    /// assignment, node and live Character-root interpretation proofs. This is an item-only
    /// read: unrelated CharacterRevision advances do not invalidate it. The semantic-pass
    /// deadline bounds every database wait.
    pub async fn read_boss_cooldown_list(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        query: &[u8],
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        let Ok(after) = decode_cooldown_query(query) else {
            return Ok(None);
        };
        let after = after.to_owned();
        let include_taints = query.ends_with(&[16, 1]);
        self.read_boss_status(authority, node, fence, after, include_taints, None)
            .await
    }

    /// The whole seconds until this admitted Character may face the boss again, by the
    /// cooldown row alone; 0 without one. It only words a refusal and admits nobody.
    pub async fn read_boss_cooldown_left(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        boss_key: &'static str,
    ) -> std::result::Result<Option<u64>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if observe_item_only_fence(tx, &fence, &node).await?.is_err() {
                    return Ok(None);
                }
                let left: Option<i64> = sqlx::query_scalar(
                    "SELECT ceil((available_at-extract(epoch FROM clock_timestamp())*1000)/1000)::bigint \
                     FROM game_character_boss_cooldowns \
                     WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(boss_key)
                .fetch_optional(&mut **tx)
                .await?;
                Ok(Some(
                    left.and_then(|left| u64::try_from(left).ok()).unwrap_or(0),
                ))
            })
        })
        .await
    }

    /// Same retained admission and Character fences as cooldown reads; only the requested,
    /// bounded catalogue keys are joined to private progress in this transaction.
    pub async fn read_boss_catalogue_page(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        page: oteryn_protocol_oteryn::boss_encounter::catalogue::Page,
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        if page.encode().is_none() {
            return Ok(None);
        }
        self.read_boss_status(authority, node, fence, String::new(), false, Some(page))
            .await
    }
    async fn read_boss_status(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        after: String,
        include_taints: bool,
        catalogue: Option<oteryn_protocol_oteryn::boss_encounter::catalogue::Page>,
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let guards = AdmissionGuardStore::from_root(self.clone());
        let admissions =
            super::super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.run_look_in_turn(recovery, move |tx| {
                Box::pin(async move {
                    let character_id =
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                    // A materialized live session is insufficient after a partial
                    // restore loses issuance history. Prove retained identity use
                    // before the independent participant/root/runtime checks.
                    if !admissions
                        .observed_session_use(tx, character_id, fence.game_session_id)
                        .await?
                    {
                        return Ok(None);
                    }
                    // Eligibility, lease and presence mirrors also need their
                    // publishers' retained decisions. Resolve the account through
                    // the validated Character publication; the participant fence
                    // below still compares it to the exact session and root.
                    let character = match guards
                        .load_locked(
                            tx,
                            &AdmissionAuthorityGuardKeyV1::Character(character_id),
                        )
                        .await
                    {
                        Ok(Some(character)) => character,
                        Ok(None) | Err(DurabilityError::InvalidStoredState) => return Ok(None),
                        Err(error) => return Err(error),
                    };
                    let AdmissionAuthorityGuardStateV1::Character { account_id, .. } =
                        character.state
                    else {
                        return Ok(None);
                    };
                    // Reuse the owner validator for account presence and runtime
                    // readiness in the same snapshot and deadline.
                    for key in [
                        AdmissionAuthorityGuardKeyV1::Account { account_id },
                        AdmissionAuthorityGuardKeyV1::Runtime(fence.runtime_scope),
                    ] {
                        match guards.load_locked(tx, &key).await {
                            Ok(Some(_)) => {}
                            Ok(None) | Err(DurabilityError::InvalidStoredState) => return Ok(None),
                            Err(error) => return Err(error),
                        }
                    }
                    if observe_item_only_fence(tx, &fence, &node)
                        .await?
                        .is_err()
                    {
                        return Ok(None);
                    }
                    if let Some(mut page)=catalogue {
                        let keys:Vec<_>=page.entries.iter().map(|e|e.key.clone()).collect();
                        let rows:Vec<(String,i64)>=sqlx::query_as("SELECT boss_key,kill_count FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid AND boss_key=ANY($2::text[]) LIMIT 16")
                            .bind(fence.character_id.as_bytes().as_slice()).bind(&keys).fetch_all(&mut **tx).await?;
                        let points:i64=sqlx::query_scalar("SELECT COALESCE(sum(boss_points),0)::bigint FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid")
                            .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
                        page.points=u64::try_from(points).map_err(|_|DurabilityError::InvalidStoredState)?;
                        for entry in &mut page.entries {
                            entry.kills=rows.iter().find(|(key,_)|key==&entry.key).map_or(Ok(0),|(_,kills)|u64::try_from(*kills).map_err(|_|DurabilityError::InvalidStoredState))?;
                        }
                        let bytes=page.encode().ok_or(DurabilityError::InvalidStoredState)?;
                        return Ok(Some(bytes));
                    }
                    // C collation is also the primary-key collation, matching Rust key ordering.
                    // One extra row establishes continuation without a count or an unbounded scan.
                    let rows: Vec<(String, i64)> = sqlx::query_as(
                        "SELECT c.boss_key, CASE WHEN EXISTS (
                            SELECT 1 FROM game_world_daily_boosts b
                            WHERE b.world_id=a.world_id AND b.reset_epoch<=a.reset_epoch
                              AND b.reset_epoch>c.reset_epoch AND b.boss_key =
                                CASE c.boss_key WHEN $4 THEN $5 WHEN $6 THEN $7 ELSE room.boss_creature_key END
                         ) THEN 0 ELSE c.available_at END
                         FROM game_character_boss_cooldowns c
                         LEFT JOIN game_boss_room_catalogue room ON room.boss_key=c.boss_key
                         LEFT JOIN game_world_reset_active a ON a.world_id=encode($3,'hex')::uuid
                         WHERE c.character_id=encode($1,'hex')::uuid AND c.boss_key > $2 COLLATE \"C\"
                         ORDER BY c.boss_key LIMIT 65",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(&after)
                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                    .bind(SourceBossLever::CourtWarlock.boss_key())
                    .bind(SourceBossLever::CourtWarlock.creature())
                    .bind(SourceBossLever::Arbaziloth.boss_key())
                    .bind(SourceBossLever::Arbaziloth.creature())
                    .fetch_all(&mut **tx)
                    .await?;
                    let now: i64 = sqlx::query_scalar(
                        "SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint",
                    )
                    .fetch_one(&mut **tx)
                    .await?;
                    let more = rows.len() > COOLDOWN_PAGE_SIZE;
                    let entries = rows
                        .into_iter()
                        .take(COOLDOWN_PAGE_SIZE)
                        .map(|(boss_key, at)| {
                            Ok(BossCooldownEntry {
                                boss_key,
                                available_at_unix_ms: u64::try_from(at)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            })
                        })
                        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
                    // Progress belongs to the same Character authority and transaction as the
                    // cooldown page, so the client cannot observe a cross-session mixture.
                    let boss_points: i64 = sqlx::query_scalar(
                        "SELECT COALESCE(sum(boss_points),0)::bigint FROM game_character_bosstiary_progress \
                         WHERE character_id=encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
                    let boss_points = u64::try_from(boss_points)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let progress_rows: Vec<(String, i64)> = sqlx::query_as(
                        "SELECT boss_key,kill_count FROM game_character_bosstiary_progress \
                         WHERE character_id=encode($1,'hex')::uuid AND boss_key > $2 COLLATE \"C\" \
                         ORDER BY boss_key LIMIT 65",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(&after)
                    .fetch_all(&mut **tx)
                    .await?;
                    let progress_more = progress_rows.len() > COOLDOWN_PAGE_SIZE;
                    let progress = progress_rows
                        .into_iter()
                        .take(COOLDOWN_PAGE_SIZE)
                        .map(|(boss_key, kills)| {
                            Ok(BosstiaryProgressEntry {
                                boss_key,
                                kill_count: u64::try_from(kills)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            })
                        })
                        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
                    let mut payload = encode_bosstiary_list(
                        u64::try_from(now).map_err(|_| DurabilityError::InvalidStoredState)?,
                        &entries,
                        more,
                        &progress,
                        boss_points,
                        progress_more,
                    )
                    .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if include_taints {
                        let soul_war = super::super::quest_state::soul_war::read_taint_count_in_transaction(
                            tx, fence.character_id, now / 1_000,
                        ).await?;
                        let (rotten_blood, rotten_blood_flags, rotten_blood_final) =
                            super::super::quest_state::rotten_blood::observe_taints(
                                tx, fence.character_id,
                            ).await?;
                        oteryn_protocol_oteryn::boss_encounter::append_boss_taints(
                            &mut payload,
                            oteryn_protocol_oteryn::boss_encounter::BossTaints {
                                soul_war, rotten_blood, rotten_blood_flags, rotten_blood_final,
                            },
                        ).map_err(|_| DurabilityError::InvalidStoredState)?;
                    }
                    Ok(Some(payload))
                })
            })
            .await
    }
}

#[derive(Clone, Copy)]
enum BossView {
    Rewards(Option<[u8; 16]>),
}

impl super::super::DurabilityRoot {
    async fn read_boss_character_view(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        view: BossView,
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        let BossView::Rewards(after) = view;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let guards = AdmissionGuardStore::from_root(self.clone());
        let admissions =
            super::super::fresh_admission::FreshAdmissionStore::from_root(self.clone());
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            let character_id = crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if !admissions.observed_session_use(tx, character_id, fence.game_session_id).await? {
                return Ok(None);
            }
            let character = match guards.load_locked(tx, &AdmissionAuthorityGuardKeyV1::Character(character_id)).await {
                Ok(Some(character)) => character,
                Ok(None) | Err(DurabilityError::InvalidStoredState) => return Ok(None),
                Err(error) => return Err(error),
            };
            let AdmissionAuthorityGuardStateV1::Character { account_id, .. } = character.state else { return Ok(None); };
            for key in [AdmissionAuthorityGuardKeyV1::Account { account_id }, AdmissionAuthorityGuardKeyV1::Runtime(fence.runtime_scope)] {
                match guards.load_locked(tx, &key).await {
                    Ok(Some(_)) => {}
                    Ok(None) | Err(DurabilityError::InvalidStoredState) => return Ok(None),
                    Err(error) => return Err(error),
                }
            }
            if observe_item_only_fence(tx, &fence, &node).await?.is_err() { return Ok(None); }
            let now: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint").fetch_one(&mut **tx).await?;
            let after_expires = if let Some(death) = after {
                let at: Option<i64> = sqlx::query_scalar("SELECT expires_at FROM game_character_boss_reward_chests WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND death_id=encode($3,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                    .bind(death.as_slice()).fetch_optional(&mut **tx).await?;
                let Some(at) = at else { return Ok(None); };
                at
            } else { 0_i64 };
            // All retained expiries are positive. This server-only first-page
            // sentinel keeps the same composite index seek on every page.
            let after_death = after.unwrap_or([0; 16]);
            // Empty retained groups are history, not selectable rewards. Leaving them in
            // this bounded page would hide newer live groups until those old groups expire.
            let rows: Vec<(Vec<u8>, String, i64, i64, i32)> = sqlx::query_as(
                "SELECT decode(replace(death_id::text,'-',''),'hex'),boss_key,minted_at,expires_at,item_count FROM game_character_boss_reward_chests WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND expires_at>$3 AND item_count>0 AND (expires_at,death_id)>($4,encode($5,'hex')::uuid) ORDER BY expires_at,death_id LIMIT 64"
            ).bind(fence.character_id.as_bytes().as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(now)
                .bind(after_expires).bind(after_death.as_slice()).fetch_all(&mut **tx).await?;
            let entries = rows.into_iter().take(REWARD_CHEST_PAGE_SIZE).map(|(death,boss_key,minted,expires,item_count)| Ok(BossRewardChestEntry {
                death: death.try_into().map_err(|_| DurabilityError::InvalidStoredState)?, boss_key,
                minted_at_unix_ms: u64::try_from(minted).map_err(|_| DurabilityError::InvalidStoredState)?,
                expires_at_unix_ms: u64::try_from(expires).map_err(|_| DurabilityError::InvalidStoredState)?,
                item_count: u32::try_from(item_count).map_err(|_| DurabilityError::InvalidStoredState)?,
            })).collect::<std::result::Result<Vec<_>, DurabilityError>>()?;
            let payload = encode_reward_chest(u64::try_from(now).map_err(|_| DurabilityError::InvalidStoredState)?, &entries).map_err(|_| DurabilityError::InvalidStoredState)?;
            Ok(Some(payload))
        })).await
    }
}
