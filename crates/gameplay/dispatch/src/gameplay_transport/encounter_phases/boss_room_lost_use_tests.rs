//! Item uses whose durable answer comes late or never: the fight keeps their place.
use super::*;

#[test]
fn a_paid_use_has_no_time_limit() -> Result<(), CarrierError> {
    let mut fight = enter(
        "count-vlarkorth",
        &[
            ("count_vlarkorth", 400_000),
            ("dark_knight", 9_000),
            ("dark_druid", 9_000),
            ("dark_sorcerer", 9_000),
            ("dark_paladin", 9_000),
            ("dark_merudri", 9_000),
            ("soulless_minion", 5_000),
        ],
    )?;
    assert!(fight.tick(1)?);
    fight.hurt("count_vlarkorth", 60_000)?;
    assert!(fight.tick(2)?);
    assert!(fight.tick(3)?);
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(fight.offer((0, 4), 31203, "count_vlarkorth", 3)?, claimed);
    // The durable answer of the first use is still open long after it.
    assert_eq!(fight.offer((1, 5), 31205, "count_vlarkorth", 100)?, claimed);
    assert_eq!(
        fight.offer((0, 6), 31203, "count_vlarkorth", 100)?,
        Some(ItemAnswer::Refused(Some(
            "The count is not protected by darkness right now."
        ))),
        "both open uses keep their place"
    );
    let (first, second) = (fight.command(0, 4)?, fight.command(1, 5)?);
    assert!(fight.fight.settle_item(first, true), "the item was taken");
    assert!(!fight.fight.settle_item(first, true), "one use runs once");
    assert!(fight.fight.settle_item(second, true));
    assert!(fight.tick(101)?);
    assert!(fight.said("The magic shield of protection breaks!"));
    Ok(())
}

/// Far behind the time of every fight.
const LATE: u64 = 100_000;

#[test]
fn a_fight_waits_after_its_time_for_a_use_without_an_answer() -> Result<(), CarrierError> {
    let mut fight = enter(
        "the-source-of-corruption",
        &[
            ("the_remorseless_corruptor", 100_000),
            ("the_corruptor_of_souls", 100_000),
            ("the_source_of_corruption", 500_000),
            ("zarcorix_of_yalahar", 16_000),
            ("stolen_soul", 15_000),
            ("soul_reaper", 15_000),
            ("dark_soul", 2_600),
        ],
    )?;
    let corruptor = "the_remorseless_corruptor";
    assert!(fight.tick(1)?);
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(fight.offer((0, 1), 25774, corruptor, 2)?, claimed);
    assert!(fight.tick(LATE)?, "the item may be taken already");
    assert_eq!(
        fight.offer((1, 2), 25774, corruptor, LATE)?,
        Some(ItemAnswer::Refused(None)),
        "nobody starts a new use after the end"
    );
    let command = fight.command(0, 1)?;
    assert!(fight.fight.settle_item(command, true));
    assert!(fight.tick(LATE)?);
    assert_eq!(
        fight.actors("the_corruptor_of_souls").len(),
        1,
        "the taken item had its effect"
    );
    assert!(!fight.tick(LATE)?, "and then the fight closes");
    Ok(())
}

#[test]
fn an_item_that_was_not_taken_lets_the_fight_close() -> Result<(), CarrierError> {
    let mut fight = enter(
        "count-vlarkorth",
        &[
            ("count_vlarkorth", 400_000),
            ("dark_knight", 9_000),
            ("dark_druid", 9_000),
            ("dark_sorcerer", 9_000),
            ("dark_paladin", 9_000),
            ("dark_merudri", 9_000),
            ("soulless_minion", 5_000),
        ],
    )?;
    assert!(fight.tick(1)?);
    fight.hurt("count_vlarkorth", 60_000)?;
    assert!(fight.tick(2)?);
    assert!(fight.tick(3)?);
    assert_eq!(fight.fight.counter("shield"), 2);
    let claimed = Some(ItemAnswer::Claimed);
    assert_eq!(fight.offer((0, 4), 31203, "count_vlarkorth", 3)?, claimed);
    assert_eq!(fight.offer((1, 5), 31205, "count_vlarkorth", 3)?, claimed);
    assert!(fight.kill("count_vlarkorth", 4), "the fight is won");
    // The first item was taken before the victory; it still counts, once.
    let (first, second) = (fight.command(0, 4)?, fight.command(1, 5)?);
    assert!(fight.fight.settle_item(first, true));
    assert!(fight.tick(5)?);
    assert_eq!(fight.fight.counter("shield"), 1);
    // The time after the victory ran out, but the second answer is missing.
    assert!(fight.tick(100)?);
    assert!(fight.fight.settle_item(second, false));
    assert!(!fight.tick(100)?);
    assert_eq!(fight.fight.counter("shield"), 1);
    Ok(())
}
