//! Boss levers and the native side-room teleports on the expedition map.
use super::*;
const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}
// Crystal 201189f8 World, green vortices between the main arena and its four annexes.
pub(super) const LINKS: [(Position, Position); 8] = [
    (pos(31978, 32852, -14), pos(31975, 32858, -15)),
    (pos(31977, 32861, -15), pos(31981, 32850, -14)),
    (pos(31978, 32842, -14), pos(31975, 32842, -15)),
    (pos(31977, 32845, -15), pos(31981, 32843, -14)),
    (pos(31994, 32842, -14), pos(31992, 32842, -15)),
    (pos(31993, 32845, -15), pos(31991, 32844, -14)),
    (pos(31994, 32852, -14), pos(31991, 32858, -15)),
    (pos(31993, 32861, -15), pos(31991, 32850, -14)),
];

const POWERS: [Position; 4] = [
    pos(31975, 32856, -15),
    pos(31975, 32839, -15),
    pos(31995, 32839, -15),
    pos(31995, 32856, -15),
];

pub(super) fn objects(objects: &mut Vec<(Position, u16)>) -> TestResult {
    let lever = world::callback("boss-fight-last-lore-keeper")?;
    let at = lever.selector.position.ok_or("lever")?;
    objects.push((at, 8912));
    for x in 31968..=32021 {
        for y in 32821..=32865 {
            for floor in [-15, -14] {
                let p = pos(x, y, floor);
                if p != at {
                    objects.push((
                        p,
                        if LINKS.iter().any(|(from, _)| *from == p) {
                            23482
                        } else {
                            100
                        },
                    ));
                }
            }
        }
    }
    Ok(())
}

async fn enter(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    name: &str,
) -> TestResult {
    let lever = world::callback(name)?;
    let encounter = lever.effects.encounter.as_ref().ok_or("encounter")?;
    let station = encounter.players.first().ok_or("station")?;
    position_fixture(owner, a, station.from).await?;
    owner.refresh_quest_session(a.game_session_id, false).await;
    assert!(
        owner
            .refresh_source_party_presence(a.runtime_actor.ok_or("player")?, a.game_session_id)
            .await
    );
    let p = lever.selector.position.ok_or("lever")?;
    assert_eq!(
        use_at(owner, a, p, 8912).await?,
        UseDisposition::Committed,
        "{name}"
    );
    at(owner, a, station.to).await
}

async fn cross(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    index: usize,
    allowed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result,
        encode_step_intent,
    };
    let (from, to) = LINKS[index];
    let start = Position {
        y: from.y + 1,
        ..from
    };
    position_fixture(owner, a, start).await?;
    tokio::time::sleep(std::time::Duration::from_millis(210)).await;
    let n = a.continuity.next_command_id;
    let reply = world::wire(
        owner,
        a,
        n,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)? == StepDisposition::Moved,
        allowed,
        "vortex {index}"
    );
    at(owner, a, if allowed { to } else { start }).await
}

pub(super) async fn powers(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    enter(owner, a, "boss-fight-last-lore-keeper").await?;
    for p in POWERS {
        assert!(
            guardian(owner, p).await?.is_some(),
            "missing power at {p:?}"
        );
    }
    cross(owner, a, 0, true).await?;
    cross(owner, a, 1, true).await?;
    cross(owner, a, 0, true).await?;
    let target = guardian(owner, POWERS[0]).await?.ok_or("power")?;
    source_damage(
        owner,
        a,
        target,
        "oteryn:creature.bound_astral_power",
        6001,
        true,
    )
    .await?;
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        encounter_phases::tick(&mut runtime, &states, owner.owner_now().get());
    }
    cross(owner, a, 1, true).await?;
    cross(owner, a, 2, false).await?;
    cross(owner, a, 4, false).await
}
