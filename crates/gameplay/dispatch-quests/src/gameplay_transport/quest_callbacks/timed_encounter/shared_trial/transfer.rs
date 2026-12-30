//! A timed exit uses the same map binding, character fence and quest transaction
//! as walking through it. Never move the actor onto an intermediate exit tile.
use super::*;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::map::view::placement_key;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Trigger};

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub(crate) fn timed_exit_source(
        &self,
        callback: &Callback,
        player: Player,
        expected: MovementPositionSnapshot,
    ) -> Option<Position> {
        let SharedTrial::Exit { group } = callback.effects.shared_trial.as_ref()? else {
            return None;
        };
        let registry = self.states.quest_callbacks.shared_trials.lock().ok()?;
        let run = registry.groups.get(group)?.run.as_ref()?;
        (run.trial.auto_exit_ms.is_some()
            && run.exit_ready(player, expected.position(), self.owner_now().get()))
        .then_some(callback.selector.position)?
    }

    pub(crate) async fn transfer_winners(&self, permit: &SpellLanePermit) {
        let Some(map) = self.bundle_map() else { return };
        let ready = {
            let mut runtime = self.runtime.lock().await;
            if runtime.owner_fence().is_err() {
                return;
            }
            let Ok(mut registry) = self.states.quest_callbacks.shared_trials.lock() else {
                return;
            };
            let owner = Owner::current(&runtime, map);
            registry.rebind(&mut runtime, owner);
            let now = self.owner_now().get();
            let mut ready = Vec::new();
            for (group, state) in &mut registry.groups {
                let Some(run) = &mut state.run else { continue };
                if !run.victory
                    || run.trial.auto_exit_ms.is_none()
                    || now < run.poll_at
                    || now >= run.due
                {
                    continue;
                }
                run.poll_at = u64::MAX;
                for &player in &run.participants {
                    let Ok(expected) = runtime.read_actor_position(player.0) else {
                        continue;
                    };
                    if run.exit_ready(player, expected.position(), now)
                        && runtime.bound_attacker_lease(player.0, player.1).is_ok()
                    {
                        ready.push((group.clone(), player, expected));
                        run.poll_at = now.saturating_add(RETRY_US);
                    }
                }
            }
            ready
        };
        for (group, (actor, session), expected) in ready {
            let Some(exit) = self.host.callback_content().iter().find(|callback|
                matches!(&callback.effects.shared_trial,Some(SharedTrial::Exit{group:owner}) if *owner==group)) else {continue};
            let Some(at) = exit.selector.position.map(tile) else {
                continue;
            };
            let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
                continue;
            };
            let Some(key) = (0..base.depths().iter().filter(|d| **d == 0).count())
                .filter_map(|i| placement_key(at, u8::try_from(i).ok()?))
                .find(|&key| matches(map, exit, key))
            else {
                continue;
            };
            Box::pin(self.step_quest_trigger(
                permit,
                actor,
                session,
                expected,
                expected,
                Trigger::StepIn,
                Some((exit, key)),
                false,
            ))
            .await;
        }
    }
}
