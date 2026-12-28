//! Core part of `gameplay_transport::pvp_live::locks`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

pub fn lock_mut(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> &mut oteryn_gameplay_combat_rules::pvp::CombatLock {
    let index = match states
        .pvp_locks
        .iter()
        .position(|(a, s, _)| *a == actor && *s == session)
    {
        Some(i) => i,
        None => {
            states.pvp_locks.push((actor, session, Default::default()));
            states.pvp_locks.len() - 1
        }
    };
    &mut states.pvp_locks[index].2
}

pub fn record_hit(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
    aggression: bool,
) {
    let lock = lock_mut(states, actor, session);
    lock.on_pvp_hit(now);
    if aggression {
        lock.on_aggression(now);
    }
    // The caller has committed the hit under the same owner guards. A spell
    // reservation can still be held during installation of the lock successor.
    if let Some(until) = lock.battle_sign_until()
        && let Some((_, _, player)) = states
            .actors
            .iter_mut()
            .find(|(a, s, _)| *a == actor && *s == session)
    {
        player.record_wheel_gift_battle(now.get(), until.get());
    }
}

pub fn logout_deadline(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<oteryn_simulation_determinism::SemanticTimeMicros> {
    if states.is_dead(actor) {
        return None;
    }
    states
        .pvp_locks
        .iter()
        .find(|(a, s, _)| *a == actor && *s == session)?
        .2
        .logout_deadline()
}

pub fn publish_imbuement_fight(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) {
    let until = logout_deadline(states, actor, session);
    if let Some((_, _, state)) = states
        .actors
        .iter()
        .find(|(a, s, _)| *a == actor && *s == session)
    {
        state.record_timed_equipment_pvp_fight(now.get(), until.map_or(0, |until| until.get()));
    }
}

pub fn logout_blocked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> bool {
    !states.is_dead(actor)
        && states
            .pvp_locks
            .iter()
            .any(|(a, s, l)| *a == actor && *s == session && l.blocks_logout(now, None))
}

pub fn pz_blocked(
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> bool {
    states
        .pvp_locks
        .iter()
        .any(|(a, s, l)| *a == actor && *s == session && l.blocks_pz_entry(now))
}

pub struct PvpBlocker<'a> {
    pub inner: &'a dyn crate::map::floor::CellBlocker,
    pub cells: &'a crate::content::NativeEntryMovementCells,
    pub blocked: bool,
}

impl crate::map::floor::CellBlocker for PvpBlocker<'_> {
    fn permits_house_door(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.permits_house_door(cell)
    }

    fn releases_static_blocker(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.releases_static_blocker(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.inner.admits_door_entry(requirement)
    }

    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.blocks(cell)
            || (self.blocked
                && self
                    .cells
                    .spell_tiles()
                    .lookup(self.cells.scope(), cell)
                    .map_or(true, |t| t.flags().protection_zone))
    }
}
