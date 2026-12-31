//! PARTY-XP-1 planning under the consuming runtime/player and SQL locks.
use crate::domain::CharacterId;
use crate::durability::{
    DurabilityError, DurabilityRoot,
    kill_picture::KillPicture,
    spell_item_transaction::{SpellItemError, SpellItemScopeAuthority},
    world_party,
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, PartySnapshot, RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ChannelSpellStates, PendingKillSettlement};
use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
use oteryn_gameplay_social_rules::shared_experience_split::{
    SharedExperienceMember, SharedExperiencePool, damage_experience_pool, shared_experience_share,
};
use sqlx::{Postgres, Transaction};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type Result<T> = std::result::Result<T, SpellItemError>;
#[derive(Debug, Clone, Copy)]
pub struct XpParticipant {
    pub character: CharacterId,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub share: i64,
    pub event_neutral_share: i64,
    pub premium: bool,
    pub shared: bool,
    pub party_id: Option<[u8; 16]>,
    pub party_revision: Option<u64>,
}
#[derive(Debug)]
pub struct PartyXpPlan {
    pub source: PartySnapshot,
    pub shared: bool,
    pub members: Vec<XpParticipant>,
}
fn vocation(v: crate::spell::Vocation) -> u8 {
    use crate::spell::Vocation::*;
    match v {
        // TUTORIAL-1's vocationless Character adds no vocation to the shared bonus.
        crate::spell::Vocation::None => 0,
        Knight | EliteKnight => 1,
        Paladin | RoyalPaladin => 2,
        Sorcerer | MasterSorcerer => 3,
        Druid | ElderDruid => 4,
        Monk | ExaltedMonk => 5,
    }
}

/// One death can contain damage from several parties and solo Characters. Their damage
/// pools stay separate; eligibility failure in one party cannot confiscate a foreign share.
pub async fn plan_shared_xp_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &DurabilityRoot,
    scope: &SpellItemScopeAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    entry: &PendingKillSettlement,
) -> Result<PartyXpPlan> {
    let mut groups = Groups::new(runtime, entry)?;
    while let Some((actor, session)) = groups.take_next() {
        let observed = match world_party::read_world_party_xp_for_scope_actor_in_transaction(
            tx, root, scope, runtime, actor, session,
        )
        .await
        {
            Ok(observed) => observed,
            // The body still plays here but its stored claim does not match yet: the kill
            // waits. Once the body has left, the refusal is final.
            Err(SpellItemError::Rejected(_))
                if runtime.bound_attacker_lease(actor, session).is_ok() =>
            {
                return Err(DurabilityError::Unavailable.into());
            }
            Err(error) => return Err(error),
        };
        let mut source = observed.source;
        source.shared_xp_enabled = observed.enabled;
        let mut local = local_members(runtime, states, entry, &source)?;
        for member in &mut local {
            let current = crate::durability::admission_journal::party_target_binding::current_colocated_party_character_for_scope_in_transaction(tx, root, scope, runtime, member.actor, member.session).await?;
            if current != Some(*member.character.as_bytes()) {
                // This member has a body here, so its stale claim passes or the body leaves.
                return Err(DurabilityError::Unavailable.into());
            }
            let level: Option<i64> = sqlx::query_scalar(
                "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(member.character.as_bytes().as_slice())
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(level) = level {
                member.level =
                    u32::try_from(level).map_err(|_| SpellItemError::Rejected("XP level"))?;
            }
        }
        let leader_blocked = if let Some(leader) = source.leader {
            crate::durability::party_pz_fact::leader_pz_blocked_in_transaction(tx, scope, &leader)
                .await?
        } else {
            false
        };
        let missing_local = match scope.runtime_scope() {
            RuntimeScopeRefV1::Channel { channel_id, .. } => {
                channel_member_missing(&source, channel_id, &local)
            }
            RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } => {
                // Public PartyPresence does not encode private Instance identity. This
                // denial-only completeness check uses current exact session/lease claims;
                // every actual recipient above still proves its canonical admission.
                let missing = source
                    .members
                    .iter()
                    .filter(|member| !is_local(&local, &member.character))
                    .map(|member| {
                        member
                            .character
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>();
                if missing.is_empty() {
                    false
                } else {
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions s JOIN game_durability_admission_character_guards c ON c.character_id=s.character_id AND c.holder_game_session_id=s.game_session_id AND c.lease_generation=s.character_lease_generation JOIN game_durability_admission_account_guards a ON a.account_id=c.account_id AND a.holder_game_session_id=s.game_session_id AND a.presence_character_id=s.character_id WHERE s.character_id IN (SELECT value::uuid FROM unnest($1::text[]) value) AND c.eligible AND s.world_id=encode($2,'hex')::uuid AND s.runtime_scope_world_id=encode($2,'hex')::uuid AND s.runtime_scope_kind=2 AND s.runtime_scope_channel_id IS NULL AND s.runtime_scope_instance_id=encode($3,'hex')::uuid AND s.scope_ownership_generation=$4::text::numeric AND s.session_state IN (1,2))")
                        .bind(missing).bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice())
                        .bind(scope.generation().to_string()).fetch_one(&mut **tx).await?
                }
            }
        };
        groups.add(split_group(
            entry,
            scope.runtime_scope(),
            source,
            local,
            [leader_blocked, missing_local],
        )?)?;
    }
    groups.finish()
}

/// The same plan with what memory knows: the picture and the level of each Character. The death
/// happened in a Channel. A Character without a level in `levels` refuses the plan.
pub fn plan_shared_xp_from_memory(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    entry: &PendingKillSettlement,
    pictures: &BTreeMap<CharacterId, Arc<KillPicture>>,
    levels: &BTreeMap<CharacterId, u32>,
) -> Result<PartyXpPlan> {
    let unknown = || SpellItemError::Rejected("XP not known in memory");
    let scope = entry.facts.death.runtime_scope();
    let RuntimeScopeRefV1::Channel { channel_id, .. } = scope else {
        return Err(unknown());
    };
    let mut groups = Groups::new(runtime, entry)?;
    while let Some((actor, session)) = groups.take_next() {
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(|_| unknown())?;
        let character = character_of(lease.character_id().as_bytes())?;
        let picture = pictures.get(&character).ok_or_else(unknown)?;
        let source = picture.party().clone();
        let mut local = local_members(runtime, states, entry, &source)?;
        for member in &mut local {
            let theirs = pictures.get(&member.character).ok_or_else(unknown)?.party();
            if (theirs.party_id, theirs.revision) != (source.party_id, source.revision) {
                return Err(unknown());
            }
            member.level = *levels.get(&member.character).ok_or_else(unknown)?;
        }
        let missing_local = channel_member_missing(&source, channel_id, &local);
        let off = [picture.leader_blocked(), missing_local];
        groups.add(split_group(entry, scope, source, local, off)?)?;
    }
    groups.finish()
}

fn character_of(bytes: &[u8; 16]) -> Result<CharacterId> {
    CharacterId::from_bytes(*bytes).map_err(|_| SpellItemError::Rejected("XP character"))
}

/// The groups of a kill in their order: that of the reward principal, then that of each other
/// contributor who still plays here in the session that did the damage.
struct Groups<'k> {
    runtime: &'k ChannelRuntimeV1,
    entry: &'k PendingKillSettlement,
    contributors: std::vec::IntoIter<[u8; 16]>,
    covered: BTreeSet<[u8; 16]>,
    first: bool,
    plan: Option<PartyXpPlan>,
}

impl<'k> Groups<'k> {
    fn new(runtime: &'k ChannelRuntimeV1, entry: &'k PendingKillSettlement) -> Result<Self> {
        if entry.activity_at_death.is_none() {
            return Err(SpellItemError::Rejected("XP captured party bound"));
        }
        let mut contributors: Vec<_> = entry
            .damage_shares
            .iter()
            .map(|damage| *damage.character.as_bytes())
            .collect();
        contributors.sort_unstable();
        Ok(Self {
            runtime,
            entry,
            contributors: contributors.into_iter(),
            covered: BTreeSet::new(),
            first: true,
            plan: None,
        })
    }

    /// Somebody of the next group. [`Groups::add`] its plan before the next call.
    fn take_next(&mut self) -> Option<(ExactActorRef, GameSessionId)> {
        let principal = &self.entry.facts.principal;
        if std::mem::take(&mut self.first) {
            return Some((principal.actor, principal.session));
        }
        loop {
            let character = self.contributors.next()?;
            if self.covered.contains(&character) {
                continue;
            }
            // D52: a contributor whose original physical session has gone receives no new grant.
            if let Some(current) = current_contributor(self.runtime, self.entry, &character) {
                self.covered.insert(character);
                return Some(current);
            }
        }
    }

    fn add(&mut self, next: PartyXpPlan) -> Result<()> {
        if next.source.party_id.is_some() {
            self.covered
                .extend(next.source.members.iter().map(|member| member.character));
        } else {
            self.covered.insert(next.source.character);
        }
        let Some(plan) = &mut self.plan else {
            self.plan = Some(next);
            return Ok(());
        };
        plan.members.extend(next.members);
        if plan.members.len() > 50 {
            return Err(SpellItemError::Rejected("XP principal bound"));
        }
        Ok(())
    }

    fn finish(self) -> Result<PartyXpPlan> {
        let mut plan = self.plan.ok_or(SpellItemError::Rejected("XP census"))?;
        plan.members.sort_by_key(|member| member.character);
        if plan
            .members
            .windows(2)
            .any(|pair| pair[0].character == pair[1].character)
        {
            return Err(SpellItemError::Rejected("XP duplicate principal"));
        }
        Ok(plan)
    }
}

/// One Character of each group of a kill: the reward principal and every contributor who still
/// plays here. Two of one party may be named.
pub fn reward_candidates(
    runtime: &ChannelRuntimeV1,
    entry: &PendingKillSettlement,
) -> Vec<CharacterId> {
    let principal = entry.facts.principal.character.as_bytes();
    entry
        .damage_shares
        .iter()
        .map(|damage| damage.character.as_bytes())
        .filter(|character| current_contributor(runtime, entry, character).is_some())
        .chain([principal])
        .filter_map(|character| CharacterId::from_bytes(*character).ok())
        .collect()
}

/// The body of a contributor, in the session and under the lease that did the damage.
fn current_contributor(
    runtime: &ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    character: &[u8; 16],
) -> Option<(ExactActorRef, GameSessionId)> {
    let census = runtime.positioned_player_census().ok()?;
    census.into_iter().find_map(|(actor, _, session)| {
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        (lease.character_id().as_bytes() == character
            && entry.damage_shares.iter().any(|damage| {
                damage.character.as_bytes() == character
                    && damage.session == Some(session)
                    && damage.lease_generation == Some(lease.generation())
            }))
        .then_some((actor, session))
    })
}

/// One Character of a group that plays in this scope.
struct LocalMember {
    character: CharacterId,
    actor: ExactActorRef,
    session: GameSessionId,
    lease_generation: u64,
    at: crate::foundation::MovementLocalPosition,
    level: u32,
    vocation: u8,
    premium: bool,
}

fn is_local(local: &[LocalMember], character: &[u8; 16]) -> bool {
    local
        .iter()
        .any(|member| member.character.as_bytes() == character)
}

/// A member is on this Channel by its presence and has no body here.
fn channel_member_missing(
    source: &PartySnapshot,
    channel: crate::foundation::ChannelId,
    local: &[LocalMember],
) -> bool {
    source.members.iter().any(|member| {
        member.channel == Some(*channel.as_bytes()) && !is_local(local, &member.character)
    })
}

fn belongs(source: &PartySnapshot, character: &[u8; 16]) -> bool {
    if source.party_id.is_some() {
        source
            .members
            .iter()
            .any(|member| member.character == *character)
    } else {
        *character == source.character
    }
}

/// The members of `source` with a body here. The level is that of the live state.
fn local_members(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    entry: &PendingKillSettlement,
    source: &PartySnapshot,
) -> Result<Vec<LocalMember>> {
    let now = precise_death(entry)?.get();
    let mut local = Vec::new();
    for (actor, position, session) in runtime
        .positioned_player_census()
        .map_err(|_| SpellItemError::Rejected("XP census"))?
    {
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            continue;
        };
        let character = character_of(lease.character_id().as_bytes())?;
        if !belongs(source, character.as_bytes()) {
            continue;
        }
        let state = states
            .get(runtime, actor, session)
            .ok_or(SpellItemError::Rejected("XP player state"))?;
        local.push(LocalMember {
            character,
            actor,
            session,
            lease_generation: lease.generation(),
            at: position.position(),
            level: state.character_facts().level,
            vocation: vocation(state.source_party_vocation()),
            premium: state.hunting_premium_current(now),
        });
    }
    if local.len() > 50 {
        return Err(SpellItemError::Rejected("XP principal bound"));
    }
    Ok(local)
}

fn precise_death(
    entry: &PendingKillSettlement,
) -> Result<oteryn_simulation_determinism::SemanticTimeMicros> {
    let now = entry.activity_observed_at.ok_or(SpellItemError::Rejected(
        "XP precise death time unavailable",
    ))?;
    if now.get() / 1000 != entry.facts.death_at_ms {
        return Err(SpellItemError::Rejected("XP death clock mismatch"));
    }
    Ok(now)
}

/// Divide the experience of one group. Each of the two flags keeps a party from sharing.
fn split_group(
    entry: &PendingKillSettlement,
    scope: RuntimeScopeRefV1,
    source: PartySnapshot,
    local: Vec<LocalMember>,
    [leader_blocked, missing_local]: [bool; 2],
) -> Result<PartyXpPlan> {
    let now = precise_death(entry)?;
    let cells = entry
        .activity_at_death
        .as_deref()
        .ok_or(SpellItemError::Rejected("XP activity unavailable"))?;
    let rules: Vec<_> = if source.party_id.is_some() {
        local
            .iter()
            .map(|member| SharedExperienceMember {
                character: *member.character.as_bytes(),
                channel: scope,
                level: member.level,
                x: member.at.x,
                y: member.at.y,
                z: i32::from(member.at.floor),
                vocation: member.vocation,
                activity: cells
                    .iter()
                    .find(|cell| cell.character == *member.character.as_bytes())
                    .and_then(|cell| {
                        oteryn_gameplay_social_rules::shared_experience::committed_shared_experience_activity(
                            *cell,
                            member.character.as_bytes(),
                            member.lease_generation,
                            now,
                        )
                    }),
            })
            .collect()
    } else {
        Vec::new()
    };
    let total: u128 = entry
        .damage_shares
        .iter()
        .map(|d| u128::from(d.total))
        .sum();
    let base = entry
        .base_experience()
        .ok_or(SpellItemError::Rejected("no admitted XP source"))?;
    let contributions = entry
        .damage_shares
        .iter()
        .map(|d| (d.total, belongs(&source, d.character.as_bytes())))
        .collect::<Vec<_>>();
    let event_base = oteryn_gameplay_foundation::scheduled_events::scale_gain(
        u64::try_from(base).map_err(|_| SpellItemError::Rejected("XP damage overflow"))?,
        entry.event_experience_rate(),
    );
    let event_base = i64::try_from(event_base).unwrap_or(i64::MAX);
    // Event experience is part of the creature pool before either split rounds.
    // The parallel neutral split supplies the additive XP boost's share.
    let shared_share = |base| {
        let party_xp = damage_experience_pool(base, &contributions)
            .map_err(|_| SpellItemError::Rejected("XP damage overflow"))?;
        if rules.is_empty() {
            return Ok(None);
        }
        shared_experience_share(
            source.shared_xp_enabled && !missing_local,
            source.leader.unwrap_or([0; 16]),
            scope,
            leader_blocked,
            &rules,
            SharedExperiencePool {
                creature_xp: base,
                party_xp,
                // Crystal creature.cpp:538-575: a sharing party gets the experience of its
                // summons in full, inside the pool above.
                summon_xp: 0,
            },
        )
        .map_err(|_| SpellItemError::Rejected("XP invalid planner inputs"))
    };
    let share = shared_share(event_base)?;
    let neutral_share = if event_base == base {
        share
    } else {
        shared_share(base)?
    };
    let shared = share.is_some();
    let mut members = Vec::new();
    for present in local {
        let mut member = XpParticipant {
            character: present.character,
            actor: present.actor,
            session: present.session,
            share: 0,
            event_neutral_share: 0,
            premium: present.premium,
            shared,
            party_id: source.party_id,
            party_revision: source.revision,
        };
        let shares = if let (Some(share), Some(neutral_share)) = (share, neutral_share) {
            (share, neutral_share)
        } else if total > 0 {
            let Some(damage) = entry
                .damage_shares
                .iter()
                .find(|d| d.character.as_bytes() == member.character.as_bytes())
            else {
                // Dust uses the party roster and its own Premium/combat/range gates.
                // It does not require shared XP to be enabled or an XP contribution.
                if entry.forge.is_some() {
                    members.push(member);
                }
                continue;
            };
            if damage.session != Some(member.session)
                || damage.lease_generation != Some(present.lease_generation)
            {
                continue;
            }
            let damage_share = |base| {
                damage_experience(base, damage, total)
                    .ok_or(SpellItemError::Rejected("XP damage overflow"))
            };
            (damage_share(event_base)?, damage_share(base)?)
        } else {
            if member.character.as_bytes() != entry.facts.principal.character.as_bytes() {
                if entry.forge.is_some() {
                    members.push(member);
                }
                continue;
            }
            (event_base, base)
        };
        (member.share, member.event_neutral_share) = shares;
        members.push(member);
    }
    members.sort_by_key(|m| m.character);
    Ok(PartyXpPlan {
        source,
        shared,
        members,
    })
}

/// The experience one contributor has from its own damage and from that of its summons. Crystal
/// creature.cpp:1114-1133 rounds each attacker by itself and :1225-1238 halves a summon's.
fn damage_experience(
    base: i64,
    damage: &crate::foundation::RewardDamageShare,
    total: u128,
) -> Option<i64> {
    let base = u128::try_from(base).ok()?;
    let part = |dealt: u64| {
        base.checked_mul(u128::from(dealt))
            .and_then(|share| share.checked_div(total))
    };
    let own = part(damage.total.saturating_sub(damage.summon))?;
    let summon = part(damage.summon)? / 2;
    i64::try_from(own.checked_add(summon)?).ok()
}

/// Freeze bounded committed event data; consuming authority is re-proved in SQL.
pub fn capture_activity_at_death(
    runtime: &ChannelRuntimeV1,
    principal: crate::foundation::CharacterId,
    damage_shares: &[crate::foundation::RewardDamageShare],
    activity: &[SharedExperienceActivity],
) -> std::result::Result<Option<Vec<SharedExperienceActivity>>, crate::foundation::CarrierError> {
    // Cache data bounds event capture only. Every contributing party is independently
    // resolved again under the World owner at consumption, before any award.
    let mut captured = std::collections::BTreeSet::new();
    captured.insert(*principal.as_bytes());
    let census = runtime.positioned_player_census()?;
    let local = census
        .iter()
        .filter_map(|(a, _, s)| {
            runtime
                .bound_attacker_lease(*a, *s)
                .ok()
                .map(|l| *l.character_id().as_bytes())
        })
        .collect::<std::collections::BTreeSet<_>>();
    for (actor, _, session) in census {
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            continue;
        };
        if lease.character_id() != principal
            && !damage_shares
                .iter()
                .any(|d| d.character == lease.character_id())
        {
            continue;
        }
        captured.insert(*lease.character_id().as_bytes());
        if let Ok(Some(party)) = runtime.cached_world_party(actor, session)
            && party.is_well_formed()
        {
            captured.extend(
                party
                    .members
                    .iter()
                    .map(|m| m.character)
                    .filter(|id| local.contains(id)),
            );
        }
        if captured.len() > 50 {
            break;
        }
    }
    Ok(captured_activity(&captured, activity))
}

fn captured_activity(
    captured: &BTreeSet<[u8; 16]>,
    activity: &[SharedExperienceActivity],
) -> Option<Vec<SharedExperienceActivity>> {
    if captured.len() > 50 {
        // No complete activity picture fits. Keep the damage-based plan for each contributor.
        Some(Vec::new())
    } else {
        let mut cells = std::collections::BTreeMap::new();
        for cell in activity
            .iter()
            .copied()
            .filter(|a| captured.contains(&a.character))
        {
            let old = cells.entry(cell.character).or_insert(cell);
            if (cell.lease_generation, cell.at) > (old.lease_generation, old.at) {
                *old = cell;
            }
        }
        Some(cells.into_values().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{SharedExperienceActivity, captured_activity, damage_experience};

    #[test]
    fn oversized_party_activity_allows_damage_only_experience() {
        let mut captured = (0..51)
            .map(|member| [member; 16])
            .collect::<super::BTreeSet<_>>();
        let cell = SharedExperienceActivity {
            character: [0; 16],
            lease_generation: 1,
            at: oteryn_simulation_determinism::SemanticTimeMicros::from_micros(1),
        };
        assert!(captured_activity(&captured, &[cell]).is_some_and(|cells| cells.is_empty()));
        assert!(captured.remove(&[50; 16]));
        assert!(matches!(
            captured_activity(&captured, &[cell]).as_deref(),
            Some([only]) if only.character == cell.character
                && only.lease_generation == cell.lease_generation
                && only.at == cell.at
        ));
    }

    /// Crystal creature.cpp:1114-1133,1225-1238: each attacker is rounded down by itself, then a
    /// summon's share is halved and rounded down again.
    #[test]
    fn the_damage_of_a_summon_brings_half_the_experience() -> Result<(), String> {
        let character = crate::foundation::CharacterId::decode(&[
            7, 7, 7, 7, 7, 7, 0x70, 7, 0x80, 7, 7, 7, 7, 7, 7, 7,
        ])
        .map_err(|error| format!("{error:?}"))?;
        for (summon, expected) in [(0, 101), (40, 80), (100, 50)] {
            let share = crate::foundation::RewardDamageShare {
                character,
                total: 100,
                summon,
                lease_generation: None,
                session: None,
                last_damage_at_ms: None,
            };
            assert_eq!(damage_experience(101, &share, 100), Some(expected));
        }
        Ok(())
    }
}
