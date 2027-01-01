//! Allocate quest metadata before damage; retain its first exact committed hit without allocation.
use super::native_hits::NativeQuestHit;
use crate::foundation::{CharacterLease, CommandRef, ExactActorRef};
use oteryn_gameplay_entities::runtime_actor_carrier::{CommittedNativeHit, RaidSpawnIdentity};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    authored_bindings::hits::{self, HitSource},
};
use std::collections::BTreeMap;

/// One checked direct damage effect in the owner turn.
#[derive(Clone, Copy, Debug)]
pub struct NativeHitTarget {
    pub actor: ExactActorRef,
    pub sub_ordinal: u16,
    pub raid: Option<RaidSpawnIdentity>,
}

pub struct QuestHitAdmission<'a> {
    pub catalogue: &'a QuestStateCatalogue,
    pub transition: &'a str,
    pub tracks: &'a BTreeMap<String, i64>,
    pub observed_revision: u64,
    pub attacker: ExactActorRef,
    pub lease: CharacterLease,
    pub command: CommandRef,
}

#[derive(Debug)]
struct PreparedFields {
    attacker: ExactActorRef,
    lease: CharacterLease,
    command: CommandRef,
    targets: Vec<NativeHitTarget>,
    identity: super::native_hits::CapturedQuestHitSource,
}

/// One preallocated capture slot. Keep it queued until durable settlement succeeds;
/// retries borrow the retained hit rather than replacing its original mission snapshot.
#[derive(Debug)]
pub struct PreparedQuestHit {
    armed: Option<PreparedFields>,
    pending: Option<NativeQuestHit>,
}
impl PreparedQuestHit {
    pub fn prepare(input: QuestHitAdmission<'_>, targets: Vec<NativeHitTarget>) -> Option<Self> {
        let (quest, objective) = hits::objective_for(input.catalogue, input.transition)?;
        if input.observed_revision == 0
            || !objective.active(input.catalogue, input.tracks)
            || targets.is_empty()
            || targets.iter().any(|target| {
                input.attacker == target.actor
                    || input.attacker.runtime_scope() != target.actor.runtime_scope()
                    || input.attacker.scope_generation() != target.actor.scope_generation()
                    || objective.source.raid_key().is_some() != target.raid.is_some()
            })
        {
            return None;
        }
        let (item, spell) = match &objective.source {
            HitSource::Weapon { item } => (item.clone(), None),
            HitSource::Rune { item, spell } => (item.clone(), Some(spell.clone())),
            HitSource::Raid { .. } => (String::new(), None),
        };
        Some(Self {
            armed: Some(PreparedFields {
                attacker: input.attacker,
                lease: input.lease,
                command: input.command,
                targets,
                identity: super::native_hits::CapturedQuestHitSource {
                    transition: objective.key.clone(),
                    creature: objective.creature.clone(),
                    item,
                    spell,
                    observed_revision: input.observed_revision,
                    definition_hash: input.catalogue.definition_hash(quest)?,
                },
            }),
            pending: None,
        })
    }

    /// Called in the native commit turn. Wrong actors, leases, commands or actual sources leave
    /// the slot armed; a second hit never overwrites the first captured occurrence.
    pub fn capture(
        &mut self,
        witness: CommittedNativeHit,
        creature: &str,
        item: &str,
        spell: Option<&str>,
    ) -> bool {
        let Some(fields) = self.armed.as_ref() else {
            return false;
        };
        let (character, generation, session, sequence, sub_ordinal) = witness.origin();
        if witness.attacker() != fields.attacker
            || character != fields.lease.character_id()
            || generation != fields.lease.generation()
            || session != fields.command.game_session_id()
            || sequence != fields.command.command_id().get()
            || creature != fields.identity.creature
        {
            return false;
        }
        let Some(target) = fields.targets.iter().find(|target| {
            target.actor == witness.target()
                && target.sub_ordinal == sub_ordinal
                && match target.raid {
                    Some(identity) => witness.raid_subject() == Some(identity),
                    None => {
                        item == fields.identity.item && spell == fields.identity.spell.as_deref()
                    }
                }
        }) else {
            return false;
        };
        let raid = target.raid;
        let Some(fields) = self.armed.take() else {
            return false;
        };
        self.pending = Some(NativeQuestHit::from_committed(
            fields.identity,
            raid,
            witness,
        ));
        true
    }
    pub fn pending(&self) -> Option<&NativeQuestHit> {
        self.pending.as_ref()
    }
}
