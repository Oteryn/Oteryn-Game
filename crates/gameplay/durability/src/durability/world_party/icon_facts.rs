//! What PostgreSQL knows about the party and PvP icons of one Channel's players, read once for
//! all of its observers.
use super::super::DurabilityRoot;
use super::super::character_progression::observe_runtime_scope_fence;
use super::super::runtime_scope_assignment::NodeIncarnationProof;
use super::super::{DurabilityError, character_authority::ReconciledCharacterAuthority};
use super::*;
use crate::foundation::ScopeOwnershipGeneration;
use std::collections::{BTreeMap, BTreeSet};

type Id = [u8; 16];

/// One player's own part of the icons.
pub struct PartyIconPlayer {
    pub party: PartySnapshot,
    /// `None` before the Character's first stored progression.
    pub level: Option<i64>,
    /// 0 none, 3 white, 4 red, 5 black.
    pub skull: u8,
    pub pz_blocked: bool,
}

/// One snapshot; every pair is directed.
#[derive(Default)]
pub struct PartyIconFacts {
    /// Whether the World's policy shows skulls at all; `None` without a policy. The PvP pairs
    /// are empty unless it does.
    pub open: Option<bool>,
    pub players: BTreeMap<Id, PartyIconPlayer>,
    /// Placements of an attacker and its target.
    pub aggressions: BTreeSet<(Id, Id)>,
    /// A killer and a victim among the players who may still avenge the kill.
    pub revenges: BTreeSet<(Id, Id)>,
    /// The killers of any victim, present or not.
    pub unavenged_killers: BTreeSet<Id>,
    /// A party leader and the player it invited.
    pub invitations: BTreeSet<(Id, Id)>,
}

fn stored(error: SpellItemError) -> DurabilityError {
    match error {
        SpellItemError::Durability(error) => error,
        SpellItemError::Database(error) => error.into(),
        _ => DurabilityError::Unavailable,
    }
}

impl DurabilityRoot {
    /// The icon facts of `players` in one Channel. It takes no lock and decides no value: an
    /// icon is a picture of committed rows. A caller that repeats the look itself makes one
    /// attempt; a `waiting` one takes its turn.
    #[track_caller]
    pub fn observe_party_icon_facts<'a>(
        &'a self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: ScopeOwnershipGeneration,
        players: Vec<Id>,
        waiting: bool,
    ) -> std::result::Result<
        impl Future<Output = std::result::Result<PartyIconFacts, DurabilityError>> + Send + 'a,
        DurabilityError,
    > {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let root = self.clone();
        let site = std::panic::Location::caller();
        Ok(self.run_picture(site, recovery, waiting, move |tx| {
            Box::pin(async move {
                if !observe_runtime_scope_fence(tx, scope, generation, &node).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let open = combat_type(tx, &root, scope, generation)
                    .await?
                    .map(|world| world.uses_frag_penalties());
                read(tx, *scope.world_id().as_bytes(), generation, open, players).await
            })
        }))
    }
}

/// `None` while the World has no readable policy.
pub(super) async fn combat_type(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
) -> std::result::Result<Option<oteryn_gameplay_combat_rules::pvp::WorldPvpType>, DurabilityError> {
    match super::super::spell_field_policy::read_world_field_policy_in_transaction(
        tx,
        root,
        scope,
        generation.get(),
    )
    .await
    {
        Ok(policy) => Ok(policy.map(|policy| policy.mode().combat_type())),
        Err(DurabilityError::Unavailable) => Ok(None),
        Err(error) => Err(error),
    }
}

async fn read(
    tx: &mut Transaction<'_, Postgres>,
    world: Id,
    generation: ScopeOwnershipGeneration,
    open: Option<bool>,
    players: Vec<Id>,
) -> std::result::Result<PartyIconFacts, DurabilityError> {
    let ids: Vec<String> = players
        .iter()
        .map(|id| id.iter().map(|byte| format!("{byte:02x}")).collect())
        .collect();
    let mut facts = PartyIconFacts {
        open,
        ..PartyIconFacts::default()
    };
    let mut parties: BTreeMap<Id, PartySnapshot> = observe_world_party_batch(tx, world, players)
        .await
        .map_err(stored)?
        .into_iter()
        .map(|party| (party.character, party))
        .collect();
    let rows = sqlx::query(
        "SELECT r.id::text AS character, p.level::bigint AS level, \
         CASE WHEN s.skull=2 AND s.skull_until>clock_timestamp() THEN 5 WHEN s.skull=1 AND s.skull_until>clock_timestamp() THEN 4 WHEN s.white_skull_until>clock_timestamp() THEN 3 ELSE 0 END AS skull, \
         COALESCE(s.pz_block_until>clock_timestamp(),false) AS pz \
         FROM unnest($1::text[]::uuid[]) r(id) LEFT JOIN game_character_progression_state p ON p.character_id=r.id \
         LEFT JOIN game_character_pvp_state s ON s.character_id=r.id",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let character = uuid(row.try_get("character")?).map_err(stored)?;
        let Some(party) = parties.remove(&character) else {
            continue;
        };
        facts.players.insert(
            character,
            PartyIconPlayer {
                party,
                level: row.try_get("level")?,
                skull: u8::try_from(row.try_get::<i32, _>("skull")?)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                pz_blocked: row.try_get("pz")?,
            },
        );
    }
    let invitations: Vec<(String, String)> = sqlx::query_as(
        "SELECT p.leader_character_id::text, i.invitee::text FROM game_party_invitations i JOIN game_parties p USING(party_id) \
         WHERE p.leader_character_id=ANY($1::text[]::uuid[]) AND i.invitee=ANY($1::text[]::uuid[]) AND i.expires_at>clock_timestamp()",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await?;
    for (leader, invitee) in invitations {
        facts.invitations.insert((
            uuid(leader).map_err(stored)?,
            uuid(invitee).map_err(stored)?,
        ));
    }
    if open != Some(true) {
        return Ok(facts);
    }
    facts.aggressions = sqlx::query_as::<_, (Vec<u8>, Vec<u8>)>(
        "SELECT attacker_placement, target_placement FROM game_character_pvp_aggression \
         WHERE attacker=ANY($1::text[]::uuid[]) AND target=ANY($1::text[]::uuid[]) AND until_at>clock_timestamp() AND scope_generation=$2::text::numeric",
    )
    .bind(&ids)
    .bind(generation.get().to_string())
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .map(|(attacker, target)| {
        Ok((
            Id::try_from(attacker).map_err(|_| DurabilityError::InvalidStoredState)?,
            Id::try_from(target).map_err(|_| DurabilityError::InvalidStoredState)?,
        ))
    })
    .collect::<std::result::Result<_, DurabilityError>>()?;
    let marks: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT DISTINCT killer_character_id::text, CASE WHEN victim_character_id=ANY($1::text[]::uuid[]) THEN victim_character_id::text END \
         FROM game_character_revenge_marks WHERE killer_character_id=ANY($1::text[]::uuid[]) AND avenged_at IS NULL AND expires_at>clock_timestamp()",
    )
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await?;
    for (killer, victim) in marks {
        let killer = uuid(killer).map_err(stored)?;
        facts.unavenged_killers.insert(killer);
        if let Some(victim) = victim {
            facts
                .revenges
                .insert((killer, uuid(victim).map_err(stored)?));
        }
    }
    Ok(facts)
}
