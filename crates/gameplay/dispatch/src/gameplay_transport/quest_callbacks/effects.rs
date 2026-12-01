use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::EntryFacts;

pub(super) use oteryn_gameplay_dispatch_questcb::effects::facing;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_projection(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
        after: &mut EntryFacts,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        oteryn_gameplay_dispatch_questcb::effects::prepare_quest_projection(
            map,
            callback,
            close,
            after,
            || self.owner_now().get(),
        )
    }

    pub(super) async fn step_dynamic_quest_portal(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        let Some(map) = self.bundle_map() else {
            return entered;
        };
        let Some(pos) = native(entered.position()) else {
            return entered;
        };
        let Some(to) = map
            .facts
            .quest_portal_destination(pos, self.owner_now().get())
        else {
            return entered;
        };
        let optional_pvp = self.special_movement_policy(permit, actor, session).await;
        let locks = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let runtime = self.runtime.lock().await;
                if let Ok(states) = self.states.spell_states.try_lock() {
                    break (runtime, states);
                }
                // Keep the established runtime -> spell-state lock order, but
                // wait for a busy state owner without holding the runtime.
                drop(runtime);
                drop(self.states.spell_states.lock().await);
            }
        })
        .await;
        let Ok((mut runtime, mut states)) = locks else {
            return entered;
        };
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.states.player_trades.physical(session, None)
        {
            return entered;
        }
        // The policy lookup awaited outside the owner. A lever/expiry may have
        // removed the pair while it was in flight; never teleport through that stale read.
        if map
            .facts
            .quest_portal_destination(pos, self.owner_now().get())
            != Some(to)
        {
            return entered;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::super::pvp_live::pz_blocked(&states, actor, session, self.owner_now());
        let Ok(proof) = crate::map::floor::prepare_quest_callback_teleport(
            &runtime,
            &self.movement_cells,
            actor,
            session,
            entered,
            local(Position {
                x: to.x,
                y: to.y,
                floor: to.floor,
            }),
            blocked,
            &closed,
        ) else {
            return entered;
        };
        let Ok(snapshot) = runtime.commit_source_step(proof) else {
            return entered;
        };
        if pos == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::SOURCE)
            && to == tile(oteryn_gameplay_quests::quest::dreamer_fire_bug::DESTINATION)
        {
            map.facts.emit_movement_effect(to, 11);
        }
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            self.owner_now().get(),
            Some(entered.position()),
            snapshot.position(),
            optional_pvp,
        );
        states.stage_underwater_step(
            &runtime,
            actor,
            session,
            self.owner_now().get(),
            underwater(map, entered.position()),
            underwater(map, snapshot.position()),
        );
        snapshot
    }
}
