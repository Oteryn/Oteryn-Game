//! Crystal201189f data-global/scripts/systems/hazard_primal.lua:23-81:
//! physical, timestamped Primal pods.
use super::ComposedFreshAdmission;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::primal_pods::Impact;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::primal_pods::{
    ImpactResult, damage, damage_window, hit,
};

/// Called only after the actual paced STEP committed under its runtime/HP owners.
pub(super) fn step(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut super::actor_spell::ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_pods::step(
        &owner.quests(),
        runtime,
        states,
        actor,
        session,
        now_ms,
    );
}

pub(super) fn tick(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    now_ms: u64,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::primal_pods::tick(
        &owner.quests(),
        runtime,
        now_ms,
    );
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn source_pod_damage_keeps_both_ceiling_operations() {
        assert_eq!(damage(101, 1), Some(507));
        assert_eq!(damage(201, 12), Some(513));
        assert_eq!(damage(1, 0), Some(501));
    }
    #[test]
    fn source_pod_damage_window_is_inclusive_then_exclusive() {
        assert_eq!(damage_window(100, 2099), Some(false));
        assert_eq!(damage_window(100, 2100), Some(true));
        assert_eq!(damage_window(100, 4099), Some(true));
        assert_eq!(damage_window(100, 4100), Some(false));
        assert_eq!(damage_window(100, 99), None);
    }
    #[test]
    fn pod_lifedrain_uses_native_hp_death_and_exact_character_lease() -> Result<(), String> {
        use crate::content::channel_content_pin::ChannelContentPin;
        use crate::foundation::{ChannelId, CharacterId, CharacterLease, NodeId, WorldId};
        let id = |seed| [1, 0, 0, 0, 0, seed, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, seed];
        fn debug(error: impl std::fmt::Debug) -> String {
            format!("{error:?}")
        }
        let world = WorldId::decode(&id(1)).map_err(debug)?;
        let room = crate::content::qualify_native_entry_room(world).map_err(debug)?;
        let start = room.entry_start();
        let pin = ChannelContentPin::from_activation(
            world,
            1,
            room.compiled().server_digest(),
            room.compiled().client_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (start.x, start.y, start.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            world,
            ChannelId::decode(&id(2)).map_err(debug)?,
            NodeId::decode(&id(3)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let session = GameSessionId::decode(&id(4)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        let character = CharacterId::decode(&id(5)).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(character, 1).map_err(debug)?,
            )
            .map_err(debug)?;
        let mut states = super::super::actor_spell::ChannelSpellStates::default();
        states
            .initialize(
                &runtime,
                actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Knight,
                    level: 291,
                    magic_level: 10,
                    max_health: 1000,
                    max_mana: 500,
                    max_soul: 100,
                },
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .ok_or("initialize native pod player HP")?;
        runtime
            .install_hazard_level(actor, session, 12)
            .map_err(debug)?;
        let amount = damage(
            states
                .get(&runtime, actor, session)
                .ok_or("actor state")?
                .vitals()
                .max_health,
            runtime
                .hazard_level(actor, session)
                .ok_or("actual selected hazard")?,
        )
        .ok_or("source pod damage")?;
        assert_eq!(amount, 556);
        let mut impact = Impact {
            actor,
            session,
            character: *character.as_bytes(),
            lease: 2,
            amount,
        };
        assert_eq!(
            hit(&runtime, &mut states, &impact, 2000),
            ImpactResult::Stale
        );
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("actor state")?
                .vitals()
                .health,
            1000
        );
        impact.lease = 1;
        assert_eq!(
            hit(&runtime, &mut states, &impact, 2000),
            ImpactResult::Applied
        );
        assert_eq!(
            states
                .get(&runtime, actor, session)
                .ok_or("actor state")?
                .vitals()
                .health,
            444
        );
        impact.amount = 500;
        assert_eq!(
            hit(&runtime, &mut states, &impact, 2001),
            ImpactResult::Applied
        );
        let death = states
            .player_death(&runtime, actor, session)
            .ok_or("native pod death")?;
        assert_eq!(
            hit(&runtime, &mut states, &impact, 2002),
            ImpactResult::Stale
        );
        assert_eq!(
            states
                .player_death(&runtime, actor, session)
                .ok_or("retained native death")?,
            death
        );
        Ok(())
    }
}
