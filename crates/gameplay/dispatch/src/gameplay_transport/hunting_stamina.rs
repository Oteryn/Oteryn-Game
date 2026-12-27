//! Session-local stamina, saved by the existing actor checkpoint/logout/death path.
#[cfg(test)]
#[allow(unused_imports)]
use super::actor_spell::ChannelSpellStates;
use super::{AdmissionRetryBudget, ComposedFreshAdmission, actor_spell::TrainingSave};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_build::BuildOccurrence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::{ExactActorRef, GameSessionId};

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::hunting_stamina::STAMINA_READBACK_PAUSE;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn flush_stamina_for_extension(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
    ) -> bool {
        if self.owes_training(session) {
            return false;
        }
        if !self
            .states
            .spell_states
            .lock()
            .await
            .stamina_to_flush(actor, session)
        {
            return true;
        }
        let budget = AdmissionRetryBudget::for_command(self.root);
        if !self
            .flush_prey_under_lane_with_budget(session, permit, &budget)
            .await
        {
            return false;
        }
        for resting in [true, false] {
            for _ in 0..2 {
                let result = if resting {
                    self.save_resting_stamina_after_prey(actor, session, &budget)
                        .await
                } else {
                    self.save_hunting_stamina_after_prey(actor, session, &budget)
                        .await
                };
                match result {
                    TrainingSave::Saved => {}
                    TrainingSave::NotApplicable => break,
                    TrainingSave::FencedOut | TrainingSave::Unknown => return false,
                }
            }
        }
        true
    }

    pub(super) async fn save_resting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        if !self.settle_pending_stamina_extension(actor, session).await
            || !self.flush_prey_with_budget(session, budget).await
        {
            return TrainingSave::Unknown;
        }
        self.save_resting_stamina_after_prey(actor, session, budget)
            .await
    }

    #[cfg(test)]
    pub(super) async fn save_hunting_stamina(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> TrainingSave {
        let budget = AdmissionRetryBudget::for_command(self.root);
        self.save_hunting_stamina_with_budget(actor, session, &budget)
            .await
    }

    pub(super) async fn save_hunting_stamina_with_budget(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
    ) -> TrainingSave {
        if !self.settle_pending_stamina_extension(actor, session).await
            || !self.flush_prey_with_budget(session, budget).await
        {
            return TrainingSave::Unknown;
        }
        self.save_hunting_stamina_after_prey(actor, session, budget)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::gameplay_transport::actor_spell::tests as fixture;

    #[test]
    #[allow(clippy::expect_used)]
    fn house_handoff_keeps_stamina_minutes_and_the_same_hunting_clock() {
        let (runtime, actor, source) = fixture::runtime_with_player(144);
        let destination =
            GameSessionId::decode(&[0, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 198])
                .expect("destination");
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                source,
                fixture::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(8_000_000),
            )
            .expect("player");
        states.load_stamina_at(&runtime, actor, source, 100, 8_000_000);
        let instants = [8_000_000, 60_000_000, 68_000_000, 128_000_000];
        let before = instants.map(|at| states.stamina_after_experience(actor, source, at));
        assert!(states.house_stamina_transfer_ready(actor, source, destination));
        states.move_house_stamina(actor, source, destination);
        assert_eq!(states.live_stamina(actor, source), None);
        assert_eq!(states.live_stamina(actor, destination), Some(100));
        assert_eq!(
            instants.map(|at| states.stamina_after_experience(actor, destination, at)),
            before
        );
        assert!(states.gain_resting_stamina(actor, destination));
        assert!(
            !states.house_stamina_transfer_ready(actor, destination, source),
            "uncheckpointed source gains cannot be stranded in a House"
        );
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn hunting_stamina_reconnect_preserves_spending_and_pvp_damage_is_not_hunting() {
        let (mut runtime, actor, session) = fixture::runtime_with_player(145);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                fixture::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("player");
        states.load_stamina(&runtime, actor, session, 841);
        states.hunting_experience(&runtime, actor, session, 1_000_000);
        states.load_stamina(&runtime, actor, session, 841);
        assert_eq!(states.live_stamina(actor, session), Some(840));
        // This adapter also serves PvP swings; only its monster caller records activity.
        let mut attack = super::super::attack::ChannelAttackStates::default();
        let mut trained = Vec::new();
        let mut vitals = super::super::attack::player_block::PlayerBiteVitals {
            quest_sessions: None,
            charm: None,
            conditions: None,
            states: &mut states,
            attack: &mut attack,
            formula: None,
            trained: &mut trained,
        };
        for now in [90_000_000, 120_000_000, 150_000_000] {
            assert_eq!(
                vitals
                    .apply_creature_damage(
                        &mut runtime,
                        actor,
                        session,
                        1,
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now)
                    )
                    .expect("damage")
                    .damage
                    .applied,
                1
            );
        }
        assert_eq!(states.live_stamina(actor, session), Some(840));
    }
    #[test]
    #[allow(clippy::expect_used)] // Content and actor setup must succeed in this unit fixture.
    fn hunting_stamina_no_kill_in_protection_zone_never_drains() {
        use crate::foundation::{ChannelContentPin, NodeId};
        use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
        use oteryn_simulation_determinism::SemanticTimeMicros;
        let (template, _, session) = fixture::runtime_with_player(147);
        let world = template.binding().world_id();
        let channel = template.binding().channel_id();
        let room = crate::content::qualify_native_entry_room(world).expect("room");
        let (bytes, pins) = teleport_bundle();
        let map = crate::map::boot::boot(
            &bytes,
            &floor_pins(pins),
            world,
            channel.expect("W02: pinned Channel fixture"),
            floor_items,
        )
        .expect("map");
        let cells = map.movement_cells(room.movement_cells()).expect("cells");
        let mut node = [147; 16];
        node[6] = 0x70;
        node[8] = 0x80;
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (5, 1, 8),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            channel.expect("W02: pinned Channel fixture"),
            NodeId::decode(&node).expect("node"),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .expect("runtime");
        let reservation = runtime.reserve_fresh_session(session).expect("reservation");
        let actor = runtime.commit_fresh_session(reservation).expect("actor");
        runtime
            .initialize_first_entry_position(actor)
            .expect("position");
        assert_eq!(
            super::super::actor_spell::qualified_protection_zone(&mut runtime, &cells, actor),
            Some(true)
        );
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                fixture::FACTS,
                (0, 0),
                SemanticTimeMicros::from_micros(0),
            )
            .expect("state");
        states.load_stamina(&runtime, actor, session, 2520);
        for second in [1, 30, 61, 122, 3600] {
            states.tick_in_environment(
                &mut runtime,
                &cells,
                actor,
                session,
                SemanticTimeMicros::from_micros(second * 1_000_000),
            );
            assert_eq!(states.live_stamina(actor, session), Some(2520));
            assert!(!states.stamina_to_flush(actor, session));
        }
        // Monster damage activity must not consume stamina either.
        for second in [3601, 3631, 3661] {
            // PREY-DIFF (2026-11-01): combat facts have a race-specific Prey owner.
            states.prey_activity(&runtime, actor, session, super::super::prey::PreyActivity {
                creature: "oteryn:creature.rat",
                kind: oteryn_gameplay_progression::prey::difficulty::PreyActivityKind::ReceivedDamage,
                now: second * 1_000_000,
            });
            assert_eq!(states.live_stamina(actor, session), Some(2520));
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn retained_resting_gain_does_not_hide_a_later_hunting_debit() {
        let (runtime, actor, session) = fixture::runtime_with_player(146);
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                fixture::FACTS,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("player");
        states.load_stamina(&runtime, actor, session, 100);
        assert!(states.gain_resting_stamina(actor, session));
        let state = states
            .hunting_stamina
            .iter_mut()
            .find(|state| state.actor == actor && state.session == session)
            .expect("stamina");
        let gain =
            BuildOccurrence::from_bytes([1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
                .expect("occurrence");
        state.pending_gain = Some((gain, 100, 101));
        // One later hunting minute cancels the live delta but not the retained gain receipt.
        state.minutes = 100;
        assert_eq!(state.pending_gain, Some((gain, 100, 101)));
        assert!(state.pending_debit.is_none());
        assert!(states.stamina_to_flush(actor, session));
    }
}
