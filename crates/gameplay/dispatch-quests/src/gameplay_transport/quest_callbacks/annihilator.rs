//! Native Annihilator stations and the Global forced exit of the admitted run.

use crate::durability::DurabilityError;
use crate::durability::reward_claim_mint::RewardClaimMintError;
use crate::foundation::{
    ChannelRuntimeV1, CharacterLease, ExactActorRef, GameSessionId, MovementPositionSnapshot,
    RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::underwater_drown::underwater;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::annihilator::{
    ANNIHILATOR_EXIT, reward_room,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, tile};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_protocol_oteryn::world_object::UseDisposition;

pub fn owns(callback: &Callback) -> bool {
    callback.key == ANNIHILATOR_EXIT.entry
}

pub fn lever_spent(
    map: &BundleMap,
    callback: &Callback,
    source: &oteryn_gameplay_dispatch_core::gameplay_transport::world_map::MapObjectTarget<()>,
) -> bool {
    use crate::map::view::MapEntryKey;
    use crate::map::view::compose_tile;
    let Some([_, spent]) = callback.lever else {
        return false;
    };
    compose_tile(&map.overlay, &map.facts, source.pos)
        .ok()
        .flatten()
        .is_some_and(|tile| {
            tile.entries.iter().any(|entry| {
                entry.source.key() == MapEntryKey::Base(source.placement_key)
                    && entry.facts.appearance_id == spent
            })
        })
}

#[derive(PartialEq, Eq)]
pub struct Station {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub position: MovementPositionSnapshot,
    pub lease: CharacterLease,
}

pub struct StationAdmission {
    pub scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    pub roster: [Station; 4],
}

impl StationAdmission {
    pub fn capture(runtime: &ChannelRuntimeV1, callback: &Callback) -> Option<Self> {
        Self::capture_checked(runtime, callback, |_| true)
    }

    fn capture_checked(
        runtime: &ChannelRuntimeV1,
        callback: &Callback,
        mut eligible: impl FnMut(Option<(ExactActorRef, GameSessionId)>) -> bool,
    ) -> Option<Self> {
        runtime.owner_fence().ok()?;
        let encounter = callback.effects.encounter.as_ref()?;
        let census = runtime.positioned_melee_census().ok()?;
        let mut stations = Vec::new();
        for member in &encounter.players {
            let mut candidates = census
                .iter()
                .filter(|(_, at, _)| at.position() == local(member.from));
            let Some(&(actor, position, Some(session))) = candidates.next() else {
                eligible(None);
                return None;
            };
            if candidates.next().is_some()
                || !runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
            {
                return None;
            }
            if !eligible(Some((actor, session))) {
                return None;
            }
            stations.push(Station {
                actor,
                session,
                position,
                lease: runtime.bound_attacker_lease(actor, session).ok()?,
            });
        }
        Some(Self {
            scope: runtime.encounter_owner_scope(),
            roster: stations.try_into().ok()?,
        })
    }

    pub fn still_current(&self, runtime: &ChannelRuntimeV1, callback: &Callback) -> bool {
        Self::capture(runtime, callback)
            .is_some_and(|current| self.scope == current.scope && self.roster == current.roster)
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn observe_annihilator_stations(
        &self,
        callback: &Callback,
        initiator: (ExactActorRef, GameSessionId),
    ) -> Result<StationAdmission, UseDisposition> {
        let admission = {
            let (runtime, states) =
                oteryn_gameplay_dispatch_core::gameplay_transport::lock_runtime_and_spell_states(
                    &self.runtime,
                    &self.states.spell_states,
                )
                .await;
            let encounter = callback
                .effects
                .encounter
                .as_ref()
                .ok_or(UseDisposition::Rejected)?;
            StationAdmission::capture_checked(&runtime, callback, |occupant| {
                let Some((actor, session)) = occupant else {
                    self.states
                        .chat
                        .push_quest_feedback(initiator.1, ANNIHILATOR_EXIT.incomplete);
                    return false;
                };
                if states
                    .get(&runtime, actor, session)
                    .is_some_and(|state| state.character_facts().level < encounter.minimum_level)
                {
                    let message = ANNIHILATOR_EXIT
                        .underlevel
                        .replace("{level}", &encounter.minimum_level.to_string());
                    self.states.chat.push_quest_feedback(initiator.1, &message);
                    return false;
                }
                true
            })
            .ok_or(UseDisposition::Rejected)?
        };
        if !admission
            .roster
            .iter()
            .any(|station| (station.actor, station.session) == initiator)
        {
            return Err(UseDisposition::Rejected);
        }
        // The caller holds the spell lane, which also serializes native chest USE.
        // Durable reads run outside the runtime and spell-state guards.
        let budget = AdmissionRetryBudget::for_foreground_command(self.root)
            .map_err(|_| UseDisposition::Rejected)?;
        for station in &admission.roster {
            if !self
                .host
                .session_premium_gate(station.session)
                .await
                .premium_current()
            {
                return Err(UseDisposition::PremiumRequired);
            }
            let fence = budget
                .retry_command_guard(async || {
                    self.current_quest_fence_durable(station.session).await
                })
                .await
                .map_err(|_| UseDisposition::Rejected)?
                .ok_or(UseDisposition::Rejected)?;
            if fence.character_id.as_bytes() != station.lease.character_id().as_bytes()
                || fence.character_lease_generation != station.lease.generation()
                || (fence.runtime_scope, fence.scope_ownership_generation) != admission.scope
            {
                return Err(UseDisposition::Rejected);
            }
            let claimed = budget
                .retry_command_guard(async || {
                    self.root
                        .reward_claim_is_claimed(
                            self.character,
                            self.holder,
                            fence.item_fence(),
                            ANNIHILATOR_EXIT.claim.to_owned(),
                        )
                        .await
                        .map_err(|error| match error {
                            RewardClaimMintError::Unavailable(error) => error,
                            _ => DurabilityError::CommitRejected,
                        })
                })
                .await
                .map_err(|_| UseDisposition::Rejected)?;
            if claimed {
                return Err(UseDisposition::NotPossible);
            }
        }
        Ok(admission)
    }

    pub fn transfer_annihilator_group(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        map: &BundleMap,
        run: &oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::TimedEncounter,
        now: u64,
    ) -> bool {
        let Some(encounter) = run.encounter() else {
            return true;
        };
        let Ok(census) = runtime.positioned_melee_census() else {
            return false;
        };
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut proofs = Vec::new();
        let mut participants = Vec::new();
        for (actor, expected, session) in census {
            let Some(session) = session else { continue };
            if !run.group_contains(actor, session)
                || !oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::encounter::room_contains(encounter, expected.position())
                || states.is_dead(actor)
            {
                continue;
            }
            let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
                runtime,
                &self.movement_cells,
                actor,
                session,
                expected,
                local(reward_room()),
                &closed,
            ) else {
                return false;
            };
            proofs.push(proof);
            participants.push((actor, session, expected.position()));
        }
        if proofs.is_empty() {
            return true;
        }
        let Ok(snapshots) = runtime.commit_quest_relocation(proofs, || true) else {
            return false;
        };
        for ((actor, session, before), after) in participants.into_iter().zip(snapshots) {
            states.stage_special_movement_step(
                runtime,
                map,
                actor,
                session,
                now,
                Some(before),
                after.position(),
                None,
            );
            states.stage_underwater_step(
                runtime,
                actor,
                session,
                now,
                underwater(map, before),
                underwater(map, after.position()),
            );
            map.facts
                .emit_movement_effect(tile(reward_room()), ANNIHILATOR_EXIT.effect);
        }
        true
    }
}
