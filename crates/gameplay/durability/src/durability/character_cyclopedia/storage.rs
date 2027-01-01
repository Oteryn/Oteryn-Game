use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
pub(super) struct AreaCompletion {
    pub(super) completed: usize,
    pub(super) total: usize,
}

impl AreaCompletion {
    pub(super) fn percent(self) -> u8 {
        (self.completed * 100).checked_div(self.total).unwrap_or(0) as u8
    }

    pub(super) fn is_complete(self) -> bool {
        self.total > 0 && self.completed == self.total
    }
}

pub(super) struct DiscoveryCompletion(BTreeMap<u32, AreaCompletion>);

impl DiscoveryCompletion {
    pub(super) fn new(roster: &[(u32, u32)], discovered: impl Fn(u32) -> bool) -> Self {
        let mut areas = BTreeMap::<u32, AreaCompletion>::new();
        for &(area, subarea) in roster {
            let count = areas.entry(area).or_default();
            count.total += 1;
            count.completed += usize::from(discovered(subarea));
        }
        Self(areas)
    }

    pub(super) fn area(&self, area: u32) -> AreaCompletion {
        self.0.get(&area).copied().unwrap_or_default()
    }

    pub(super) fn mains(&self) -> AreaCompletion {
        AreaCompletion {
            completed: self.0.values().filter(|count| count.is_complete()).count(),
            total: self.0.len(),
        }
    }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CanonicalProgress {
    pub(super) legacy: MapProgress,
    pub(super) subareas: BTreeMap<u32, MapProgress>,
}
impl CanonicalProgress {
    pub(super) fn decode(text: &str) -> Result<Self, DurabilityError> {
        serde_json::from_str(text)
            .or_else(|_| {
                serde_json::from_str(text).map(|legacy| Self {
                    legacy,
                    subareas: BTreeMap::new(),
                })
            })
            .map_err(|_| DurabilityError::InvalidStoredState)
    }
    pub(super) fn completion(&self, roster: &[(u32, u32)]) -> DiscoveryCompletion {
        DiscoveryCompletion::new(roster, |id| {
            self.subareas
                .get(&id)
                .map_or(self.legacy.discovered, |state| state.discovered)
        })
    }
    fn convert(&mut self, request: &MapRequest) {
        for (_, id) in &request.subareas {
            self.subareas.entry(*id).or_insert_with(|| {
                if self.legacy.discovered {
                    MapProgress {
                        discovered: true,
                        exploration: None,
                    }
                } else {
                    // Retain the legacy source even when geometry makes its old POIs unusable.
                    let exploration = self
                        .legacy
                        .exploration
                        .as_ref()
                        .filter(|e| e.points.iter().all(|p| request.pool.contains(p)))
                        .cloned();
                    MapProgress {
                        discovered: false,
                        exploration: if Some(*id) == request.subarea {
                            exploration
                        } else {
                            None
                        },
                    }
                }
            });
        }
    }
}

pub(super) async fn load(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    request: &MapRequest,
) -> Result<(CanonicalProgress, bool), DurabilityError> {
    let row=sqlx::query("SELECT bundle_digest,catalogue_digest,progress::text FROM game_character_cyclopedia WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut ***tx).await?;
    let Some(row) = row else {
        let mut progress = CanonicalProgress::default();
        progress.convert(request);
        return Ok((progress, false));
    };
    if !BasicArea::reads_content_digest(&row.try_get::<Vec<u8>, _>("catalogue_digest")?) {
        return Err(DurabilityError::InvalidStoredState);
    }
    let text: String = row.try_get("progress")?;
    if text.len() > 262144 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut progress = CanonicalProgress::decode(&text)?;
    let materialized_legacy = progress.legacy.discovered
        && request
            .subareas
            .iter()
            .any(|(_, id)| !progress.subareas.contains_key(id));
    progress.convert(request);
    // Canonical POIs belong to the stored bundle and subarea. The current
    // candidate pool depends on the player's view and is only for new draws.
    if row.try_get::<Vec<u8>, _>("bundle_digest")? != request.bundle {
        // Crystal geometry revision invalidation keeps completed states.
        for state in progress
            .subareas
            .values_mut()
            .filter(|state| !state.discovered)
        {
            state.exploration = None;
        }
    }
    if progress.subareas.len() > 512 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok((progress, materialized_legacy))
}
// Lock the current area pool before projecting or adding a donation.
pub(super) async fn pool(
    tx: &mut Type2Transaction<'_>,
    world: crate::foundation::WorldId,
    bundle: [u8; 32],
    area: u32,
) -> Result<u64, DurabilityError> {
    let row = sqlx::query("SELECT bundle_digest,catalogue_digest,pool FROM game_world_cyclopedia WHERE world_id=encode($1,'hex')::uuid AND area_id=$2 FOR UPDATE")
        .bind(world.as_bytes().as_slice()).bind(i64::from(area)).fetch_one(&mut ***tx).await?;
    read_pool(&row, bundle).map_err(DurabilityError::from)
}

pub(super) fn read_pool(
    row: &sqlx::postgres::PgRow,
    bundle: [u8; 32],
) -> Result<u64, CyclopediaEpochError> {
    if row.try_get::<Vec<u8>, _>("bundle_digest")? != bundle
        || row.try_get::<Vec<u8>, _>("catalogue_digest")? != BasicArea::content_digest()
    {
        return Err(CyclopediaEpochError::AreaPinMismatch);
    }
    u64::try_from(row.try_get::<i64, _>("pool")?)
        .map_err(|_| DurabilityError::InvalidStoredState.into())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn save(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterGameplayFence,
    request: &MapRequest,
    progress: &CanonicalProgress,
    advanced: bool,
    donation: u64,
    pool: u64,
    pool_after: u64,
    result: &[u8],
) -> Result<(), DurabilityError> {
    let character = fence.character_id.as_bytes().as_slice();
    sqlx::query("INSERT INTO game_character_cyclopedia_receipts(occurrence,character_id,world_id,command_session_id,command_id,binding,result,fee_transaction_id,donation,pool_before,pool_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,area_id,reset_subarea) SELECT encode($1,'hex')::uuid,s.character_id,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,encode($7,'hex')::uuid,$8,$9,$10,s.character_revision,CASE WHEN $11 THEN s.character_revision+1 ELSE NULL END,s.level,s.level,s.total_experience,s.total_experience,s.profile_revision,s.ruleset_revision,s.content_revision,s.simulation_revision,s.evidence_revision,s.declaration_revision,s.policy_revision,s.reward_revision,$13,$14 FROM game_character_progression_state s WHERE s.character_id=encode($12,'hex')::uuid")
        .bind(request.occurrence.as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(request.command.command_id().get().to_string()).bind(request.binding.as_slice()).bind(result).bind((donation>0).then_some(request.transaction.as_slice())).bind(donation as i64).bind(pool as i64).bind(pool_after as i64).bind(advanced).bind(character).bind(i64::from(request.area)).bind((advanced && request.action == MapAction::Shuffle).then_some(request.subarea.map(i64::from)).flatten()).execute(&mut ***tx).await?;
    if advanced {
        let progress =
            serde_json::to_string(progress).map_err(|_| DurabilityError::InvalidStoredState)?;
        sqlx::query("INSERT INTO game_character_cyclopedia(character_id,bundle_digest,progress,occurrence,catalogue_digest) VALUES(encode($1,'hex')::uuid,$2,$3::text::jsonb,encode($4,'hex')::uuid,$5) ON CONFLICT(character_id) DO UPDATE SET bundle_digest=EXCLUDED.bundle_digest,progress=EXCLUDED.progress,occurrence=EXCLUDED.occurrence,catalogue_digest=EXCLUDED.catalogue_digest")
            .bind(character).bind(request.bundle.as_slice()).bind(progress).bind(request.occurrence.as_slice()).bind(BasicArea::content_digest().as_slice()).execute(&mut ***tx).await?;
        sqlx::query("UPDATE game_character_roots SET character_revision=character_revision+1 WHERE character_id=encode($1,'hex')::uuid").bind(character).execute(&mut ***tx).await?;
        sqlx::query("UPDATE game_character_progression_state SET character_revision=character_revision+1 WHERE character_id=encode($1,'hex')::uuid").bind(character).execute(&mut ***tx).await?;
    }
    if donation > 0 {
        sqlx::query(
            "UPDATE game_world_cyclopedia SET pool=$2 WHERE world_id=encode($1,'hex')::uuid AND area_id=$3",
        )
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(pool_after as i64)
        .bind(i64::from(request.area))
        .execute(&mut ***tx)
        .await?;
    }
    Ok(())
}
