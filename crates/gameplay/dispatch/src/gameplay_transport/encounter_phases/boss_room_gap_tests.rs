//! A fight that is held up: blocked tiles, lost answers and players who leave a door.
use super::*;

const TOOL: &str = "oteryn:item.tibia.i11362";

fn used_on(text: &str, when: Value) -> Value {
    json!({"used_on": {"creature": BOSS, "tools": [{"item": TOOL}],
        "refusals": [{"when": when, "text": text}]}})
}

fn offer(fight: &mut Fight, use_id: u64, second: u64) -> Result<Option<ItemAnswer>, CarrierError> {
    let id = crate::foundation::CommandId::new(use_id).map_err(|_| CarrierError::WrongScope)?;
    let player = fight.party[0];
    let command = CommandRef::new(player.1, id);
    let aim = Aim::Creature(fight.boss);
    Ok(fight.room.run(|stage| {
        let offer = ItemOffer {
            player,
            aim,
            item: TOOL,
            vocation: None,
            command,
            wire: &[7],
            now_us: second * SECOND,
        };
        fight.fight.offer_item(&fight.runtime, stage, &offer)
    }))
}

/// Something stands on the tile (105, 105) and on every tile around it.
fn block(fight: &mut Fight) -> Result<Vec<ExactActorRef>, CarrierError> {
    (104..=106)
        .flat_map(|x| (104..=106).map(move |y| at(x, y)))
        .map(|tile| spawn(&mut fight.runtime, ADD, tile))
        .collect()
}

#[test]
fn a_step_waits_for_the_creature_that_comes_late() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": "start", "actions": [
            {"spawn": {"creature": FORM, "at": {"spots": [spot(105, 105)]}}},
            {"guard": {"creature": FORM, "percent": 100}},
            {"count": {"counter": "steps", "by": 1}}]}]),
        json!({}),
    )?;
    let crowd = block(&mut fight)?;
    // Longer than the ten seconds after which later steps once ran anyway.
    for second in 1..=30 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert_eq!((fight.count(FORM), fight.fight.counter("steps")), (0, 0));
    for actor in crowd {
        fight.runtime.remove_encounter_actor(actor)?;
    }
    for second in 31..=33 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert_eq!((fight.count(FORM), fight.fight.counter("steps")), (1, 1));
    let form = fight.fight.actors(FORM)[0];
    damage(&mut fight.runtime, form, 10_000, 1)?;
    assert_eq!(health(&fight.runtime, form), 50_000, "he came immune");
    Ok(())
}

#[test]
fn a_creature_without_a_tile_did_not_appear_yet() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": "start", "actions": [
                {"spawn": {"creature": FORM, "at": {"spots": [spot(105, 105)]}}}]},
            {"when": {"appears": {"creatures": [FORM]}}, "actions": [
                {"count": {"counter": "seen", "by": 1}}]},
            {"when": {"cleared": {"creatures": [FORM]}}, "actions": [
                {"count": {"counter": "gone", "by": 1}}]}
        ]),
        json!({}),
    )?;
    let crowd = block(&mut fight)?;
    for second in 1..=5 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert_eq!(fight.fight.counter("seen"), 0);
    for actor in crowd {
        fight.runtime.remove_encounter_actor(actor)?;
    }
    for second in 6..=9 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert_eq!(fight.fight.counter("seen"), 1);
    assert_eq!(fight.fight.counter("gone"), 0);
    Ok(())
}

#[test]
fn a_paid_item_still_counts_when_its_answer_comes_late() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([{"when": used_on("No.", json!({"counter": {"counter": "paid", "min": 1, "max": 9}})),
            "actions": [{"count": {"counter": "paid", "by": 1}}]}]),
        json!({}),
    )?;
    let session = fight.party[0].1;
    assert_eq!(offer(&mut fight, 1, 1)?, Some(ItemAnswer::Claimed));
    assert!(fight.fight.overdue_claims(session, 30 * SECOND).is_empty());
    let overdue = fight.fight.overdue_claims(session, 31 * SECOND);
    assert_eq!(overdue.len(), 1);
    assert_eq!(overdue[0].1, [7], "the bytes that name the receipt");
    let other = fight.party[1].1;
    assert!(fight.fight.overdue_claims(other, 31 * SECOND).is_empty());
    // The place stays taken, so nobody pays for the same step again.
    assert_eq!(
        offer(&mut fight, 2, 100)?,
        Some(ItemAnswer::Refused(Some("No.")))
    );
    assert!(fight.fight.settle_item(overdue[0].0, true));
    assert!(fight.tick(101 * SECOND)?);
    assert_eq!(fight.fight.counter("paid"), 1);
    assert!(!fight.fight.settle_item(overdue[0].0, true), "only once");
    Ok(())
}

#[test]
fn the_first_rule_that_takes_the_item_answers() -> Result<(), CarrierError> {
    let never = json!({"alive": {"creature": FORM}});
    let always = json!({"alive": {"creature": BOSS}});
    let mut fight = start(
        json!([
            {"when": used_on("Not this way.", always.clone()), "actions": [
                {"count": {"counter": "first", "by": 1}}]},
            {"when": used_on("Never said.", never), "actions": [
                {"count": {"counter": "second", "by": 1}}]}
        ]),
        json!({}),
    )?;
    assert_eq!(offer(&mut fight, 1, 1)?, Some(ItemAnswer::Claimed));
    let command = fight.fight.claims[0].command;
    assert!(fight.fight.settle_item(command, true));
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(
        (fight.fight.counter("first"), fight.fight.counter("second")),
        (0, 1)
    );
    // When every rule refuses, the first one speaks.
    let mut fight = start(
        json!([
            {"when": used_on("Not this way.", always.clone()), "actions": [
                {"count": {"counter": "first", "by": 1}}]},
            {"when": used_on("Nor this.", always), "actions": [
                {"count": {"counter": "second", "by": 1}}]}
        ]),
        json!({}),
    )?;
    assert_eq!(
        offer(&mut fight, 1, 1)?,
        Some(ItemAnswer::Refused(Some("Not this way.")))
    );
    Ok(())
}
