//! A settled Timira encounter leaves her peaceful native NPC in the arena.
use crate::combat::CapturedRewardPrincipal;
use crate::foundation::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing,
    MovementLocalPosition, NpcPlacement, NpcPlacementError, RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;

pub(super) const FIGHT: &str = "oteryn:quest-callback/authored-within-the-tides/timira-fight";

#[derive(Debug)]
pub(in crate::gameplay_transport) struct Ending {
    scope: (RuntimeScopeRefV1, ScopeOwnershipGeneration),
    boss: ExactActorRef,
    party: Vec<(ExactActorRef, GameSessionId)>,
    finale: Option<Finale>,
}

#[derive(Debug)]
struct Finale {
    until: u64,
    position: MovementLocalPosition,
    npc: Option<ExactActorRef>,
}

impl Ending {
    pub(super) fn arm(
        runtime: &ChannelRuntimeV1,
        actors: &[ExactActorRef],
        party: &[(ExactActorRef, GameSessionId)],
    ) -> Result<Self, CarrierError> {
        let [boss] = *actors else {
            return Err(CarrierError::PlanConflict);
        };
        if !runtime.matches_live_creature_identity(boss, TIMIRA_VICTORY.boss.as_bytes()) {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        Ok(Self {
            scope: runtime.encounter_owner_scope(),
            boss,
            party: party.to_vec(),
            finale: None,
        })
    }

    pub(super) fn holds_room(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.scope == runtime.encounter_owner_scope() && self.finale.is_some()
    }

    fn expire(&mut self, runtime: &mut ChannelRuntimeV1, now: u64) -> bool {
        let Some(finale) = self.finale.as_mut() else {
            return !runtime.contains_live_creature(self.boss);
        };
        if finale.until <= now {
            return finale
                .npc
                .is_none_or(|actor| runtime.remove_dynamic_npc_actor(actor).is_ok());
        }
        if finale.npc.is_none() {
            let at = finale.position;
            let (Ok(x), Ok(y), Some(floor)) = (
                u16::try_from(at.x),
                u16::try_from(at.y),
                i8::try_from(at.floor).ok().and_then(i8::checked_neg),
            ) else {
                return true;
            };
            let placement = NpcPlacement {
                x,
                y,
                floor,
                direction: MovementFacing::South,
            };
            let mut npc = runtime.place_dynamic_npc(TIMIRA_VICTORY.peaceful, placement);
            // When the roster is full, Timira can reuse her own slot after
            // the combat owner has settled the corpse and released its pin.
            if matches!(
                npc,
                Err(NpcPlacementError::Carrier(CarrierError::CapacityExceeded))
            ) && runtime.retains_corpse_projection(self.boss)
                && !runtime.corpse_projection_pinned(self.boss)
                && runtime.remove_encounter_actor(self.boss).is_ok()
            {
                npc = runtime.place_dynamic_npc(TIMIRA_VICTORY.peaceful, placement);
            }
            finale.npc = npc.ok();
        }
        false
    }
}

pub(in crate::gameplay_transport) fn note_death(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    lethal: CapturedRewardPrincipal,
    now: u64,
) {
    let Ok(mut ending) = states.timira_ending.lock() else {
        return;
    };
    let Some(ending) = ending.as_mut() else {
        return;
    };
    if ending.scope != runtime.encounter_owner_scope()
        || ending.boss != target
        || ending.finale.is_some()
        || !ending.party.contains(&(lethal.actor, lethal.session))
        || !runtime
            .bound_attacker_lease(lethal.actor, lethal.session)
            .is_ok_and(|lease| lease.generation() == lethal.lease_generation)
        || runtime
            .borrow_combat_death()
            .committed_lethal_receipt(target)
            .is_err()
    {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot_including_dead(target) else {
        return;
    };
    let Some(until) = now.checked_add(TIMIRA_VICTORY.leave_us) else {
        return;
    };
    ending.finale = Some(Finale {
        until,
        position: snapshot.position,
        npc: None,
    });
    // Transform at the lethal receipt while the actor still owns the death tile.
    // Owner ticks retry a blocked placement and own the one-minute departure.
    ending.expire(runtime, now);
    states.owner_wake.notify_one();
}

pub(super) fn tick(
    states: &ChannelSpellStates,
    runtime: &mut ChannelRuntimeV1,
    now: u64,
) -> Option<(ExactActorRef, u64)> {
    let Ok(mut ending) = states.timira_ending.lock() else {
        return None;
    };
    let visit = ending.as_mut()?;
    let scope = runtime.encounter_owner_scope();
    if visit.scope.0 != scope.0 {
        return None;
    }
    if visit.scope != scope {
        *ending = None;
        return None;
    }
    let leave_at = visit
        .finale
        .as_ref()
        .map(|finale| (visit.boss, finale.until));
    if visit.expire(runtime, now) {
        *ending = None;
    }
    leave_at
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TimiraVictory<'a> {
    boss: &'a str,
    peaceful: &'a str,
    leave_us: u64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TIMIRA_VICTORY: std::sync::LazyLock<TimiraVictory<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/timira-victory.json"
        ))
        .expect("invalid timira-victory content")
    });

#[test]
fn loads_timira_victory() {
    assert!(TIMIRA_VICTORY.leave_us > 0);
}
