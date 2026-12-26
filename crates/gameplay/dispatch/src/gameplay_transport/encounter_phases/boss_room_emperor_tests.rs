//! Wrath of the Emperor and the Ugly Monster: open fights without a door.
use super::*;

#[test]
fn the_sceptre_turns_each_crystal_into_its_boss() -> Result<(), CarrierError> {
    // actions_mission10_a_message_of_freedom_sceptre.lua, creaturescripts_bosses_kill.lua.
    for (row, x, y) in [
        ("fury", 33049, 31089),
        ("wrath", 33095, 31091),
        ("scorn", 33096, 31114),
        ("spite", 33049, 31115),
    ] {
        let boss = format!("{row}_of_the_emperor");
        let mut fight = enter(&format!("emperor-{row}"), &[(boss.as_str(), 45_000)])?;
        let crystal = tile(x, y, 15);
        fight.objects.insert((crystal, 11427));
        let kept = Some(ItemAnswer::Kept);
        let aim = Aim::Object(crystal, 11427);
        assert_eq!(fight.offer_at((0, 1), 11371, aim, 0)?, None, "another tool");
        assert_eq!(fight.offer_at((0, 2), 11362, aim, 0)?, kept);
        assert!(fight.tick(1)?);
        assert_eq!(fight.at(&boss), Some(local(tile(x + 4, y, 15))));
        assert_eq!(fight.actors(&boss).len(), 1);
        assert!(fight.objects.contains(&(crystal, 10797)));
        let broken = Aim::Object(crystal, 10797);
        assert_eq!(fight.offer_at((1, 3), 11362, broken, 2)?, None);
        assert!(fight.kill(&boss, 3));
        assert!(fight.tick(3)?);
        assert!(!fight.tick(4)?);
        assert!(fight.objects.contains(&(crystal, 11427)), "ready again");
        assert!(fight.moved.borrow().is_empty(), "nobody is sent out");
    }
    Ok(())
}

#[test]
fn the_sixth_use_on_the_plants_wakes_the_keeper() -> Result<(), CarrierError> {
    // actions_mission03_the_keeper.lua, movements_keeper.lua.
    const PAIN: &str = "The plant twines and twiggles even more than before, it almost looks as it would scream great pain.";
    let mut fight = enter("the-keeper", &[("the_keeper", 40_000)])?;
    let (one, two) = (tile(33168, 31073, 11), tile(33175, 31078, 11));
    let (aim, other) = (Aim::Object(one, 10737), Aim::Object(two, 10740));
    let kept = Some(ItemAnswer::Kept);
    for (use_id, aim) in [(1, aim), (2, other), (3, aim), (4, other), (5, aim)] {
        assert_eq!(fight.offer_at((0, use_id), 11364, aim, 0)?, kept);
    }
    // All five wait for the tick; the sixth, on another plant, pays, and nobody
    // may use a plant before that is settled.
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(fight.offer_at((0, 6), 11364, other, 0)?, claimed);
    let busy = Some(ItemAnswer::Refused(None));
    assert_eq!(fight.offer_at((1, 7), 11364, aim, 0)?, busy);
    assert!(fight.tick(1)?);
    assert!(fight.cried(one, PAIN));
    assert!(fight.cried(two, PAIN));
    assert!(fight.actors("the_keeper").is_empty());
    let sixth = fight.command(0, 6)?;
    assert!(fight.fight.settle_item(sixth, true));
    assert!(fight.tick(2)?);
    assert_eq!(fight.at("the_keeper"), Some(local(tile(33171, 31058, 11))));
    assert_eq!(fight.offer_at((1, 7), 11364, aim, 2)?, kept, "free again");
    // The poison on the floor hurts it and grows back.
    let (field, keeper) = (tile(33178, 31061, 11), fight.actors("the_keeper")[0]);
    fight.objects.insert((field, 11378));
    walk(&mut fight.runtime, keeper, local(field))?;
    assert!(fight.tick(3)?);
    let left = fight
        .runtime
        .companion_snapshot(keeper)
        .map(|keeper| keeper.health)?;
    assert!((32_000..=34_000).contains(&left), "{left}");
    assert!(fight.objects.contains(&(field, 11379)));
    assert!(fight.tick(12)?);
    assert!(fight.objects.contains(&(field, 11379)));
    assert!(fight.tick(33)?);
    assert!(fight.objects.contains(&(field, 11378)));
    // A minute after it woke the plants begin again.
    assert!(fight.tick(62)?);
    assert!(fight.tick(63)?);
    assert_eq!(fight.offer_at((1, 8), 11364, aim, 63)?, kept);
    assert!(fight.kill("the_keeper", 64));
    assert!(fight.tick(64)?);
    assert!(!fight.tick(65)?);
    Ok(())
}

#[test]
fn the_ugly_monster_stays_a_minute_where_a_wound_called_it() -> Result<(), CarrierError> {
    // creaturescripts_ugly_monster.lua.
    let mut fight = enter("ugly-monster", &[("ugly_monster", 10_000)])?;
    let at = local(tile(33395, 32672, 4));
    fight.fight.begin_at(at);
    assert!(fight.tick(0)?);
    assert_eq!(fight.at("ugly_monster"), Some(at));
    assert!(fight.tick(59)?);
    assert!(!fight.tick(60)?);
    assert!(fight.actors("ugly_monster").is_empty());
    Ok(())
}

#[test]
fn a_hurt_ugly_monster_loses_an_item_now_and_then() -> Result<(), CarrierError> {
    // creaturescripts_ugly_monster.lua, onHealthChange: 1 of 100 hits.
    let mut fight = enter("ugly-monster", &[("ugly_monster", 10_000)])?;
    let at = local(tile(33395, 32672, 4));
    fight.fight.begin_at(at);
    assert!(fight.tick(0)?);
    assert!(fight.fight.take_lost_items().is_empty(), "nobody hurt it");
    let mut lost = Vec::new();
    for second in 1..=59 {
        for _ in 0..50 {
            fight.hurt("ugly_monster", 1)?;
        }
        assert!(fight.tick(second)?);
        lost.extend(fight.fight.take_lost_items());
    }
    // 2950 hits: about 30 items.
    assert!((5..=90).contains(&lost.len()), "{} items", lost.len());
    let actor = *fight
        .actors("ugly_monster")
        .first()
        .ok_or(CarrierError::PlanConflict)?;
    assert!(
        lost.iter().all(|item| item.actor == actor
            && item.at == at
            && item.creature == key("ugly_monster"))
    );
    let hits: BTreeSet<_> = lost.iter().map(|item| item.hit).collect();
    assert_eq!(hits.len(), lost.len(), "each item has its own name");
    Ok(())
}
