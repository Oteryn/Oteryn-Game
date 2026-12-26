//! The hit of one creature on another. No player dealt it, so no player is credited.
use super::*;
use sha2::{Digest, Sha256};

impl ChannelRuntimeV1 {
    /// How many applied hits this living creature took since it came. Two reads tell how many
    /// hits lie between them.
    pub fn creature_damage_clock(&self, actor: ExactActorRef) -> Option<u64> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0).ok()?;
        match &self.carrier.slots[index] {
            Slot::CreatureOccupied { committed, .. } => Some(committed.next_ordinal),
            _ => None,
        }
    }

    /// Takes `damage` from `target` for `attacker`. The target keeps a bounded list of hits, and
    /// one creature may bite another for hours: these hits run on a clock of the target's own,
    /// so each makes room for the next. A call is one hit; the caller never repeats it.
    pub fn commit_creature_hit(
        &mut self,
        attacker: ExactActorRef,
        target: ExactActorRef,
        damage: i64,
        now_us: u64,
    ) -> Result<OwnerDamageResult, CarrierError> {
        self.carrier.validate_ref(&self.continuity, attacker.0)?;
        let key = self
            .creature_spell_target_atom(target)
            .map_err(|_| CarrierError::NotCreature)?;
        let owner = self.borrow_exact_actor_commit_at_us(now_us);
        if owner.carrier.linked_encounter_roster(target).is_some() {
            return Err(CarrierError::PositionContextMismatch);
        }
        let index = owner.carrier.validate_ref(owner.continuity, target.0)?;
        let Slot::CreatureOccupied { committed, .. } = &owner.carrier.slots[index] else {
            return Err(CarrierError::NotCreature);
        };
        let clock = committed.next_ordinal;
        let stream: [u8; 32] = Sha256::digest(b"oteryn:creature-hit:v1").into();
        let occurrence = format!("creature-hit:{clock}");
        let mut binding = occurrence.as_bytes().to_vec();
        binding.push(0);
        binding.extend_from_slice(&attacker.placement_identity());
        binding.extend_from_slice(&damage.to_be_bytes());
        let now_ms = now_us / 1_000;
        let (_, next, result) = owner.carrier.prepare_creature_damage_inner_bounded(
            owner.continuity,
            target.0,
            OwnerDamageCommand {
                target: key.as_bytes(),
                occurrence: occurrence.as_bytes(),
                binding: &binding,
                damage,
            },
            None,
            false,
            None,
            false,
            Some(now_ms),
            false,
        )?;
        let Some(mut next) = next else {
            return Ok(result);
        };
        let Slot::CreatureOccupied { committed, .. } = &mut next else {
            return Err(CarrierError::NotCreature);
        };
        committed
            .entries
            .last_mut()
            .ok_or(CarrierError::PlanConflict)?
            .reflection = Some((stream, clock));
        committed.reflection_marks.insert(stream, clock);
        if result.health_after == 0 {
            committed.stamp_prepared_lethal_owner_time(Some(now_ms));
        }
        let notice = owner
            .carrier
            .native_death_notice_for_slot(target, &next, Some(now_us))?;
        owner
            .carrier
            .reserve_native_death_capacity(notice.as_slice())?;
        owner.carrier.slots[index] = next;
        owner.carrier.install_native_death_events(notice);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn a_creature_bitten_for_long_stays_hurtable_and_credits_no_player() {
        let id = |tag| [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag];
        let world = WorldId::decode(&id(1)).expect("world");
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).expect("channel"),
            NodeId::decode(&id(3)).expect("node"),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            ChannelContentPin::test(world),
        )
        .expect("runtime");
        let mut creature = |x| {
            runtime
                .admit_monster_lab_creature(
                    MovementLocalPosition { x, y: 1, floor: 7 },
                    "creature-hit:creature",
                    100,
                )
                .expect("creature")
        };
        let (attacker, target) = (creature(1), creature(2));
        let hits =
            u64::try_from(COMBAT01_DAMAGE_RECEIPTS_PER_CREATURE_GENERATION_MAX * 3).expect("hits");
        for hit in 1..=hits {
            let result = runtime
                .commit_creature_hit(attacker, target, 1, hit * 2_000_000)
                .expect("hit");
            assert!(result.applied);
            assert_eq!(runtime.live_creature_health(target), Some(100 - hit));
        }
        let last = runtime
            .commit_creature_hit(attacker, target, 1_000, 200_000_000)
            .expect("lethal hit");
        assert_eq!(last.health_after, 0);
        assert!(
            runtime
                .borrow_combat_death()
                .top_damage_contributor(target)
                .expect("dead creature")
                .present()
                .is_none()
        );
        assert!(
            runtime
                .commit_creature_hit(attacker, target, 1, 202_000_000)
                .is_err()
        );
    }
}
