//! World party writer/read port. PostgreSQL is the sole membership authority; every operation
//! uses the already independently current session/lease/node Item fence in the SAME transaction.
//! These are private candidate source ports, not allocated wire commands or production admission.
#![allow(
    dead_code,
    reason = "spell import candidate; awaits its production owner caller"
)]
pub use super::admission_journal::party_target_binding::CurrentPartyPresence;
use super::admission_journal::party_target_binding::QualifiedPartyVisibleTarget;
use super::spell_item_transaction::{SpellItemAuthority, SpellItemError, check_transaction};
use crate::foundation::{
    PartyAction, PartyMemberSnapshot, PartyPresence, PartySnapshot, RuntimeScopeRefV1,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Row, Transaction};
mod icon_facts;
pub mod ingress;
mod notices;
mod presence_look;
mod pvp_status;
pub use icon_facts::{PartyIconFacts, PartyIconPlayer};
pub use notices::MembershipNotice;
pub use pvp_status::{PvpSituationFacts, PvpStatusFacts};
type Result<T> = std::result::Result<T, SpellItemError>;
fn reject(s: &'static str) -> SpellItemError {
    SpellItemError::Rejected(s)
}
fn uuid(text: String) -> Result<[u8; 16]> {
    let compact = text.replace('-', "");
    if compact.len() != 32 || !compact.is_ascii() {
        return Err(reject("stored party UUID"));
    }
    let mut out = [0; 16];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&compact[i * 2..i * 2 + 2], 16)
            .map_err(|_| reject("stored party UUID"))?;
    }
    crate::domain::CharacterId::from_bytes(out).map_err(|_| reject("typed party UUIDv7"))?;
    Ok(out)
}
fn number(s: String) -> Result<u64> {
    s.parse().map_err(|_| reject("party unsigned revision"))
}
async fn owner(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<([u8; 16], Option<[u8; 16]>)> {
    check_transaction(tx, authority).await?;
    let scope = authority.runtime_scope();
    let world_id = scope.world_id();
    let channel_id = scope.channel_id();
    // One strongly ordered World owner across every Channel. The independently current acting
    // Channel/session fence is already held; no actor-supplied World or prepared evidence grants it.
    lock_world_owner(tx, world_id.as_bytes()).await?;
    Ok((
        *world_id.as_bytes(),
        channel_id.map(|channel| *channel.as_bytes()),
    ))
}
async fn lock_world_owner(
    tx: &mut Transaction<'_, Postgres>,
    world: &[u8; 16],
) -> std::result::Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext(encode($1::bytea,'hex')))")
        .bind(world.as_slice())
        .execute(&mut **tx)
        .await?;
    Ok(())
}
/// Strong read under the actual World owner. Explicit SQL absence means solo; a missing
/// Character/World/source authority is an error. Cache absence never supplies this observation.
pub async fn read_world_party_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<PartySnapshot> {
    if let Some(party) = authority.kept_party() {
        return Ok(party);
    }
    let (world, _) = owner(tx, authority).await?;
    let character = authority.character_id_bytes();
    observe_world_party(tx, world, character).await
}
/// Same-transaction setting plus its strong membership predecessor. This is data, not a
/// current-authority token; the kill owner must hold its existing runtime/SQL fences through use.
#[derive(Debug)]
pub struct WorldPartyXp {
    pub source: PartySnapshot,
    pub enabled: bool,
}
/// Read the existing PARTY-1 toggle without changing the shared PartySnapshot contract.
/// The native World lock and party/member row locks remain held by this transaction.
pub async fn read_world_party_xp_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<WorldPartyXp> {
    let source = read_world_party_in_transaction(tx, authority).await?;
    observe_world_party_xp(tx, source).await
}
/// Autonomous kill owners use the existing current scope+actor resolution; no fake cast command.
pub async fn read_world_party_xp_for_scope_actor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> Result<WorldPartyXp> {
    let source =
        read_world_party_for_scope_actor_in_transaction(tx, root, scope, runtime, actor, session)
            .await?;
    observe_world_party_xp(tx, source).await
}
async fn observe_world_party_xp(
    tx: &mut Transaction<'_, Postgres>,
    source: PartySnapshot,
) -> Result<WorldPartyXp> {
    let enabled = if let Some(party) = source.party_id {
        sqlx::query_scalar("SELECT shared_xp_enabled FROM game_parties WHERE party_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND revision=$3::text::numeric FOR SHARE")
            .bind(party.as_slice())
            .bind(source.world.as_slice())
            .bind(source.revision.ok_or(reject("party XP revision unavailable"))?.to_string())
            .fetch_optional(&mut **tx).await?
            .ok_or(reject("party XP predecessor changed"))?
    } else {
        false
    };
    Ok(WorldPartyXp { source, enabled })
}
/// A real commandless source owner read for periodic Serene; no synthetic cast command.
pub async fn read_world_party_for_scope_actor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> Result<PartySnapshot> {
    let presence = CurrentPartyPresence::qualify(runtime, actor, session)
        .ok_or(reject("party periodic current actor source"))?;
    read_world_party_for_presence_in_transaction(tx, root, scope, &presence).await
}

/// Physical presence was sampled from the Channel owner before this transaction; the caller
/// proves it again (`CurrentPartyPresence::matches_current`) before it uses the membership.
pub async fn read_world_party_for_presence_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    presence: &CurrentPartyPresence,
) -> Result<PartySnapshot> {
    let character = presence
        .current_character_in_transaction(tx, root, scope)
        .await?
        .ok_or(reject("party periodic current actor source"))?;
    let world = scope.world_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    observe_world_party(tx, world, character).await
}
/// Full-refresh/revision-check producer for the actual complete current scope census.
/// Canonical admission bindings are resolved independently before a single indexed SQL
/// statement reads all local memberships, party revisions and member presence records.
/// The caller retains the real runtime borrow and must COMMIT before publishing these DATA.
pub async fn read_world_party_views_for_scope_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
) -> Result<Vec<PartySnapshot>> {
    read_world_party_views(tx, root, scope, runtime, true).await
}

/// A disconnected body can remain positioned during an encounter. It cannot
/// supply current party evidence or keep the encounter's damage turn blocked.
pub async fn read_world_party_views_for_death_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
) -> Result<Vec<PartySnapshot>> {
    read_world_party_views(tx, root, scope, runtime, false).await
}

async fn read_world_party_views(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
    complete_census_required: bool,
) -> Result<Vec<PartySnapshot>> {
    super::spell_item_transaction::check_scope_transaction(tx, scope).await?;
    if scope.runtime_scope() != runtime.binding().runtime_scope()
        || scope.generation() != runtime.binding().scope_generation().get()
    {
        return Err(reject("party refresh scope binding"));
    }
    let census = runtime
        .positioned_player_census()
        .map_err(|_| reject("party refresh census"))?;
    let mut characters = std::collections::BTreeSet::new();
    for (actor, _, session) in census {
        let character = super::admission_journal::party_target_binding::current_colocated_party_character_for_scope_in_transaction(
            tx, root, scope, runtime, actor, session).await?;
        let Some(character) = character else {
            if complete_census_required {
                return Err(reject("party refresh current actor"));
            }
            continue;
        };
        if !characters.insert(character) {
            return Err(reject("party refresh duplicate Character"));
        }
    }
    let world = scope.world_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    observe_world_party_batch(tx, world, characters.into_iter().collect()).await
}

pub(super) async fn observe_world_party_batch(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    characters: Vec<[u8; 16]>,
) -> Result<Vec<PartySnapshot>> {
    if characters.is_empty() {
        return Ok(Vec::new());
    }
    let requested: Vec<String> = characters
        .iter()
        .map(|id| id.iter().map(|byte| format!("{byte:02x}")).collect())
        .collect();
    // One statement snapshot prevents torn membership/revision/presence reads. The World
    // advisory lock also serializes it with this owner's membership and presence writers.
    let rows = sqlx::query(
        "WITH requested AS (SELECT unnest($1::text[]) AS character), observed AS MATERIALIZED (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS micros) \
         SELECT requested.character, r.world_id::text AS character_world, p.world_id::text AS party_world, p.party_id::text, p.revision::text, p.leader_character_id::text, p.shared_xp_enabled, \
         m.character_id::text AS member, m.seq::text, m.presence_revision::text, m.presence_state, m.presence_channel_id::text, observed.micros \
         FROM requested CROSS JOIN observed LEFT JOIN game_character_roots r ON r.character_id=requested.character::uuid \
         LEFT JOIN game_party_members own ON own.character_id=r.character_id LEFT JOIN game_parties p ON p.party_id=own.party_id \
         LEFT JOIN game_party_members m ON m.party_id=p.party_id ORDER BY requested.character,m.seq"
    ).bind(requested).fetch_all(&mut **tx).await?;
    let mut snapshots = std::collections::BTreeMap::new();
    for row in rows {
        let character = uuid(row.try_get("character")?)?;
        if row
            .try_get::<Option<String>, _>("character_world")?
            .map(uuid)
            .transpose()?
            != Some(world)
        {
            return Err(reject("party refresh Character world"));
        }
        let party_id = row
            .try_get::<Option<String>, _>("party_id")?
            .map(uuid)
            .transpose()?;
        if party_id.is_some()
            && row
                .try_get::<Option<String>, _>("party_world")?
                .map(uuid)
                .transpose()?
                != Some(world)
        {
            return Err(reject("party refresh party world"));
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = snapshots.entry(character) {
            entry.insert(PartySnapshot {
                world,
                character,
                party_id,
                revision: row
                    .try_get::<Option<String>, _>("revision")?
                    .map(number)
                    .transpose()?,
                leader: row
                    .try_get::<Option<String>, _>("leader_character_id")?
                    .map(uuid)
                    .transpose()?,
                shared_xp_enabled: row
                    .try_get::<Option<bool>, _>("shared_xp_enabled")?
                    .unwrap_or(false),
                members: Vec::new(),
                observed_database_micros: row.try_get("micros")?,
            });
        }
        let snapshot = snapshots
            .get_mut(&character)
            .ok_or(reject("party refresh Character"))?;
        if let Some(member) = row.try_get::<Option<String>, _>("member")? {
            if snapshot.members.len() >= 50 {
                return Err(reject("party size50"));
            }
            snapshot.members.push(PartyMemberSnapshot {
                character: uuid(member)?,
                invitation_order: number(row.try_get("seq")?)?,
                presence_revision: number(row.try_get("presence_revision")?)?,
                presence: match row.try_get::<i16, _>("presence_state")? {
                    1 => PartyPresence::Channel,
                    2 => PartyPresence::Hidden,
                    3 => PartyPresence::Offline,
                    _ => return Err(reject("stored party presence")),
                },
                channel: row
                    .try_get::<Option<String>, _>("presence_channel_id")?
                    .map(uuid)
                    .transpose()?,
            });
        }
    }
    if snapshots.len() != characters.len()
        || snapshots
            .values()
            .any(|snapshot| !snapshot.is_well_formed())
    {
        return Err(reject("party refresh incomplete snapshot"));
    }
    Ok(snapshots.into_values().collect())
}

macro_rules! root_world_sql {
    () => {
        "SELECT uuid_send(world_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid"
    };
}

macro_rules! membership_sql {
    () => {
        "SELECT p.party_id::text,p.revision::text,p.leader_character_id::text,p.shared_xp_enabled FROM game_party_members m JOIN game_parties p USING(party_id) WHERE m.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid"
    };
}

macro_rules! members_sql {
    () => {
        "SELECT m.character_id::text,m.seq::text,m.presence_revision::text,m.presence_state,m.presence_channel_id::text FROM game_party_members m WHERE party_id=encode($1,'hex')::uuid ORDER BY m.seq"
    };
}

/// The reads of [`party_snapshot`], with or without their row locks.
struct PartyStatements {
    root_world: &'static str,
    membership: &'static str,
    members: &'static str,
}

pub(super) async fn observe_world_party(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    character: [u8; 16],
) -> Result<PartySnapshot> {
    // The Character stays in this World until the caller's writes commit.
    party_snapshot(
        tx,
        world,
        character,
        PartyStatements {
            root_world: concat!(root_world_sql!(), " FOR SHARE"),
            membership: concat!(membership_sql!(), " FOR SHARE OF p,m"),
            members: concat!(members_sql!(), " FOR SHARE"),
        },
    )
    .await
}

/// The same projection from the one snapshot of a look, which locks nothing.
pub(super) async fn look_at_world_party(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    character: [u8; 16],
) -> Result<PartySnapshot> {
    party_snapshot(
        tx,
        world,
        character,
        PartyStatements {
            root_world: root_world_sql!(),
            membership: membership_sql!(),
            members: members_sql!(),
        },
    )
    .await
}

async fn party_snapshot(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    character: [u8; 16],
    statements: PartyStatements,
) -> Result<PartySnapshot> {
    let actual: Option<Vec<u8>> = sqlx::query_scalar(statements.root_world)
        .bind(character.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    if actual.as_deref() != Some(world.as_slice()) {
        return Err(reject("party Character world"));
    }
    let observed: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint")
            .fetch_one(&mut **tx)
            .await?;
    let row = sqlx::query(statements.membership)
        .bind(character.as_slice())
        .bind(world.as_slice())
        .fetch_optional(&mut **tx)
        .await?;
    let Some(row) = row else {
        return Ok(PartySnapshot {
            world,
            character,
            party_id: None,
            revision: None,
            leader: None,
            shared_xp_enabled: false,
            members: vec![],
            observed_database_micros: observed,
        });
    };
    let party = uuid(row.try_get("party_id")?)?;
    let rows = sqlx::query(statements.members)
        .bind(party.as_slice())
        .fetch_all(&mut **tx)
        .await?;
    if rows.len() > 50 {
        return Err(reject("party size50"));
    }
    let mut members = Vec::new();
    members
        .try_reserve_exact(rows.len())
        .map_err(|_| reject("party projection budget"))?;
    for r in rows {
        members.push(PartyMemberSnapshot {
            character: uuid(r.try_get("character_id")?)?,
            invitation_order: number(r.try_get("seq")?)?,
            presence_revision: number(r.try_get("presence_revision")?)?,
            presence: match r.try_get::<i16, _>("presence_state")? {
                1 => PartyPresence::Channel,
                2 => PartyPresence::Hidden,
                3 => PartyPresence::Offline,
                _ => return Err(reject("stored party presence")),
            },
            channel: r
                .try_get::<Option<String>, _>("presence_channel_id")?
                .map(uuid)
                .transpose()?,
        });
    }
    Ok(PartySnapshot {
        world,
        character,
        party_id: Some(party),
        revision: Some(number(row.try_get("revision")?)?),
        leader: Some(uuid(row.try_get("leader_character_id")?)?),
        shared_xp_enabled: row.try_get("shared_xp_enabled")?,
        members,
        observed_database_micros: observed,
    })
}

/// A quest kill already holds its independently current recipient gameplay/root
/// fence. Hunts consult durable membership and shared XP at the lethal timestamp.
pub(super) async fn frozen_kill_membership(
    tx: &mut Transaction<'_, Postgres>,
    fence: &super::character_progression::CurrentCharacterGameplayFence,
    expected: &PartySnapshot,
    hunt_at: Option<i64>,
) -> Result<bool> {
    let world = *fence.runtime_scope.world_id().as_bytes();
    let recipient = *fence.character_id.as_bytes();
    if expected.world != world || !expected.is_well_formed() {
        return Ok(false);
    }
    if hunt_at.is_some() && recipient == expected.character {
        return Ok(true);
    }
    // Native party commands hold their acting root before this World lock and
    // may then lock an invitation target. Do not wait with the recipient root
    // held: a busy World owner is a retry, never an immutable quest refusal.
    let acquired: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(45,hashtext($1))")
        .bind(
            world
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        )
        .fetch_one(&mut **tx)
        .await?;
    if !acquired {
        return Err(SpellItemError::Durability(
            super::DurabilityError::Unavailable,
        ));
    }
    if let Some(at) = hunt_at {
        let eligible = sqlx::query_scalar(
            "WITH death AS (SELECT TIMESTAMPTZ 'epoch' + $4::bigint * INTERVAL '1 microsecond' AS at)
             SELECT EXISTS (
                 SELECT FROM death
                 CROSS JOIN LATERAL (
                     SELECT world_id, party_id, left_at FROM game_party_membership_history
                     WHERE character_id = encode($2,'hex')::uuid AND joined_at <= death.at
                     ORDER BY joined_at DESC LIMIT 1
                 ) killer
                 CROSS JOIN LATERAL (
                     SELECT party_id, left_at FROM game_party_membership_history
                     WHERE character_id = encode($3,'hex')::uuid AND joined_at <= death.at
                     ORDER BY joined_at DESC LIMIT 1
                 ) peer
                 WHERE killer.world_id = encode($1,'hex')::uuid AND killer.party_id = peer.party_id
                   AND (killer.left_at IS NULL OR killer.left_at > death.at)
                   AND (peer.left_at IS NULL OR peer.left_at > death.at)
                   AND (SELECT enabled FROM game_party_shared_xp_history
                        WHERE party_id = killer.party_id AND changed_at <= death.at
                        ORDER BY changed_at DESC, revision DESC LIMIT 1)
             )"
        ).bind(world.as_slice()).bind(expected.character.as_slice()).bind(recipient.as_slice())
         .bind(at).fetch_one(&mut **tx).await?;
        return Ok(eligible);
    }
    // The existing batch reader observes a single statement snapshot under the
    // World owner, without taking an additional source Character row lock.
    let current = observe_world_party_batch(tx, world, vec![expected.character])
        .await?
        .pop()
        .ok_or(reject("frozen party source unavailable"))?;
    Ok(current.party_id == expected.party_id
        && current.revision == expected.revision
        && current.leader == expected.leader
        && current.shared_xp_enabled == expected.shared_xp_enabled
        // Presence can change without advancing the membership revision (for
        // example, a Channel move). The death already froze eligible recipients;
        // only membership identity and invitation order belong to this gate.
        && current.members.iter().map(|member| (member.character, member.invitation_order))
            .eq(expected.members.iter().map(|member| (member.character, member.invitation_order)))
        && if expected.party_id.is_none() { recipient == expected.character }
            else { expected.members.iter().any(|member| member.character == recipient) })
}
#[derive(Debug)]
pub struct PreparedWorldPartyReceipt {
    pub receipt_id: [u8; 16],
    pub party_id: Option<[u8; 16]>,
    pub revision: Option<u64>,
    pub replayed: bool,
    pub disposition: String,
}
fn result(row: &Value, replayed: bool, receipt_id: [u8; 16]) -> Result<PreparedWorldPartyReceipt> {
    let party_id = row
        .get("party_id")
        .and_then(Value::as_str)
        .map(|s| uuid(s.into()))
        .transpose()?;
    let revision = row.get("revision").and_then(Value::as_u64);
    let disposition = row
        .get("disposition")
        .and_then(Value::as_str)
        .ok_or(reject("stored party result"))?
        .into();
    Ok(PreparedWorldPartyReceipt {
        receipt_id,
        party_id,
        revision,
        replayed,
        disposition,
    })
}
/// Only a trusted real combat/logout owner may provide this proof. The source port
/// is deliberately sealed; the absent PvP owner never turns into a zero-deadline default.
mod logout_owner_seal {
    pub trait Sealed {}
}
/// The seal module stays private to this crate, so no other crate can forge the proof:
///
/// ```
/// use oteryn_gameplay_durability::durability::world_party::PartyLogoutEligibility;
/// fn requires_owner_proof<T: PartyLogoutEligibility>(_proof: &T) {}
/// ```
///
/// ```compile_fail
/// use oteryn_gameplay_durability::durability::world_party::logout_owner_seal;
/// struct Forged;
/// impl logout_owner_seal::Sealed for Forged {}
/// ```
pub trait PartyLogoutEligibility: logout_owner_seal::Sealed + Send + Sync {
    /// Bind the complete independently current caster occurrence and the actual SQL transaction.
    fn matches(&self, authority: &SpellItemAuthority, transaction_id: &str) -> bool;
    fn locks_clear(&self) -> bool;
}
/// Ordinary source command port; Leave fails closed without the independently current owner proof.
pub async fn apply_world_party_command_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    action: PartyAction,
    visible: Option<&QualifiedPartyVisibleTarget<'_>>,
) -> Result<PreparedWorldPartyReceipt> {
    apply_world_party_command_inner(tx, authority, action, visible, None).await
}
/// The actual source combat owner supplies its sealed same-transaction all-three-deadline proof.
pub async fn apply_world_party_command_with_logout_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    action: PartyAction,
    visible: Option<&QualifiedPartyVisibleTarget<'_>>,
    eligibility: &impl PartyLogoutEligibility,
) -> Result<PreparedWorldPartyReceipt> {
    apply_world_party_command_inner(tx, authority, action, visible, Some(eligibility)).await
}
// The World party lock is also held by live harm. Recheck at acceptance: an invitation
// issued before an attack must not turn that attack into a party exemption.
async fn party_aggression_conflict(
    tx: &mut Transaction<'_, Postgres>,
    character: [u8; 16],
    peer: [u8; 16],
    party: Option<[u8; 16]>,
) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_pvp_aggression a \
         WHERE a.until_at>clock_timestamp() AND (\
         (a.attacker=encode($1,'hex')::uuid AND (a.target=encode($2,'hex')::uuid OR \
          a.target IN(SELECT character_id FROM game_party_members WHERE party_id=encode($3,'hex')::uuid))) OR \
         (a.target=encode($1,'hex')::uuid AND (a.attacker=encode($2,'hex')::uuid OR \
          a.attacker IN(SELECT character_id FROM game_party_members WHERE party_id=encode($3,'hex')::uuid)))))",
    )
    .bind(character.as_slice())
    .bind(peer.as_slice())
    .bind(party.map(|id| id.to_vec()))
    .fetch_one(&mut **tx)
    .await?)
}

fn command_intent(
    world: [u8; 16],
    authority: &SpellItemAuthority,
    action: &PartyAction,
) -> Result<Vec<u8>> {
    let command = authority.command();
    serde_json::to_vec(&json!({
        "schema": "WORLD_PARTY_COMMAND/v1",
        "world": world,
        "character": authority.character_id_bytes(),
        "session": command.game_session_id().as_bytes(),
        "command": command.command_id().get(),
        "action": action,
    }))
    .map_err(|_| reject("party intent"))
}

pub async fn read_world_party_command_receipt_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    action: &PartyAction,
) -> Result<Option<PreparedWorldPartyReceipt>> {
    let (world, _) = owner(tx, authority).await?;
    let intent = command_intent(world, authority, action)?;
    command_receipt(tx, authority.command(), &intent, &Sha256::digest(&intent)).await
}

async fn command_receipt(
    tx: &mut Transaction<'_, Postgres>,
    command: crate::foundation::CommandRef,
    intent: &[u8],
    binding: &[u8],
) -> Result<Option<PreparedWorldPartyReceipt>> {
    let old=sqlx::query("SELECT receipt_id::text,intent,binding,result FROM game_world_party_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric")
  .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).fetch_optional(&mut **tx).await?;
    if let Some(row) = old {
        if row.try_get::<Vec<u8>, _>("intent")? != intent
            || row.try_get::<Vec<u8>, _>("binding")? != binding
        {
            return Err(reject("party command conflict"));
        }
        return result(
            &row.try_get::<Value, _>("result")?,
            true,
            uuid(row.try_get("receipt_id")?)?,
        )
        .map(Some);
    }
    Ok(None)
}

async fn apply_world_party_command_inner(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    action: PartyAction,
    visible: Option<&QualifiedPartyVisibleTarget<'_>>,
    eligibility: Option<&dyn PartyLogoutEligibility>,
) -> Result<PreparedWorldPartyReceipt> {
    let (world, channel) = owner(tx, authority).await?;
    let character = authority.character_id_bytes();
    let command = authority.command();
    let intent = command_intent(world, authority, &action)?;
    let binding = Sha256::digest(&intent).to_vec();
    if let Some(receipt) = command_receipt(tx, command, &intent, &binding).await? {
        return Ok(receipt);
    }
    let leave_clear = if matches!(action, PartyAction::Leave) {
        let proof = eligibility.ok_or(reject("current logout-block owner unavailable"))?;
        let xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text")
            .fetch_one(&mut **tx)
            .await?;
        if !proof.matches(authority, &xid) {
            return Err(reject("party logout proof is not current"));
        }
        proof.locks_clear()
    } else {
        false
    };
    // Consent writes serialize on the stable acting root even if no consent row exists.
    // This precedes every party/member/consent-row lock taken by these operations.
    if matches!(
        action,
        PartyAction::Block { .. }
            | PartyAction::Unblock { .. }
            | PartyAction::SetPartyInvites { .. }
            | PartyAction::SetChannelVisibility { .. }
    ) {
        sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid FOR UPDATE")
            .bind(character.as_slice()).bind(world.as_slice()).fetch_one(&mut **tx).await?;
    }
    let mut snapshot = read_world_party_in_transaction(tx, authority).await?;
    let mut disposition = "APPLIED";
    let mut party = snapshot.party_id;
    match action {
        PartyAction::Invite { target } => {
            crate::domain::CharacterId::from_bytes(target)
                .map_err(|_| reject("invite target UUIDv7"))?;
            let rate:i64=sqlx::query_scalar("SELECT count(*) FROM game_world_party_receipts WHERE character_id=encode($1,'hex')::uuid AND created_at>clock_timestamp()-interval '1 minute' AND convert_from(intent,'UTF8')::jsonb->'action' ? 'Invite'")
    .bind(character.as_slice()).fetch_one(&mut **tx).await?;
            let qualified =
                visible.is_some_and(|v| v.character() == target && v.matches(authority));
            if !qualified || target == character || rate >= 10 {
                disposition = "NOT_VISIBLE"
            } else {
                // Stable target root lock serializes consent changes and the global per-invitee bound.
                let target_world:Option<Vec<u8>>=sqlx::query_scalar("SELECT uuid_send(world_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE").bind(target.as_slice()).fetch_optional(&mut **tx).await?;
                let settings=sqlx::query("SELECT party_invites,source_policy FROM game_character_social_settings WHERE character_id=encode($1,'hex')::uuid FOR SHARE").bind(target.as_slice()).fetch_optional(&mut **tx).await?;
                let blocked:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_social_blocks WHERE character_id=encode($1,'hex')::uuid AND blocked_character_id=encode($2,'hex')::uuid)").bind(target.as_slice()).bind(character.as_slice()).fetch_one(&mut **tx).await?;
                let count:i64=sqlx::query_scalar("SELECT count(*) FROM game_party_invitations WHERE invitee=encode($1,'hex')::uuid AND expires_at>clock_timestamp()").bind(target.as_slice()).fetch_one(&mut **tx).await?;
                let target_member:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members WHERE character_id=encode($1,'hex')::uuid)").bind(target.as_slice()).fetch_one(&mut **tx).await?;
                let allowed = match settings {
                    Some(s) => {
                        s.try_get::<i16, _>("party_invites")? == 1
                            && s.try_get::<String, _>("source_policy")?
                                == "PARTYPVP0-PARTIES-AND-PVP-V1"
                    }
                    // PARTY_PVP0 §3: an absent settings row has ANYONE/PARTY defaults.
                    None => true,
                };
                if target_world.as_deref() != Some(world.as_slice())
                    || !allowed
                    || blocked
                    || target_member
                    || count >= 20
                {
                    disposition = "NOT_VISIBLE"
                } else if party_aggression_conflict(tx, target, character, party).await? {
                    disposition = "AGGRESSION_CONFLICT"
                } else if party.is_some() && snapshot.leader != Some(character) {
                    disposition = "NOT_LEADER"
                } else {
                    if party.is_none() {
                        let new: String =
                            sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
                                .fetch_one(&mut **tx)
                                .await?;
                        let id = uuid(new.clone())?;
                        sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES($1::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,2)").bind(&new).bind(world.as_slice()).bind(character.as_slice()).execute(&mut **tx).await?;
                        let (presence, presence_channel) =
                            initial_member_presence(tx, character, channel).await?;
                        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,$2::uuid,1,$3,CASE WHEN $4::bytea IS NULL THEN NULL ELSE encode($4,'hex')::uuid END)").bind(character.as_slice()).bind(&new).bind(presence).bind(presence_channel).execute(&mut **tx).await?;
                        party = Some(id);
                    }
                    let id = party.ok_or(reject("created party identity"))?;
                    let invitations:i64=sqlx::query_scalar("SELECT count(*) FROM game_party_invitations WHERE party_id=encode($1,'hex')::uuid AND expires_at>clock_timestamp()").bind(id.as_slice()).fetch_one(&mut **tx).await?;
                    if invitations >= 50 {
                        disposition = "NOT_VISIBLE"
                    } else {
                        let seq:String=sqlx::query_scalar("UPDATE game_parties SET next_seq=next_seq+1,revision=revision+1 WHERE party_id=encode($1,'hex')::uuid RETURNING (next_seq-1)::text").bind(id.as_slice()).fetch_one(&mut **tx).await?;
                        sqlx::query("INSERT INTO game_party_invitations(party_id,invitee,seq,expires_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,clock_timestamp()+interval '300 seconds') ON CONFLICT(party_id,invitee) DO UPDATE SET expires_at=clock_timestamp()+interval '300 seconds'")
       .bind(id.as_slice()).bind(target.as_slice()).bind(seq).execute(&mut **tx).await?;
                        notices::enqueue(
                            tx,
                            id,
                            target,
                            oteryn_protocol_oteryn::party::PartyMembershipChange::Invited,
                        )
                        .await?;
                    }
                }
            }
        }
        PartyAction::Accept { party: requested } => {
            if party.is_some() {
                disposition = "ALREADY_MEMBER"
            } else {
                let row=sqlx::query("SELECT p.world_id::text,p.leader_character_id::text,i.seq::text,(SELECT count(*) FROM game_party_members m WHERE m.party_id=p.party_id) AS member_count FROM game_party_invitations i JOIN game_parties p USING(party_id) WHERE i.party_id=encode($1,'hex')::uuid AND i.invitee=encode($2,'hex')::uuid AND i.expires_at>clock_timestamp() FOR UPDATE OF p,i")
     .bind(requested.as_slice()).bind(character.as_slice()).fetch_optional(&mut **tx).await?;
                if let Some(r) = row {
                    if uuid(r.try_get("world_id")?)? != world
                        || r.try_get::<i64, _>("member_count")? >= 50
                    {
                        disposition = "NOT_INVITED"
                    } else if party_aggression_conflict(
                        tx,
                        character,
                        uuid(r.try_get("leader_character_id")?)?,
                        Some(requested),
                    )
                    .await?
                    {
                        disposition = "AGGRESSION_CONFLICT"
                    } else {
                        let (presence, presence_channel) =
                            initial_member_presence(tx, character, channel).await?;
                        sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,CASE WHEN $5::bytea IS NULL THEN NULL ELSE encode($5,'hex')::uuid END)").bind(character.as_slice()).bind(requested.as_slice()).bind(r.try_get::<String,_>("seq")?).bind(presence).bind(presence_channel).execute(&mut **tx).await?;
                        sqlx::query("DELETE FROM game_party_invitations WHERE party_id=encode($2,'hex')::uuid AND invitee=encode($1,'hex')::uuid").bind(character.as_slice()).bind(requested.as_slice()).execute(&mut **tx).await?;
                        sqlx::query("UPDATE game_parties SET revision=revision+1 WHERE party_id=encode($1,'hex')::uuid").bind(requested.as_slice()).execute(&mut **tx).await?;
                        notices::enqueue(
                            tx,
                            requested,
                            character,
                            oteryn_protocol_oteryn::party::PartyMembershipChange::Joined,
                        )
                        .await?;
                    }
                } else {
                    disposition = "NOT_INVITED"
                }
            }
        }
        PartyAction::Decline { party: requested } => {
            // Lock the inviting party first: closing it requires the caller to hold its row.
            let locked:Option<String>=sqlx::query_scalar("SELECT party_id::text FROM game_parties WHERE party_id=encode($1,'hex')::uuid FOR UPDATE").bind(requested.as_slice()).fetch_optional(&mut **tx).await?;
            let removed=sqlx::query("DELETE FROM game_party_invitations WHERE party_id=encode($1,'hex')::uuid AND invitee=encode($2,'hex')::uuid").bind(requested.as_slice()).bind(character.as_slice()).execute(&mut **tx).await?.rows_affected();
            if locked.is_some() && removed != 0 {
                close_leader_only_party_without_invitations(tx, requested).await?;
            }
        }
        PartyAction::Revoke { target } => {
            if snapshot.leader != Some(character) {
                disposition = "NOT_LEADER"
            } else {
                let removed = sqlx::query("DELETE FROM game_party_invitations WHERE party_id=encode($1,'hex')::uuid AND invitee=encode($2,'hex')::uuid AND expires_at>clock_timestamp()")
                    .bind(party.ok_or(reject("leader party"))?.as_slice())
                    .bind(target.as_slice()).execute(&mut **tx).await?.rows_affected();
                if removed == 0 {
                    disposition = "NOT_INVITED";
                }
            }
        }
        PartyAction::Kick { target } => {
            if snapshot.leader != Some(character) {
                disposition = "NOT_LEADER";
            } else if target == character || !snapshot.members.iter().any(|m| m.character == target)
            {
                disposition = "NOT_MEMBER";
            } else {
                remove_member_with_succession(tx, party.ok_or(reject("leader party"))?, target)
                    .await?;
            }
        }
        PartyAction::TransferLeader { target } => {
            if snapshot.leader.is_some_and(|leader| leader != character) {
                disposition = "NOT_LEADER"
            } else if !snapshot.members.iter().any(|m| m.character == target) {
                disposition = "NOT_MEMBER"
            } else {
                sqlx::query("UPDATE game_parties SET leader_character_id=encode($1,'hex')::uuid,revision=revision+1 WHERE party_id=encode($2,'hex')::uuid").bind(target.as_slice()).bind(party.ok_or(reject("leader party"))?.as_slice()).execute(&mut **tx).await?;
            }
        }
        PartyAction::SetSharedExperience { enabled } => {
            // The same-TX strong read holds the current World party, not a PartyView
            // or a caller-supplied leader claim. The occurrence and audit path below
            // is shared with every existing membership operation.
            if snapshot.leader != Some(character) {
                disposition = "NOT_LEADER";
            } else {
                sqlx::query("UPDATE game_parties SET shared_xp_enabled=$1,revision=revision+1 WHERE party_id=encode($2,'hex')::uuid AND shared_xp_enabled IS DISTINCT FROM $1")
                    .bind(enabled)
                    .bind(party.ok_or(reject("leader party"))?.as_slice())
                    .execute(&mut **tx)
                    .await?;
            }
        }
        PartyAction::Block { target } => {
            crate::domain::CharacterId::from_bytes(target)
                .map_err(|_| reject("block target UUIDv7"))?;
            if target == character
                || !visible.is_some_and(|target_proof| {
                    target_proof.character() == target && target_proof.matches(authority)
                })
            {
                disposition = "NOT_VISIBLE";
            } else {
                let existing: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_social_blocks WHERE character_id=encode($1,'hex')::uuid AND blocked_character_id=encode($2,'hex')::uuid)")
                    .bind(character.as_slice()).bind(target.as_slice()).fetch_one(&mut **tx).await?;
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_social_blocks WHERE character_id=encode($1,'hex')::uuid")
                    .bind(character.as_slice()).fetch_one(&mut **tx).await?;
                if !existing && count >= 100 {
                    disposition = "RESOURCE_LIMIT";
                } else {
                    // Lock the invitation's owning party before either its row or consent rows.
                    // The target leads at most one party. A block cancels only that party's invite.
                    let inviting_party: Option<String> = sqlx::query_scalar("SELECT p.party_id::text FROM game_parties p WHERE p.world_id=encode($1,'hex')::uuid AND p.leader_character_id=encode($2,'hex')::uuid AND EXISTS(SELECT 1 FROM game_party_invitations i WHERE i.party_id=p.party_id AND i.invitee=encode($3,'hex')::uuid) FOR UPDATE OF p")
                        .bind(world.as_slice()).bind(target.as_slice()).bind(character.as_slice()).fetch_optional(&mut **tx).await?;
                    if let Some(inviting_party) = inviting_party {
                        let inviting_party = uuid(inviting_party)?;
                        let deleted = sqlx::query("DELETE FROM game_party_invitations WHERE party_id=encode($1,'hex')::uuid AND invitee=encode($2,'hex')::uuid")
                            .bind(inviting_party.as_slice()).bind(character.as_slice()).execute(&mut **tx).await?.rows_affected();
                        if deleted != 0 {
                            sqlx::query("UPDATE game_parties SET revision=revision+1 WHERE party_id=encode($1,'hex')::uuid")
                                .bind(inviting_party.as_slice()).execute(&mut **tx).await?;
                            close_leader_only_party_without_invitations(tx, inviting_party).await?;
                        }
                    }
                    sqlx::query("INSERT INTO game_character_social_blocks(character_id,blocked_character_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ON CONFLICT DO NOTHING")
                        .bind(character.as_slice()).bind(target.as_slice()).execute(&mut **tx).await?;
                }
            }
        }
        PartyAction::Unblock { target } => {
            crate::domain::CharacterId::from_bytes(target)
                .map_err(|_| reject("unblock target UUIDv7"))?;
            // The server resolves its retained block handle to this existing own-list key.
            // No target existence/presence query or target DATA is returned.
            sqlx::query("DELETE FROM game_character_social_blocks WHERE character_id=encode($1,'hex')::uuid AND blocked_character_id=encode($2,'hex')::uuid")
                .bind(character.as_slice()).bind(target.as_slice()).execute(&mut **tx).await?;
        }
        PartyAction::SetPartyInvites { anyone } => {
            sqlx::query("INSERT INTO game_character_social_settings(character_id,party_invites,channel_visibility,source_policy) VALUES(encode($1,'hex')::uuid,$2,1,'PARTYPVP0-PARTIES-AND-PVP-V1') ON CONFLICT(character_id) DO UPDATE SET party_invites=EXCLUDED.party_invites")
                .bind(character.as_slice()).bind(if anyone {1_i16} else {2_i16}).execute(&mut **tx).await?;
        }
        PartyAction::SetChannelVisibility { hidden } => {
            if let Some(id) = party {
                sqlx::query("SELECT party_id FROM game_parties WHERE party_id=encode($1,'hex')::uuid FOR UPDATE")
                    .bind(id.as_slice()).fetch_one(&mut **tx).await?;
            }
            let old: Option<i16> = sqlx::query_scalar("SELECT channel_visibility FROM game_character_social_settings WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
                .bind(character.as_slice()).fetch_optional(&mut **tx).await?;
            let setting = if hidden { 2_i16 } else { 1_i16 };
            sqlx::query("INSERT INTO game_character_social_settings(character_id,party_invites,channel_visibility,source_policy) VALUES(encode($1,'hex')::uuid,1,$2,'PARTYPVP0-PARTIES-AND-PVP-V1') ON CONFLICT(character_id) DO UPDATE SET channel_visibility=EXCLUDED.channel_visibility")
                .bind(character.as_slice()).bind(setting).execute(&mut **tx).await?;
            if let Some(id) = party {
                let presence_changed = snapshot
                    .members
                    .iter()
                    .find(|member| member.character == character)
                    .is_some_and(|member| match member.presence {
                        PartyPresence::Channel => hidden || channel.is_none(),
                        PartyPresence::Hidden => !hidden && channel.is_some(),
                        PartyPresence::Offline => true,
                    });
                // The effective default is PARTY. Any actual authorization change, including
                // repairing an inconsistent old visible record, invalidates the party epoch.
                if old.unwrap_or(1) != setting || presence_changed {
                    sqlx::query("UPDATE game_parties SET revision=revision+1 WHERE party_id=encode($1,'hex')::uuid")
                        .bind(id.as_slice()).execute(&mut **tx).await?;
                }
                refresh_current_member_presence(tx, world, channel, character).await?;
            }
        }
        PartyAction::Leave => {
            if !leave_clear {
                disposition = "LOGOUT_BLOCKED";
            } else if let Some(id) = party {
                remove_member_with_succession(tx, id, character).await?;
            }
        }
    }
    if let Some(id) = party {
        close_leader_only_party_without_invitations(tx, id).await?;
    }
    snapshot = read_world_party_in_transaction(tx, authority).await?;
    let value = json!({"disposition":disposition,"party_id":snapshot.party_id.map(|id|id.iter().map(|b|format!("{b:02x}")).collect::<String>()),"revision":snapshot.revision});
    let id: String = sqlx::query_scalar("SELECT game_character_uuid_v7()::text")
        .fetch_one(&mut **tx)
        .await?;
    sqlx::query("INSERT INTO game_world_party_receipts(game_session_id,command_id,receipt_id,world_id,character_id,connection_generation,lease_generation,scope_generation,intent,binding,result) VALUES(encode($1,'hex')::uuid,$2::text::numeric,$3::uuid,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric,$7::text::numeric,$8::text::numeric,$9,$10,$11)")
 .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(&id).bind(world.as_slice()).bind(character.as_slice()).bind(authority.connection_generation().get().to_string()).bind(authority.character_lease_generation().to_string()).bind(authority.scope_generation().to_string()).bind(&intent).bind(&binding).bind(&value).execute(&mut **tx).await?;
    sqlx::query(
        "INSERT INTO game_world_party_audit_outbox(receipt_id,envelope) VALUES($1::uuid,$2)",
    )
    .bind(&id)
    .bind(&intent)
    .execute(&mut **tx)
    .await?;
    result(&value, false, uuid(id)?)
}

/// The caller already holds the serialized World owner and current party row.
async fn close_leader_only_party_without_invitations(
    tx: &mut Transaction<'_, Postgres>,
    party: [u8; 16],
) -> Result<bool> {
    let changed=sqlx::query("DELETE FROM game_parties p WHERE p.party_id=encode($1,'hex')::uuid AND (SELECT count(*) FROM game_party_members m WHERE m.party_id=p.party_id)<=1 AND NOT EXISTS(SELECT 1 FROM game_party_invitations i WHERE i.party_id=p.party_id)")
        .bind(party.as_slice()).execute(&mut **tx).await?.rows_affected();
    Ok(changed != 0)
}
/// The terminal-release owner calls this in its deciding transaction, after fencing the
/// exact session terminal and before releasing its claims. Disconnect grace is not logout.
pub(super) async fn remove_terminal_member_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    session: crate::foundation::GameSessionId,
) -> Result<()> {
    let row = sqlx::query("SELECT r.world_id::text,r.character_id::text FROM game_durability_reconnect_sessions s JOIN game_character_roots r USING(character_id) JOIN game_party_members m USING(character_id) WHERE s.game_session_id=encode($1,'hex')::uuid AND s.session_state=3 FOR SHARE OF s,r")
        .bind(session.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(()) };
    let world = uuid(row.try_get("world_id")?)?;
    let character = uuid(row.try_get("character_id")?)?;
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    let party: Option<String> = sqlx::query_scalar("SELECT party_id::text FROM game_party_members WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(character.as_slice()).fetch_optional(&mut **tx).await?;
    if let Some(party) = party {
        remove_member_with_succession(tx, uuid(party)?, character).await?;
    }
    Ok(())
}

/// chsw: the terminal release of a voluntary Channel switch keeps the member in its Party and
/// holds the membership until the fresh admission into the target Channel takes it back
/// (migration 2859). Called in the same deciding transaction instead of
/// [`remove_terminal_member_in_transaction`].
pub(super) async fn hold_terminal_member_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    session: crate::foundation::GameSessionId,
) -> Result<()> {
    sqlx::query("INSERT INTO game_channel_switch_party_holds(character_id,held_until_ms) SELECT m.character_id,floor(extract(epoch FROM clock_timestamp())*1000)::bigint+game_channel_switch_party_hold_ms() FROM game_durability_reconnect_sessions s JOIN game_party_members m USING(character_id) WHERE s.game_session_id=encode($1,'hex')::uuid AND s.session_state=3 ON CONFLICT(character_id) DO UPDATE SET held_until_ms=EXCLUDED.held_until_ms")
        .bind(session.as_bytes().as_slice()).execute(&mut **tx).await?;
    Ok(())
}

/// chsw: one expired switch hold of `world` whose Character has no current session leaves its
/// Party as the ordinary logout would. Returns whether a member left.
async fn release_expired_switch_hold_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
) -> Result<bool> {
    let row = sqlx::query("SELECT h.character_id::text,m.party_id::text FROM game_channel_switch_party_holds h JOIN game_party_members m USING(character_id) JOIN game_parties p USING(party_id) WHERE p.world_id=encode($1,'hex')::uuid AND h.held_until_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=h.character_id AND s.session_state IN(1,2)) ORDER BY h.held_until_ms,h.character_id LIMIT 1 FOR UPDATE OF h,m")
        .bind(world.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else { return Ok(false) };
    let character = uuid(row.try_get("character_id")?)?;
    let party = uuid(row.try_get("party_id")?)?;
    remove_member_with_succession(tx, party, character).await?;
    Ok(true)
}

async fn remove_member_with_succession(
    tx: &mut Transaction<'_, Postgres>,
    party: [u8; 16],
    character: [u8; 16],
) -> Result<()> {
    sqlx::query(
        "SELECT game_party_remove_with_succession(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
    )
    .bind(party.as_slice())
    .bind(character.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}
/// Whether World `$1` has an expired switch hold or invitation for the pass below, which proves
/// the row it takes again.
const EXPIRED_PARTY_ROWS: &str = "SELECT EXISTS(SELECT 1 FROM game_channel_switch_party_holds h JOIN game_party_members m USING(character_id) JOIN game_parties p USING(party_id) WHERE p.world_id=encode($1,'hex')::uuid AND h.held_until_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=h.character_id AND s.session_state IN(1,2))) OR EXISTS(SELECT 1 FROM game_parties p JOIN game_party_invitations i USING(party_id) WHERE p.world_id=encode($1,'hex')::uuid AND i.expires_at<=clock_timestamp())";

/// At most100 oldest expired invitations, exactly one party per transaction, after one expired
/// Channel-switch Party hold (chsw). The current
/// scoped owner is independently fenced; World serialization prevents cross-Channel races.
pub async fn cleanup_expired_world_party_invitations_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &super::spell_item_transaction::SpellItemScopeAuthority,
) -> Result<usize> {
    super::spell_item_transaction::check_scope_transaction(tx, authority).await?;
    let world = authority.world_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    if release_expired_switch_hold_in_transaction(tx, world).await? {
        return Ok(1);
    }
    let party:Option<String>=sqlx::query_scalar("SELECT p.party_id::text FROM game_parties p JOIN game_party_invitations i USING(party_id) WHERE p.world_id=encode($1,'hex')::uuid AND i.expires_at<=clock_timestamp() ORDER BY i.expires_at,i.party_id,i.invitee LIMIT 1 FOR UPDATE OF p")
        .bind(world.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(party) = party else { return Ok(0) };
    let party = uuid(party)?;
    let removed=sqlx::query("DELETE FROM game_party_invitations WHERE (party_id,invitee) IN(SELECT party_id,invitee FROM game_party_invitations WHERE party_id=encode($1,'hex')::uuid AND expires_at<=clock_timestamp() ORDER BY expires_at,invitee LIMIT 100 FOR UPDATE)")
        .bind(party.as_slice()).execute(&mut **tx).await?.rows_affected();
    if removed > 0 {
        sqlx::query(
            "UPDATE game_parties SET revision=revision+1 WHERE party_id=encode($1,'hex')::uuid",
        )
        .bind(party.as_slice())
        .execute(&mut **tx)
        .await?;
    }
    close_leader_only_party_without_invitations(tx, party).await?;
    usize::try_from(removed).map_err(|_| reject("party cleanup bound"))
}
/// Explicit social-baseline initialization at genuine admission. The accepted default for
/// an absent row is ANYONE/PARTY; this source producer may materialize those same defaults.
pub async fn initialize_party_social_baseline_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<()> {
    owner(tx, authority).await?;
    sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR UPDATE").bind(authority.character_id_bytes().as_slice()).fetch_one(&mut **tx).await?;
    sqlx::query("INSERT INTO game_character_social_settings(character_id,party_invites,channel_visibility,source_policy) VALUES(encode($1,'hex')::uuid,1,1,'PARTYPVP0-PARTIES-AND-PVP-V1') ON CONFLICT(character_id) DO NOTHING")
        .bind(authority.character_id_bytes().as_slice()).execute(&mut **tx).await?;
    Ok(())
}
/// Joining/creating a party consumes current durable privacy. Absence has the accepted
/// PARTY default (§3), while a present HIDDEN setting never writes a Channel identifier.
async fn initial_member_presence(
    tx: &mut Transaction<'_, Postgres>,
    character: [u8; 16],
    channel: Option<[u8; 16]>,
) -> Result<(i16, Option<Vec<u8>>)> {
    let setting: Option<i16> = sqlx::query_scalar("SELECT channel_visibility FROM game_character_social_settings WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
        .bind(character.as_slice()).fetch_optional(&mut **tx).await?;
    match setting {
        None | Some(1) => Ok(channel.map_or((2, None), |channel| (1, Some(channel.to_vec())))),
        Some(2) => Ok((2, None)),
        _ => Err(reject("stored party channel visibility")),
    }
}

/// Whether [`refresh_current_member_presence`] would leave Character `$1` of World `$2` in
/// Channel `$3` as it is stored, or finds it in no party.
const PRESENCE_IS_STORED: &str = "SELECT NOT EXISTS(SELECT 1 FROM game_party_members m JOIN game_parties p USING(party_id) LEFT JOIN game_character_social_settings s ON s.character_id=m.character_id WHERE m.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND (m.absence_observed_at IS NOT NULL OR m.presence_state<>CASE WHEN COALESCE(s.channel_visibility,1)=1 AND $3::bytea IS NOT NULL THEN 1 ELSE 2 END OR uuid_send(m.presence_channel_id) IS DISTINCT FROM CASE WHEN COALESCE(s.channel_visibility,1)=1 THEN $3::bytea END))";

async fn refresh_current_member_presence(
    tx: &mut Transaction<'_, Postgres>,
    world: [u8; 16],
    channel: Option<[u8; 16]>,
    character: [u8; 16],
) -> Result<()> {
    let setting:Option<i16>=sqlx::query_scalar("SELECT channel_visibility FROM game_character_social_settings WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
        .bind(character.as_slice()).fetch_optional(&mut **tx).await?;
    let state = match setting {
        None | Some(1) => {
            if channel.is_some() {
                1_i16
            } else {
                2_i16
            }
        }
        Some(2) => 2,
        _ => return Err(reject("current party presence consent unavailable")),
    };
    let target = if state == 1 {
        channel.map(|channel| channel.to_vec())
    } else {
        None
    };
    sqlx::query("SELECT p.party_id FROM game_parties p JOIN game_party_members m USING(party_id) WHERE m.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid FOR SHARE OF p")
        .bind(character.as_slice()).bind(world.as_slice()).fetch_optional(&mut **tx).await?;
    sqlx::query("UPDATE game_party_members m SET absence_observed_at=NULL,presence_state=$1,presence_channel_id=CASE WHEN $2::bytea IS NULL THEN NULL ELSE encode($2,'hex')::uuid END,presence_revision=presence_revision+1 FROM game_parties p WHERE m.party_id=p.party_id AND p.world_id=encode($3,'hex')::uuid AND m.character_id=encode($4,'hex')::uuid AND (m.presence_state<>$1 OR uuid_send(m.presence_channel_id) IS DISTINCT FROM $2::bytea OR m.absence_observed_at IS NOT NULL)")
        .bind(state).bind(target).bind(world.as_slice()).bind(character.as_slice()).execute(&mut **tx).await?;
    Ok(())
}
/// Admission/channel-entry source seam: actual independently current scope + canonical
/// actual actor/session yields the World Character. Unknown source never writes a presence.
pub async fn refresh_world_party_presence_for_scope_actor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> Result<PartySnapshot> {
    let presence = CurrentPartyPresence::qualify(runtime, actor, session)
        .ok_or(reject("party periodic current actor source"))?;
    refresh_world_party_presence_in_transaction(tx, root, scope, &presence).await
}

async fn refresh_world_party_presence_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    presence: &CurrentPartyPresence,
) -> Result<PartySnapshot> {
    let current = read_world_party_for_presence_in_transaction(tx, root, scope, presence).await?;
    if current.party_id.is_some() {
        refresh_current_member_presence(
            tx,
            current.world,
            scope.channel_bytes(),
            current.character,
        )
        .await?;
    }
    observe_world_party(tx, current.world, current.character).await
}

/// The principal's observed World party state on the lethal turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceDeathParty {
    pub id: [u8; 16],
    pub observed_revision: u64,
    pub shared_xp_enabled: bool,
    pub captured_at_unix_micros: i64,
}

impl super::DurabilityRoot {
    /// Genuine bounded World cleanup source pass. Unknown COMMIT is retried by the same
    /// expired-row predicate; no command occurrence, artificial caster or user payment exists.
    pub async fn drain_world_party_expiry(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<usize> {
        let record = recovery
            .record_for(self)
            .map_err(|_| reject("party cleanup recovery authority"))?;
        permit.check_scope(scope)?;
        if !self
            .finds_scope_work(record.clone(), node, scope, generation, EXPIRED_PARTY_ROWS)
            .await?
        {
            return Ok(0);
        }
        let node = node.clone();
        let mut context = permit;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let mut tx = super::spell_item_transaction::begin_spell_owner_transaction(
                        holder, deadline,
                    )
                    .await?;
                    let authority =
                        super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        )
                        .await
                        .map_err(|_| super::DurabilityError::Unavailable)?;
                    let count =
                        cleanup_expired_world_party_invitations_in_transaction(&mut tx, &authority)
                            .await
                            .map_err(|_| super::DurabilityError::Unavailable)?;
                    super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(count)
                })
            })
            .await
            .map_err(SpellItemError::from)
    }
    /// Check current membership for the party frozen at death. History can advance
    /// a stale Channel flag only as far as the lethal turn, across all Channels.
    pub async fn read_source_death_party(
        &self,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        fence: super::item_transfer::CurrentCharacterItemFence,
        died_at_unix_ms: u64,
        frozen: SourceDeathParty,
    ) -> std::result::Result<Vec<[u8; 16]>, super::DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| super::DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| {
            Box::pin(async move {
                let mut tx = super::db::begin_semantic_transaction(holder, deadline).await?;
                super::character_authority::assert_recovery_fence(&mut tx, &record).await?;
                super::character_progression::assert_item_only_fence(&mut tx, &fence, &node)
                    .await?.map_err(|_| super::DurabilityError::Unavailable)?;
                let world = *fence.runtime_scope.world_id().as_bytes();
                let principal = *fence.character_id.as_bytes();
                sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext(encode($1::bytea,'hex')))")
                    .bind(world.as_slice()).execute(&mut *tx).await?;
                let roster = sqlx::query_scalar::<_, Vec<u8>>(
                    "SELECT uuid_send(member.character_id) FROM game_party_members member \
                     JOIN game_party_members principal USING (party_id) \
                     JOIN game_parties party USING (party_id) \
                     WHERE member.party_id=encode($1,'hex')::uuid \
                       AND principal.character_id=encode($2,'hex')::uuid \
                       AND party.world_id=encode($3,'hex')::uuid \
                       AND floor(extract(epoch FROM principal.joined_at)*1000) <= $4::text::numeric \
                       AND floor(extract(epoch FROM member.joined_at)*1000) <= $4::text::numeric \
                       AND COALESCE(( \
                           SELECT CASE WHEN history.revision > $6::text::numeric THEN history.enabled ELSE $7 END \
                           FROM game_party_shared_xp_history history \
                           WHERE history.party_id=encode($1,'hex')::uuid \
                             AND history.changed_at <= TIMESTAMPTZ 'epoch' + $5::bigint * INTERVAL '1 microsecond' \
                           ORDER BY history.changed_at DESC, history.revision DESC LIMIT 1 \
                       ), $7) \
                     ORDER BY member.seq LIMIT 50",
                )
                .bind(frozen.id.as_slice())
                .bind(principal.as_slice())
                .bind(world.as_slice())
                .bind(died_at_unix_ms.to_string())
                .bind(frozen.captured_at_unix_micros)
                .bind(frozen.observed_revision.to_string())
                .bind(frozen.shared_xp_enabled)
                .fetch_all(&mut *tx).await?
                .into_iter()
                .map(|id| id.try_into().map_err(|_| super::DurabilityError::InvalidStoredState))
                .collect::<std::result::Result<Vec<_>, _>>()?;
                super::db::commit_semantic_read(tx, deadline).await?;
                Ok(roster)
            })
        }).await
    }

    /// Advisory, single-statement membership snapshot for a committed loot notice.
    /// No World writer lock: the caller revalidates the local actor before publication.
    pub async fn read_party_loot_roster(
        &self,
        world: crate::foundation::WorldId,
        character: crate::foundation::CharacterId,
    ) -> Result<PartySnapshot> {
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                let mut snapshots =
                    observe_world_party_batch(tx, *world.as_bytes(), vec![*character.as_bytes()])
                        .await
                        .map_err(|_| super::DurabilityError::Unavailable)?;
                snapshots
                    .pop()
                    .ok_or(super::DurabilityError::InvalidStoredState)
            })
        })
        .await
        .map_err(SpellItemError::from)
    }

    /// Complete current Channel-census source pass for node refresh/revision checks.
    /// The membership batch and its source authority stay inside one native transaction.
    pub async fn read_current_world_party_views(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        runtime: &crate::foundation::ChannelRuntimeV1,
    ) -> Result<Vec<PartySnapshot>> {
        let record = recovery
            .record_for(self)
            .map_err(|_| reject("party refresh recovery authority"))?;
        let node = node.clone();
        let scope = runtime.binding().runtime_scope();
        let generation = runtime.binding().scope_generation().get();
        let mut context = (self, runtime, permit);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (root, runtime, permit) = context;
                    let mut tx = super::spell_item_transaction::begin_spell_owner_transaction(
                        holder, deadline,
                    )
                    .await?;
                    let authority =
                        super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        )
                        .await
                        .map_err(|_| super::DurabilityError::Unavailable)?;
                    let views = read_world_party_views_for_scope_in_transaction(
                        &mut tx, root, &authority, runtime,
                    )
                    .await
                    .map_err(|_| super::DurabilityError::Unavailable)?;
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(views)
                })
            })
            .await
            .map_err(SpellItemError::from)
    }
    /// Admission/reentry source presence update is committed before any cache/output use.
    pub async fn refresh_current_world_party_presence(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        runtime: &crate::foundation::ChannelRuntimeV1,
        actor: crate::foundation::ExactActorRef,
        session: crate::foundation::GameSessionId,
    ) -> Result<PartySnapshot> {
        let presence = CurrentPartyPresence::qualify(runtime, actor, session)
            .ok_or(reject("party periodic current actor source"))?;
        self.refresh_sampled_world_party_presence(permit, recovery, node, &presence)
            .await
    }

    /// The party of a sampled Character whose stored presence already says what the sample says,
    /// or `None` when the pass below has something to prove or write.
    async fn look_at_party_presence(
        &self,
        record: crate::character_recovery_fence::CharacterRecoveryFenceV1,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        presence: &CurrentPartyPresence,
    ) -> Result<Option<PartySnapshot>> {
        let sampled = presence.sampled();
        let node = node.clone();
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                let scope = sampled.runtime_scope();
                if !super::character_progression::observe_runtime_scope_fence(
                    tx,
                    scope,
                    sampled.scope_generation(),
                    &node,
                )
                .await?
                {
                    return Ok(None);
                }
                let Some(character) = sampled.observe_current_character(tx).await? else {
                    return Ok(None);
                };
                let world = *scope.world_id().as_bytes();
                let channel = scope
                    .channel_id()
                    .map(|channel| channel.as_bytes().to_vec());
                let stored: bool = sqlx::query_scalar(PRESENCE_IS_STORED)
                    .bind(character.as_slice())
                    .bind(world.as_slice())
                    .bind(channel)
                    .fetch_one(&mut **tx)
                    .await?;
                if !stored {
                    return Ok(None);
                }
                look_at_world_party(tx, world, character)
                    .await
                    .map(Some)
                    .map_err(|_| super::DurabilityError::Unavailable)
            })
        })
        .await
        .map_err(SpellItemError::from)
    }

    /// The caller revalidates the sampled owner before installing the committed view.
    pub async fn refresh_sampled_world_party_presence(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        presence: &CurrentPartyPresence,
    ) -> Result<PartySnapshot> {
        let record = recovery
            .record_for(self)
            .map_err(|_| reject("party presence recovery authority"))?;
        permit.check_scope(presence.binding().runtime_scope())?;
        if let Some(view) = self
            .look_at_party_presence(record.clone(), node, presence)
            .await?
        {
            return Ok(view);
        }
        let node = node.clone();
        let binding = presence.binding();
        let scope = binding.runtime_scope();
        let generation = binding.scope_generation().get();
        let mut context = (self, permit, presence);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (root, permit, presence) = context;
                    let mut tx = super::spell_item_transaction::begin_spell_owner_transaction(
                        holder, deadline,
                    )
                    .await?;
                    let authority =
                        super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        )
                        .await
                        .map_err(|error| super::db::pass_refused(&error))?;
                    let view = refresh_world_party_presence_in_transaction(
                        &mut tx, root, &authority, presence,
                    )
                    .await
                    .map_err(|error| super::db::pass_refused(&error))?;
                    super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(view)
                })
            })
            .await
            .map_err(SpellItemError::from)
    }
}

/// Whether World `$1` has a member without a session whose row does not say so yet.
const UNMARKED_OFFLINE_MEMBERS: &str = "SELECT EXISTS(SELECT 1 FROM game_parties p JOIN game_party_members m USING(party_id) WHERE p.world_id=encode($1,'hex')::uuid AND (m.presence_state<>3 OR m.absence_observed_at IS NULL) AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=m.character_id AND s.session_state IN(1,2)))";

/// Current session absence is sufficient only to hide remote presence. It is NOT proof
/// of legal physical absence or cleared combat deadlines and never authorizes removal.
pub async fn cleanup_world_party_offline_presence_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
) -> Result<usize> {
    super::spell_item_transaction::check_scope_transaction(tx, scope).await?;
    let world = scope.world_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    let party:Option<String>=sqlx::query_scalar("SELECT p.party_id::text FROM game_parties p WHERE p.world_id=encode($1,'hex')::uuid AND EXISTS(SELECT 1 FROM game_party_members m WHERE m.party_id=p.party_id AND (m.presence_state<>3 OR m.absence_observed_at IS NULL) AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=m.character_id AND s.session_state IN(1,2))) ORDER BY p.created_at,p.party_id LIMIT 1 FOR UPDATE OF p")
        .bind(world.as_slice()).fetch_optional(&mut **tx).await?;
    let Some(party) = party else { return Ok(0) };
    let party = uuid(party)?;
    let changed=sqlx::query("UPDATE game_party_members m SET presence_state=3,presence_channel_id=NULL,presence_revision=presence_revision+1,absence_observed_at=COALESCE(absence_observed_at,clock_timestamp()) WHERE m.party_id=encode($1,'hex')::uuid AND (m.presence_state<>3 OR m.absence_observed_at IS NULL) AND NOT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s WHERE s.character_id=m.character_id AND s.session_state IN(1,2))")
        .bind(party.as_slice()).execute(&mut **tx).await?.rows_affected();
    if changed > 0 {
        sqlx::query(
            "UPDATE game_parties SET revision=revision+1 WHERE party_id=encode($1,'hex')::uuid",
        )
        .bind(party.as_slice())
        .execute(&mut **tx)
        .await?;
    }
    usize::try_from(changed).map_err(|_| reject("party offline presence bound"))
}
impl super::DurabilityRoot {
    pub async fn drain_world_party_offline_presence(
        &self,
        permit: &super::spell_owner_commit::SpellLanePermit,
        recovery: &super::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &super::runtime_scope_assignment::NodeIncarnationProof,
        scope: RuntimeScopeRefV1,
        generation: u64,
    ) -> Result<usize> {
        let record = recovery
            .record_for(self)
            .map_err(|_| reject("party offline recovery authority"))?;
        permit.check_scope(scope)?;
        if !self
            .finds_scope_work(
                record.clone(),
                node,
                scope,
                generation,
                UNMARKED_OFFLINE_MEMBERS,
            )
            .await?
        {
            return Ok(0);
        }
        let node = node.clone();
        let mut context = permit;
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, permit| {
                Box::pin(async move {
                    let mut tx = super::spell_item_transaction::begin_spell_owner_transaction(
                        holder, deadline,
                    )
                    .await?;
                    let authority =
                        super::spell_item_transaction::assert_spell_item_scope_with_recovery(
                            &mut tx, permit, &record, &node, scope, generation,
                        )
                        .await
                        .map_err(|_| super::DurabilityError::Unavailable)?;
                    let count =
                        cleanup_world_party_offline_presence_in_transaction(&mut tx, &authority)
                            .await
                            .map_err(|_| super::DurabilityError::Unavailable)?;
                    super::db::commit_semantic_transaction(tx, deadline).await?;
                    Ok(count)
                })
            })
            .await
            .map_err(SpellItemError::from)
    }
}

/// Called only after current recovery/session/node fencing, in the chat custody transaction.
/// Shares the Party writer's World lock, so leave/kick/disband cannot race acceptance.
pub(super) async fn read_chat_membership_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    fence: &super::item_transfer::CurrentCharacterItemFence,
    sent_at_micros: Option<u64>,
) -> std::result::Result<Option<[u8; 16]>, super::DurabilityError> {
    let world = *fence.runtime_scope.world_id().as_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    let lifecycle: Option<i16> = sqlx::query_scalar("SELECT lifecycle FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    if lifecycle != Some(1) {
        return Err(super::DurabilityError::Unavailable);
    }
    let party = observe_world_party(tx, world, *fence.character_id.as_bytes())
        .await
        .map_err(|_| super::DurabilityError::Unavailable)?
        .party_id;
    if let Some(at) = sent_at_micros {
        let already_member: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_party_members WHERE character_id=encode($1,'hex')::uuid AND floor(extract(epoch FROM joined_at)*1000000)::numeric <= $2::text::numeric)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(at.to_string()).fetch_one(&mut **tx).await?;
        if !already_member {
            return Ok(None);
        }
    }
    Ok(party)
}

/// Same strongly ordered membership resolver, using pre-await visible observations.
pub async fn read_world_party_views_for_observations_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &super::DurabilityRoot,
    scope: &super::spell_item_transaction::SpellItemScopeAuthority,
    observations: &[std::sync::Arc<
        super::admission_journal::party_target_binding::CurrentVisibleActorObservation,
    >],
) -> Result<Vec<PartySnapshot>> {
    super::spell_item_transaction::check_scope_transaction(tx, scope).await?;
    let mut characters = std::collections::BTreeSet::new();
    for observed in observations {
        let character=super::admission_journal::party_target_binding::current_visible_character_for_source_read_in_transaction(tx,root,scope,observed).await?.ok_or(reject("party source observation"))?;
        if !characters.insert(character) {
            return Err(reject("party duplicate source Character"));
        }
    }
    let world = scope.world_bytes();
    sqlx::query("SELECT pg_advisory_xact_lock(45,hashtext($1))")
        .bind(world.iter().map(|b| format!("{b:02x}")).collect::<String>())
        .execute(&mut **tx)
        .await?;
    observe_world_party_batch(tx, world, characters.into_iter().collect()).await
}
