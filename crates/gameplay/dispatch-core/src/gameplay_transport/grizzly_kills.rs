//! Core part of `gameplay_transport::grizzly_kills`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod encounters;
pub mod guardians;
pub mod native_goals;

use super::kill_reward::PendingKillSettlement;
use crate::durability::character_equipment::EquipmentSnapshot;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use crate::foundation::PartySnapshot;
pub use encounters::KosheiVisitClaim;
use oteryn_gameplay_quests::quest::grizzly_adams::GrizzlyAction;
use std::sync::Arc;
use std::sync::OnceLock;

/// A coherent quest snapshot is a capture predecessor, never write permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskSnapshot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub observed_revision: u64,
    pub active_tasks: Vec<u8>,
    pub organisms: i64,
    pub native_counters: Vec<NativeCounterCapture>,
    pub source_objectives: Vec<&'static str>,
    pub active_goals: Vec<String>,
    pub objective_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeCounterCapture {
    pub transition: String,
    pub creature: String,
    pub definition_hash: Option<[u8; 32]>,
    pub death_area: Option<oteryn_gameplay_quests::quest::authored_bindings::kills::DeathArea>,
    pub encounter_source: Option<String>,
    pub creditable: bool,
    pub raid_required: bool,
    pub prerequisite_checkpoint: bool,
    pub outfit_reward:
        Option<oteryn_gameplay_quests::quest::authored_bindings::kills::KillOutfitReward>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub actions: Vec<GrizzlyAction>,
    pub objective_actions: Vec<String>,
}

/// At most 50 source-party recipients with three tasks and one boss action each,
/// plus one personal native principal with at most 16 goals. Retained by the queued death.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrozenGrizzlyDeath {
    pub source: Option<PartySnapshot>,
    pub recipients: Vec<Recipient>,
    pub native: Vec<super::quest_kills::Recipient>,
    pub sequence_terminal: bool,
    pub source_party_at_death: Option<crate::durability::world_party::SourceDeathParty>,
    pub spike_feedback: OnceLock<Vec<OnceLock<()>>>,
    pub highest_experience: OnceLock<Option<[u8; 16]>>,
    pub source_party: OnceLock<Vec<[u8; 16]>>,
    pub native_goals: Option<native_goals::Recipient>,
}

impl FrozenGrizzlyDeath {
    /// Only the captured loot principal's eligible objectives may select a corpse drop.
    pub fn admits_objective(&self, principal: &[u8; 16], recipient: &[u8; 16]) -> bool {
        recipient == principal
            || self
                .source_party
                .get()
                .is_some_and(|roster| roster.contains(recipient))
    }

    /// Whether a quest of somebody gets anything from this death. Every accepted death is
    /// captured, most of them with nothing in it.
    pub fn has_credit(&self) -> bool {
        !self.recipients.is_empty()
            || !self.native.is_empty()
            || self.native_goals.is_some()
            || self.sequence_terminal
    }

    pub fn loot_objectives(&self, principal: &[u8; 16]) -> Vec<&str> {
        self.recipients
            .iter()
            .filter(|recipient| &recipient.character == principal)
            .flat_map(|recipient| recipient.objective_actions.iter().map(String::as_str))
            .collect()
    }
}

/// Capture memory only; there is no independently drained queue here. Sessions are
/// bounded by the runtime's committed player census. Replayed corpse projections retain
/// their first capture, bounded by the carrier's existing pinned/unpinned corpse ceilings.
#[derive(Debug, Default)]
pub struct GrizzlyCaptureCache {
    pub guardians: Vec<guardians::GuardianSlot>,
    pub sessions: Vec<TaskSnapshot>,
    pub equipment: std::collections::HashMap<GameSessionId, (ExactActorRef, EquipmentSnapshot)>,
    pub deaths: Vec<(ExactActorRef, [u8; 16], Arc<FrozenGrizzlyDeath>)>,
    pub encounters: Vec<encounters::EncounterRun>,
    pub hits: super::quest_hits::queue::HitQueue,
}

impl GrizzlyCaptureCache {
    pub fn install_equipment(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        equipment: EquipmentSnapshot,
    ) {
        self.equipment
            .retain(|session, (actor, _)| runtime.player_control_facts(*actor, *session).is_ok());
        self.equipment.insert(session, (actor, equipment));
    }

    pub fn equipment_for(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<EquipmentSnapshot> {
        self.equipment
            .get(&session)
            .filter(|(owner, _)| *owner == actor)
            .map(|(_, equipment)| equipment.clone())
    }

    pub fn remember(
        &mut self,
        target: ExactActorRef,
        occurrence: [u8; 16],
        captured: impl FnOnce(&Self) -> FrozenGrizzlyDeath,
    ) -> Arc<FrozenGrizzlyDeath> {
        if let Some((_, _, death)) = self.deaths.iter().find(|(_, id, _)| *id == occurrence) {
            return Arc::clone(death);
        }
        let frozen = Arc::new(captured(self));
        self.deaths.push((target, occurrence, Arc::clone(&frozen)));
        frozen
    }
}

/// Select only the observed source roster. Cache absence is unavailable, never an
/// invented solo group. Mutation authority is qualified separately at settlement.
pub fn participants(source: &PartySnapshot, principal: [u8; 16]) -> Option<Vec<[u8; 16]>> {
    if source.character != principal || !source.is_well_formed() {
        return None;
    }
    Some(if source.party_id.is_some() && source.shared_xp_enabled {
        source
            .members
            .iter()
            .map(|member| member.character)
            .collect()
    } else {
        vec![principal]
    })
}

/// Quest eligibility frozen by the existing admitted encounter owner, before its
/// entry publishes. Social-party membership does not choose encounter recipients.
#[derive(Debug, Clone)]
pub struct EncounterCredit {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease_generation: u64,
    pub observed_revision: u64,
    pub counters: Vec<&'static str>,
    pub source: PartySnapshot,
}

pub fn freeze_encounter_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    creature: &str,
    admitted: &[EncounterCredit],
    shares: &[crate::foundation::RewardDamageShare],
    hard_death: Option<crate::foundation::CreatureDeathOccurrenceKey>,
) -> Vec<super::quest_kills::Recipient> {
    let mut recipients = Vec::new();
    for participant in admitted {
        if states.is_dead(participant.actor)
            || !shares.iter().any(|share| {
                share.total > 0
                    && share.character.as_bytes() == &participant.character
                    && share.session == Some(participant.session)
                    && share.lease_generation == Some(participant.lease_generation)
            })
            || !runtime
                .bound_attacker_lease(participant.actor, participant.session)
                .is_ok_and(|lease| {
                    lease.character_id().as_bytes() == &participant.character
                        && lease.generation() == participant.lease_generation
                })
        {
            continue;
        }
        if let Some(death) = hard_death {
            use crate::durability::quest_state::{
                native_kills::{NativeDeathSource, NativeQuestDeath},
                source_deaths::SourceDeathContext,
            };
            let Ok(position) = runtime.read_actor_position(participant.actor) else {
                continue;
            };
            let at = position.position();
            use oteryn_gameplay_quests::quest::source_deaths;
            for transition in source_deaths::arbaziloth_hard_transitions().filter(|key| {
                !source_deaths::is_arbaziloth_hard_counter(key)
                    || *key == source_deaths::HARD_INCREMENT
            }) {
                recipients.push(super::quest_kills::Recipient {
                    actor: participant.actor,
                    session: participant.session,
                    character: participant.character,
                    lease_generation: participant.lease_generation,
                    death: NativeQuestDeath {
                        transition: transition.into(),
                        definition_hash: None,
                        creature: creature.into(),
                        observed_revision: participant.observed_revision,
                        source: NativeDeathSource::ArbazilothHard {
                            death,
                            source: SourceDeathContext {
                                scope: death.runtime_scope(),
                                scope_generation: death.scope_ownership_generation().get(),
                                character: participant.character,
                                session: participant.session,
                                lease_generation: participant.lease_generation,
                                position: [at.x, at.y, -i32::from(at.floor)],
                                dealt_damage: true,
                                protected_victory: None,
                                top_damage_character: None,
                            },
                        },
                    },
                });
            }
            continue;
        }
        // This is the participant's actual World-owned party snapshot. It neither
        // fabricates an encounter as a social party nor fans credit out to its members.
        let source = runtime
            .cached_world_party(participant.actor, participant.session)
            .ok()
            .flatten()
            .filter(|s| s.character == participant.character && s.is_well_formed())
            .unwrap_or(&participant.source);
        let source = Arc::new(source.clone());
        for counter in participant
            .counters
            .iter()
            .filter_map(|key| oteryn_gameplay_quests::quest::native_kills::counter(key))
            .filter(|c| c.creature == creature)
        {
            recipients.push(super::quest_kills::Recipient {
                actor: participant.actor,
                session: participant.session,
                character: participant.character,
                lease_generation: participant.lease_generation,
                death: crate::durability::quest_state::native_kills::NativeQuestDeath {
                    transition: counter.transition.into(),
                    definition_hash: None,
                    creature: creature.into(),
                    observed_revision: participant.observed_revision,
                    source: crate::durability::quest_state::native_kills::NativeDeathSource::Party(
                        Arc::clone(&source),
                    ),
                },
            });
        }
    }
    recipients
}

/// Capture present members of the admitted roster at the exact terminal death.
pub(super) fn freeze_reward_room_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    entry: &PendingKillSettlement,
    admitted: &[EncounterCredit],
) -> Vec<super::quest_kills::Recipient> {
    use crate::durability::quest_state::{
        native_kills::{NativeDeathSource, NativeQuestDeath},
        source_deaths::SourceDeathContext,
    };
    let death = entry.facts.death;
    let Ok(rules) = oteryn_gameplay_quests::quest::source_deaths::rules() else {
        return Vec::new();
    };
    let Some(rule) = rules.iter().find(|rule| {
        rule.reward_destination.is_some()
            && rule.matches_creature(&entry.creature)
            && rule.recipient(
                [
                    entry.facts.corpse.x,
                    entry.facts.corpse.y,
                    -i32::from(entry.facts.corpse.floor),
                ],
                false,
            )
    }) else {
        return Vec::new();
    };
    admitted
        .iter()
        .filter_map(|member| {
            let at = runtime.read_actor_position(member.actor).ok()?.position();
            let position = [at.x, at.y, -i32::from(at.floor)];
            let lease = runtime
                .bound_attacker_lease(member.actor, member.session)
                .ok()?;
            if !rule.recipient(position, false)
                || states.is_dead(member.actor)
                || lease.character_id().as_bytes() != &member.character
                || lease.generation() != member.lease_generation
            {
                return None;
            }
            Some(super::quest_kills::Recipient {
                actor: member.actor,
                session: member.session,
                character: member.character,
                lease_generation: member.lease_generation,
                death: NativeQuestDeath {
                    transition: rule.transition.clone(),
                    definition_hash: None,
                    creature: entry.creature.clone(),
                    observed_revision: member.observed_revision,
                    source: NativeDeathSource::Source(SourceDeathContext {
                        scope: death.runtime_scope(),
                        scope_generation: death.scope_ownership_generation().get(),
                        character: member.character,
                        session: member.session,
                        lease_generation: member.lease_generation,
                        position,
                        dealt_damage: false,
                        protected_victory: None,
                        top_damage_character: None,
                    }),
                },
            })
        })
        .collect()
}

/// The source credits the most-damage player's observed party within this attempt.
pub(super) fn freeze_opposed_forces_credit(
    runtime: &ChannelRuntimeV1,
    states: &super::actor_spell::ChannelSpellStates,
    room: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
    admitted: &[EncounterCredit],
    entry: &PendingKillSettlement,
) -> Vec<super::quest_kills::Recipient> {
    use crate::durability::quest_state::native_kills::{NativeDeathSource, NativeQuestDeath};
    let principal = entry.facts.principal;
    let Some(source) = entry
        .grizzly
        .as_ref()
        .and_then(|frozen| frozen.source.as_ref())
    else {
        return Vec::new();
    };
    let Some(members) = participants(source, *principal.character.as_bytes()) else {
        return Vec::new();
    };
    if !admitted.iter().any(|a| {
        a.actor == principal.actor
            && a.session == principal.session
            && a.lease_generation == principal.lease_generation
    }) || !runtime
        .read_actor_position(principal.actor)
        .is_ok_and(|at| super::quest_callbacks::room_contains(room, at.position()))
    {
        return Vec::new();
    }
    let source = Arc::new(source.clone());
    admitted
        .iter()
        .filter(|participant| {
            members.contains(&participant.character)
                && !states.is_dead(participant.actor)
                && runtime
                    .bound_attacker_lease(participant.actor, participant.session)
                    .is_ok_and(|lease| {
                        lease.generation() == participant.lease_generation
                            && lease.character_id().as_bytes() == &participant.character
                    })
                && runtime
                    .read_actor_position(participant.actor)
                    .is_ok_and(|at| super::quest_callbacks::room_contains(room, at.position()))
        })
        .flat_map(|participant| {
            let source = &source;
            participant.counters.iter().filter_map(move |key| {
                let counter = oteryn_gameplay_quests::quest::native_kills::counter(key)?;
                (counter.creature == entry.creature).then(|| super::quest_kills::Recipient {
                    actor: participant.actor,
                    session: participant.session,
                    character: participant.character,
                    lease_generation: participant.lease_generation,
                    death: NativeQuestDeath {
                        transition: (*key).into(),
                        definition_hash: None,
                        creature: entry.creature.clone(),
                        observed_revision: participant.observed_revision,
                        source: NativeDeathSource::Party(Arc::clone(source)),
                    },
                })
            })
        })
        .collect()
}

pub(super) fn capture_sequence_native_credit(
    entry: &mut PendingKillSettlement,
    recipients: Vec<super::quest_kills::Recipient>,
) {
    let frozen = Arc::make_mut(
        entry
            .grizzly
            .get_or_insert_with(|| Arc::new(FrozenGrizzlyDeath::default())),
    );
    frozen.sequence_terminal = true;
    frozen.native.extend(recipients);
}

pub fn replace_encounter_native_credit(
    entry: &mut PendingKillSettlement,
    recipients: Vec<super::quest_kills::Recipient>,
) {
    let frozen = entry
        .grizzly
        .get_or_insert_with(|| Arc::new(FrozenGrizzlyDeath::default()));
    Arc::make_mut(frozen).native = recipients;
}
