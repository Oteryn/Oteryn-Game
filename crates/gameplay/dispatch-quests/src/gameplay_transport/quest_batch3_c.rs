//! Source boss-death quest continuations on the existing captured lethal queue.
//! Crystal 201189f HeartBossDeath:26-138; CourtWarlock:323-329;
//! MagmaBubbleDeath:12-23 and GoblinLeaderDeath:3-8.
//! Herald shares credit through the present most-damage player's World party.

use crate::durability::quest_state::native_kills::{NativeDeathSource, NativeQuestDeath};
use crate::durability::quest_state::source_deaths::SourceDeathContext;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kills::Recipient;
use oteryn_gameplay_quests::quest::source_deaths;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub observed_revision: u64,
    pub objectives: Vec<&'static str>,
}

/// Called under the original lethal turn. The enclosing capture cache retains
/// this exact result for corpse/command replay; later entrants are never added.
pub fn capture(
    runtime: &ChannelRuntimeV1,
    entry: &PendingKillSettlement,
    principal_present: bool,
    room_source: Option<&str>,
    snapshots: impl Iterator<Item = Snapshot>,
) -> Vec<Recipient> {
    let Ok(rules) = source_deaths::rules() else {
        return Vec::new();
    };
    let mut rules = rules
        .iter()
        .filter(|rule| rule.matches_creature(&entry.creature))
        .peekable();
    if rules.peek().is_none() {
        return Vec::new();
    }
    let Ok(census) = runtime.positioned_melee_census() else {
        return Vec::new();
    };
    let protected_victory = entry
        .activity_death
        .as_ref()
        .and_then(|death| Some((death.died_at_unix_ms, death.protected_survivors?)));
    let scope = entry.facts.death.runtime_scope();
    let generation = entry.facts.death.scope_ownership_generation().get();
    let principal = entry.facts.principal;
    if runtime.binding().runtime_scope() != scope || runtime.owner_fence().is_err() {
        return Vec::new();
    }
    // Crystal's Player damage map includes contributors past the ordinary reward cap.
    let Ok(damage_shares) = runtime.all_source_player_damage_shares(entry.target) else {
        return Vec::new();
    };
    let herald = entry.creature
        == crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::CREATURE;
    let herald_party = herald
        .then(|| match runtime.herald_periodic_parties(entry.target) {
            Some(views) => views
                .iter()
                .find(|party| party.character == *principal.character.as_bytes()),
            None => runtime
                .cached_world_party(principal.actor, principal.session)
                .ok()
                .flatten(),
        })
        .flatten()
        .filter(|party| {
            party.character == *principal.character.as_bytes()
                && party.world == *scope.world_id().as_bytes()
                && party.party_id.is_some()
                && party.is_well_formed()
        });
    let mut recipients = Vec::new();
    for snapshot in snapshots {
        if snapshot.observed_revision == 0
            || !runtime
                .bound_attacker_lease(snapshot.actor, snapshot.session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == &snapshot.character
                        && lease.generation() == snapshot.lease_generation
                })
        {
            continue;
        }
        let Some((_, at, _)) = census.iter().find(|(actor, _, session)| {
            *actor == snapshot.actor && *session == Some(snapshot.session)
        }) else {
            continue;
        };
        let at = at.position();
        let position = [
            at.x,
            at.y,
            if protected_victory.is_some() {
                i32::from(at.floor)
            } else {
                -i32::from(at.floor)
            },
        ];
        let damaged = damage_shares.iter().any(|share| {
            share.actor == snapshot.actor
                && share.character.as_bytes() == &snapshot.character
                && share.total > 0
        });
        for key in &snapshot.objectives {
            let Some(rule) = source_deaths::rule(key) else {
                continue;
            };
            if !rule.matches_creature(&entry.creature)
                || !rule.admits_protected_survivors(protected_victory.map(|(_, survived)| survived))
                || rule.encounter_source.as_deref().is_some_and(|source| Some(source) != room_source)
                // Party rules retain only actors and quest starts seen at death.
                // The World owner supplies the ordered roster before settlement.
                || !rule.recipient_with_party(position, damaged, principal_present)
                || (herald && snapshot.character != *principal.character.as_bytes()
                    && !herald_party.is_some_and(|party| party.members.iter().any(|member| member.character == snapshot.character)))
                || (rule.top_damage_only
                    && (!principal_present
                        || principal.actor != snapshot.actor
                        || principal.session != snapshot.session
                        || principal.character.as_bytes() != &snapshot.character
                        || principal.lease_generation != snapshot.lease_generation))
            {
                continue;
            }
            let source = SourceDeathContext {
                scope,
                scope_generation: generation,
                character: snapshot.character,
                session: snapshot.session,
                lease_generation: snapshot.lease_generation,
                position,
                dealt_damage: damaged,
                protected_victory: rule.protected_victory.and(protected_victory),
                top_damage_character: (rule.top_damage_only || rule.top_damage_party)
                    .then_some(*principal.character.as_bytes()),
            };
            recipients.push(Recipient {
                actor: snapshot.actor,
                session: snapshot.session,
                character: snapshot.character,
                lease_generation: snapshot.lease_generation,
                death: NativeQuestDeath {
                    transition: (*key).into(),
                    creature: entry.creature.clone(),
                    observed_revision: snapshot.observed_revision,
                    definition_hash: None,
                    source: match &rule.encounter_source {
                        Some(callback) => NativeDeathSource::EncounterRoom {
                            source,
                            callback: callback.clone(),
                            death: entry.facts.death,
                        },
                        None if rule.creature == crate::content::bosses::activity_template::herald::HeraldFireFieldAttack::CREATURE
                            && matches!(
                                scope,
                                crate::foundation::RuntimeScopeRefV1::Instance { .. }
                            ) =>
                        {
                            NativeDeathSource::HeraldInstance {
                                source,
                                death: entry.facts.death,
                                died_at_unix_ms: entry.facts.died_at_unix_ms,
                            }
                        }
                        None => NativeDeathSource::Source(source),
                    },
                },
            });
        }
    }
    recipients
}
