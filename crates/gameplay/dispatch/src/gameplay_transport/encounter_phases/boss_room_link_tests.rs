//! Creatures that share a life, hits with a chance and casts that start a rule.
use super::*;

const SPELL: &str = "oteryn:ability.spell.encase";

fn hear(fight: &mut Fight, occurrence: &str) {
    let (boss, runtime) = (fight.boss, &fight.runtime);
    fight.fight.hear_cast(runtime, boss, (SPELL, occurrence));
}

#[test]
fn linked_creatures_lose_health_together_and_none_dies_of_it() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": "start", "actions": [
                {"spawn": {"creature": FORM, "at": {"spots": [spot(105, 105)]}}},
                {"spawn": {"creature": FORM, "at": {"spots": [spot(108, 108)]}}},
                {"spawn": {"creature": FORM, "at": {"spots": [spot(111, 111)]}}},
                {"share": {"creature": FORM, "on": true}}]},
            {"when": {"below_points": {"creature": FORM, "health": 100}}, "actions": [
                {"share": {"creature": FORM, "on": false}}]}
        ]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    let forms = fight.fight.actors(FORM);
    assert_eq!(forms.len(), 3);
    let left = |fight: &Fight| {
        forms
            .iter()
            .map(|&form| health(&fight.runtime, form))
            .collect::<Vec<_>>()
    };
    damage(&mut fight.runtime, forms[0], 10_000, 1)?;
    damage(&mut fight.runtime, forms[1], 5_000, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(left(&fight), [35_000; 3]);
    // What the link took is no new loss that the others would share again.
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(left(&fight), [35_000; 3]);
    // The others keep one point; the row then ends the link.
    damage(&mut fight.runtime, forms[2], 34_999, 3)?;
    for second in 4..=6 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert_eq!(left(&fight), [1; 3]);
    assert_eq!(fight.count(FORM), 3);
    Ok(())
}

#[test]
fn each_hit_rolls_once_and_the_blows_of_the_fight_roll_nothing() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": {"hit": {"creature": BOSS, "chance": 100}}, "actions": [
                {"count": {"counter": "hits", "by": 1}}]},
            {"when": {"hit": {"creature": BOSS, "chance": 100, "at_most": 90_000}}, "actions": [
                {"count": {"counter": "weak", "by": 1}}]},
            {"when": {"below_points": {"creature": BOSS, "health": 80_000}}, "actions": [
                {"lower": {"creature": BOSS, "amount": [1_000, 1_000]}}]}
        ]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    let boss = fight.boss;
    damage(&mut fight.runtime, boss, 2_000, 1)?;
    damage(&mut fight.runtime, boss, 2_000, 2)?;
    assert!(fight.tick(2 * SECOND)?);
    let counted = |fight: &Fight| (fight.fight.counter("hits"), fight.fight.counter("weak"));
    assert_eq!(counted(&fight), (2, 0));
    damage(&mut fight.runtime, boss, 20_000, 3)?;
    for second in 3..=6 {
        assert!(fight.tick(second * SECOND)?);
    }
    assert!(
        health(&fight.runtime, boss) < 76_000,
        "the fight took some too"
    );
    assert_eq!(counted(&fight), (3, 1));
    Ok(())
}

#[test]
fn a_cast_starts_its_rule_once_and_brings_the_creature_there() -> Result<(), CarrierError> {
    let mut fight = start(
        json!([
            {"when": "start", "actions": [
                {"spawn": {"creature": FORM, "at": {"spots": [spot(105, 105)]}}}]},
            {"when": {"cast": {"creature": BOSS, "spell": SPELL}}, "actions": [
                {"count": {"counter": "casts", "by": 1}},
                {"bring": {"creature": FORM}},
                {"spawn": {"creature": ADD, "at": {"around": {"tiles": 2}}}}]}
        ]),
        json!({}),
    )?;
    assert!(fight.tick(SECOND)?);
    hear(&mut fight, "one");
    // The same turn runs again after an error of a later step.
    hear(&mut fight, "one");
    assert!(fight.tick(2 * SECOND)?);
    assert_eq!(fight.fight.counter("casts"), 1);
    let near = |fight: &Fight, creature: &str, tiles: i32| {
        let to = at(115, 115);
        fight.fight.actors(creature).iter().all(|&actor| {
            fight.runtime.read_actor_position(actor).is_ok_and(|place| {
                let place = place.position();
                (place.x - to.x).abs() <= tiles && (place.y - to.y).abs() <= tiles
            })
        })
    };
    assert_eq!((fight.count(FORM), fight.count(ADD)), (1, 1));
    assert!(near(&fight, FORM, 1) && near(&fight, ADD, 2));
    hear(&mut fight, "two");
    assert!(fight.tick(3 * SECOND)?);
    assert_eq!(fight.fight.counter("casts"), 2);
    Ok(())
}
