use super::*;
use NpcIntentDisposition::Ok as Spoken;
use UseDisposition::{Committed, Rejected};

pub(super) async fn escape(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
    ztiss: EntityRef,
    chrak: EntityRef,
) -> TestResult {
    let note = pos(33165, 31249, 11);
    let door = pos(33170, 31248, 11);
    let entrance = pos(33080, 31019, 2);
    travel_to(owner, a, pos(33165, 31250, 11)).await?;
    use_object(owner, a, note, 1, Rejected).await?;
    assert_eq!(carried(h, 8747).await?, 0);
    travel_to(owner, a, pos(33163, 31257, 10)).await?;
    assert_eq!(carried(h, TOME).await?, 0);
    use_object(owner, a, pos(33164, 31257, 10), 1, Committed).await?;
    assert_eq!(carried(h, TOME).await?, 1);
    travel_to(owner, a, pos(33170, 31254, 10)).await?;
    step(owner, a, a.continuity.next_command_id, StepDirection::North).await?;
    at(owner, a, pos(33170, 31253, 11)).await?;
    assert_eq!(track(h, "questline").await?, 22);
    assert_eq!(track(h, "mission08").await?, 1);
    travel_to(owner, a, pos(33165, 31250, 11)).await?;
    let target = object_target(owner, tiles(note), 1)?;
    use_object(owner, a, note, 1, Committed).await?;
    let command = a.continuity.next_command_id;
    assert_ne!(
        super::super::desert_earned_route_fixtures::use_id(owner, a, command, &target).await?,
        Committed
    );
    assert_eq!(track(h, "mission07/hidden_note").await?, 1);
    assert_eq!(carried(h, 8747).await?, 1);
    travel_to(owner, a, pos(33169, 31249, 11)).await?;
    use_object(owner, a, door, 2, Committed).await?;
    at(owner, a, pos(33170, 31247, 11)).await?;
    assert_eq!(track(h, "questline").await?, 23);
    assert_eq!(carried(h, 8747).await?, 1);
    travel_to(owner, a, HORIZON_CONTACTS[3].2).await?;
    say(
        owner,
        a,
        ztiss,
        &["hi", "guezt", "offer", "work", "yes", "yes"],
        Spoken,
    )
    .await?;
    assert_eq!(track(h, "questline").await?, 24);
    assert_eq!(track(h, "mission08").await?, 2);
    assert_eq!(carried(h, 8747).await?, 1);
    travel_to(owner, a, pos(33163, 31228, 11)).await?;
    step(owner, a, a.continuity.next_command_id, StepDirection::North).await?;
    at(owner, a, pos(33145, 31247, 6)).await?;
    assert_eq!(track(h, "questline").await?, 24);
    travel_to(owner, a, pos(33057, 31020, 2)).await?;
    use_object(owner, a, pos(33057, 31019, 2), 2, Committed).await?;
    assert_eq!(carried(h, TOME).await?, 2);
    travel_to(owner, a, pos(33080, 31020, 2)).await?;
    use_object(owner, a, entrance, 1, UseDisposition::Locked).await?;
    travel_to(owner, a, HORIZON_CONTACTS[1].2).await?;
    say(owner, a, chrak, &["hi", "battle", "yes"], Spoken).await?;
    assert_eq!(track(h, "questline").await?, 25);
    assert_eq!(track(h, "mission09/arena_door").await?, 1);
    assert_eq!(track(h, "mission09_1").await?, 1);
    travel_to(owner, a, pos(33080, 31020, 2)).await?;
    use_object(owner, a, entrance, 1, Committed).await?;
    at(owner, a, entrance).await?;
    step(owner, a, a.continuity.next_command_id, StepDirection::North).await?;
    at(owner, a, pos(33080, 31018, 2)).await
}
