//! A Character's own unjustified kills, skull and open PvP situations, as its status window shows
//! them.
use super::super::character_progression::observe_runtime_scope_fence;
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::super::{
    DurabilityError, DurabilityRoot, character_authority::ReconciledCharacterAuthority,
};
use super::icon_facts::combat_type;
use super::*;
use crate::foundation::ScopeOwnershipGeneration;

type Id = [u8; 16];

pub struct PvpSituationFacts {
    pub incoming: bool,
    pub remaining_ms: u64,
    pub situation_id: u64,
    pub attacker_placement: Id,
}

#[derive(Default)]
pub struct PvpStatusFacts {
    /// Points of the last day, week and thirty days.
    pub points_milli: [u64; 3],
    /// 0 none, 3 white, 4 red, 5 black.
    pub skull: u8,
    pub remaining_ms: u64,
    pub situations: Vec<PvpSituationFacts>,
}

fn unsigned(value: i64) -> std::result::Result<u64, DurabilityError> {
    u64::try_from(value).map_err(|_| DurabilityError::InvalidStoredState)
}

impl DurabilityRoot {
    /// The status of `character`, whose player stands at `placement`. It takes no lock.
    #[track_caller]
    pub fn observe_pvp_status_facts<'a>(
        &'a self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        character: Id,
        placement: Id,
    ) -> std::result::Result<
        impl Future<Output = std::result::Result<PvpStatusFacts, DurabilityError>> + Send + 'a,
        DurabilityError,
    > {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let root = self.clone();
        let site = std::panic::Location::caller();
        Ok(self.run_picture(site, recovery, true, move |tx| {
            Box::pin(async move {
                if !observe_runtime_scope_fence(tx, scope, generation, &node).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let retro = combat_type(tx, &root, scope, generation)
                    .await?
                    .filter(|world| world.is_retro());
                let mut facts = PvpStatusFacts::default();
                if retro.is_none_or(|world| !world.is_hardcore()) {
                    read_penalties(tx, *scope.world_id().as_bytes(), character, &mut facts).await?;
                }
                if retro.is_none() {
                    read_situations(tx, generation, character, placement, &mut facts).await?;
                }
                Ok(facts)
            })
        }))
    }
}

async fn read_penalties(
    tx: &mut Transaction<'_, Postgres>,
    world: Id,
    character: Id,
    facts: &mut PvpStatusFacts,
) -> std::result::Result<(), DurabilityError> {
    let (daily, weekly, monthly): (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(sum(points_milli) FILTER (WHERE committed_at > transaction_timestamp()-interval '24 hours'),0)::bigint, \
         COALESCE(sum(points_milli) FILTER (WHERE committed_at > transaction_timestamp()-interval '168 hours'),0)::bigint, \
         COALESCE(sum(points_milli),0)::bigint FROM game_character_unjustified_points \
         WHERE character_id=encode($1,'hex')::uuid AND committed_at > transaction_timestamp()-interval '720 hours' AND committed_at <= transaction_timestamp()",
    )
    .bind(character.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    facts.points_milli = [unsigned(daily)?, unsigned(weekly)?, unsigned(monthly)?];
    let skull: Option<(i32, i64)> = sqlx::query_as(
        "SELECT skull, COALESCE(GREATEST(0,ceil(extract(epoch FROM (until_at-transaction_timestamp()))*1000)),0)::bigint \
         FROM (SELECT CASE WHEN skull_until>transaction_timestamp() THEN CASE skull WHEN 2 THEN 5 WHEN 1 THEN 4 ELSE 0 END \
         WHEN white_skull_until>transaction_timestamp() THEN 3 ELSE 0 END AS skull, \
         CASE WHEN skull_until>transaction_timestamp() THEN skull_until WHEN white_skull_until>transaction_timestamp() THEN white_skull_until END AS until_at \
         FROM game_character_pvp_state WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid) AS pvp",
    )
    .bind(character.as_slice())
    .bind(world.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    if let Some((skull, remaining_ms)) = skull {
        facts.skull = u8::try_from(skull).map_err(|_| DurabilityError::InvalidStoredState)?;
        facts.remaining_ms = unsigned(remaining_ms)?;
    }
    Ok(())
}

async fn read_situations(
    tx: &mut Transaction<'_, Postgres>,
    generation: ScopeOwnershipGeneration,
    character: Id,
    placement: Id,
    facts: &mut PvpStatusFacts,
) -> std::result::Result<(), DurabilityError> {
    let rows: Vec<(bool, i64, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT target=encode($1,'hex')::uuid, ceil(extract(epoch FROM (until_at-transaction_timestamp()))*1000)::bigint, situation_id, attacker_placement \
         FROM game_character_pvp_aggression WHERE scope_generation=$2::text::numeric \
         AND ((attacker=encode($1,'hex')::uuid AND attacker_placement=$3) OR (target=encode($1,'hex')::uuid AND target_placement=$3)) \
         AND until_at>transaction_timestamp() ORDER BY until_at,attacker,target LIMIT 64",
    )
    .bind(character.as_slice())
    .bind(generation.get().to_string())
    .bind(placement.as_slice())
    .fetch_all(&mut **tx)
    .await?;
    for (incoming, remaining_ms, situation_id, attacker) in rows {
        facts.situations.push(PvpSituationFacts {
            incoming,
            remaining_ms: unsigned(remaining_ms)?,
            situation_id: unsigned(situation_id)?,
            attacker_placement: Id::try_from(attacker)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        });
    }
    Ok(())
}
