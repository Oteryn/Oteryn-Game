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
