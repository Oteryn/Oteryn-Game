//! The ward at the one place where a creature loses health.
use super::*;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const TARGET: &str = "harm-ward:training";

fn checked<T, E: std::fmt::Debug>(value: Result<T, E>) -> TestResult<T> {
    value.map_err(|error| format!("{error:?}").into())
}

const fn id(tag: u8) -> [u8; 16] {
    [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
}

const fn at(x: i32) -> MovementLocalPosition {
    MovementLocalPosition { x, y: 1, floor: 7 }
}

#[test]
fn only_a_named_character_hurts_a_warded_creature() -> TestResult {
    let world = checked(WorldId::decode(&id(1)))?;
    let mut runtime = checked(ChannelRuntimeV1::from_committed_assignment(
        world,
        checked(ChannelId::decode(&id(2)))?,
        checked(NodeId::decode(&id(3)))?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        ChannelContentPin::test(world),
    ))?;
    let session = checked(GameSessionId::decode(&id(4)))?;
    let reservation = checked(runtime.reserve_fresh_session(session))?;
    let player = checked(runtime.commit_fresh_session(reservation))?;
    checked(runtime.initialize_pinned_test_position(player, at(1)))?;
    let character = checked(CharacterId::decode(&id(5)))?;
    let lease = checked(CharacterLease::new(character, 1))?;
    checked(runtime.bind_attacker_lease(player, session, lease))?;
    let target = checked(runtime.admit_monster_lab_creature(at(2), TARGET, 100))?;
    let hit = |runtime: &mut ChannelRuntimeV1, sequence: u64| -> TestResult<OwnerDamageResult> {
        let command = CommandRef::new(
            session,
            checked(oteryn_gameplay_foundation::foundation::CommandId::new(
                sequence,
            ))?,
        );
        checked(
            runtime
                .borrow_exact_actor_commit()
                .commit_damage_for_bound_attacker(
                    target,
                    player,
                    command,
                    0,
                    OwnerDamageCommand {
                        target: TARGET.as_bytes(),
                        occurrence: &[],
                        binding: b"harm-ward:hit",
                        damage: 5,
                    },
                ),
        )
    };

    assert_eq!(hit(&mut runtime, 1)?.health_after, 95, "no ward yet");
    checked(runtime.set_harm_ward(target, &[]))?;
    assert!(!runtime.passes_harm_ward(target, character));
    let stopped = hit(&mut runtime, 2)?;
    assert_eq!((stopped.applied, stopped.health_after), (true, 95));
    checked(runtime.set_harm_ward(target, &[character]))?;
    assert!(runtime.passes_harm_ward(target, character));
    let replay = hit(&mut runtime, 2)?;
    assert_eq!(
        (replay.applied, replay.health_after),
        (false, 95),
        "a stopped hit stays stopped when it is repeated"
    );
    assert_eq!(hit(&mut runtime, 3)?.health_after, 90);
    checked(runtime.set_harm_ward(target, &[checked(CharacterId::decode(&id(6)))?]))?;
    assert_eq!(hit(&mut runtime, 4)?.health_after, 90, "another Character");
    let field = checked(runtime.borrow_exact_actor_commit().commit_damage(
        target,
        OwnerDamageCommand {
            target: TARGET.as_bytes(),
            occurrence: b"field",
            binding: b"field\0hit",
            damage: 3,
        },
    ))?;
    assert_eq!(field.health_after, 87, "damage without an attacker counts");
    Ok(())
}
