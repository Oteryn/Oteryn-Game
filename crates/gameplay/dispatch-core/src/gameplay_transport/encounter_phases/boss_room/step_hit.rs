//! Only a temporary, fight-owned transformation can damage an entering player.
use super::*;

impl RoomFight {
    pub(in crate::gameplay_transport::encounter_phases) fn step_hit(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        at: crate::foundation::MovementPositionSnapshot,
        now_ms: u64,
    ) {
        let revision = at.last_translation_revision();
        if self.won
            || !self.is_current(runtime)
            || !self.takes((actor, session))
            || runtime.player_control_facts(actor, session).is_err()
            || self
                .last_step_hit
                .get(&session)
                .is_some_and(|old| *old >= revision)
        {
            return;
        }
        let Some(tile) = tile_of(at.position()) else {
            return;
        };
        let Some((kind, amount)) = self.timed.iter().find_map(|swap| {
            (swap.at == tile
                && swap.until_us > now_ms.saturating_mul(1000)
                && self
                    .swapped
                    .iter()
                    .any(|&(spot, _, item)| spot == tile && item == swap.item))
            .then_some(swap.step_hit)
            .flatten()
        }) else {
            return;
        };
        self.last_step_hit.insert(session, revision);
        self.hits.push(Hit {
            actor,
            session,
            amount,
            kind,
            occurrence: format!("boss-step:{now_ms}:{revision}"),
        });
    }
}
