use super::*;

#[test]
fn combat_hit_handler_queues_the_attacking_creature_mark() -> Result<(), &'static str> {
    let (runtime, target, session) =
        crate::gameplay_transport::actor_spell::tests::runtime_with_player(76);
    let source = target;
    let mut attack = ChannelAttackStates::default();
    super::super::monster_profile_cycle::physical_spell::record_native_player_hit(
        &runtime,
        &mut attack,
        Some(source),
        target,
        session,
        &crate::player_lethal::PlayerDamageReceipt {
            applied: 1,
            health_after: 99,
            vitals_revision: 2,
            death: None,
        },
        1,
    );

    let mark = attack
        .take_creature_mark(target, session)
        .ok_or("creature mark")?;
    assert_eq!(mark.creature.identity, source.placement_identity());
    assert_eq!(mark.creature.generation, source.actor_local_generation());
    assert_eq!((mark.color, mark.duration_ms), (0, 1_000));
    assert!(attack.take_creature_mark(target, session).is_none());
    Ok(())
}
