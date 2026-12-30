//! Forced births at a death tile inherit the dead creature's intrinsic relation.
use super::*;

impl ChannelRuntimeV1 {
    pub fn split_dead_creature(
        &mut self,
        dead: ExactActorRef,
        key: &str,
        count: usize,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.owner_fence()?;
        let at = self.read_movement_actor_position(dead)?.position();
        let snapshot = self.companion_snapshot_including_dead(dead)?;
        if snapshot.health != 0
            || snapshot.state.policy.definition_key != key
            || !(1..=8).contains(&count)
        {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        let wave = vec![(key, snapshot.maximum_health, at); count];
        let Some(link) = self.carrier.native_summons.child(dead).cloned() else {
            return self.commit_quest_creature_spawn(&wave);
        };
        // Keep the original link until the death FIFO settles its receipt. The
        // carrier's bounded parent cascade must cover every outstanding link.
        if !self.contains_live_creature(link.parent)
            || self.carrier.native_summons.children(link.parent).count() + count > 16
        {
            return Err(CarrierError::CapacityExceeded);
        }
        let before = self.carrier.clone();
        let born = self.commit_quest_creature_spawn(&wave)?;
        for &child in &born {
            let result = self
                .carrier
                .native_summons
                .insert(native_summon::NativeSummonLink {
                    child,
                    death: None,
                    ..link.clone()
                })
                .and_then(|()| {
                    self.carrier
                        .inherit_soulpit_summon(&self.continuity, link.parent, child)
                });
            if let Err(error) = result {
                self.carrier = before;
                return Err(error);
            }
        }
        Ok(born)
    }
}
