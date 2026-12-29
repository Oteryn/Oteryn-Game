use super::death::*;

#[test]
fn twist_only_protects_regular_blessings_on_an_ordinary_pvp_death() {
    assert_eq!(
        blessing_disposition(true, false, false, 3, true),
        BlessingDisposition::ConsumeTwist
    );
    assert_eq!(
        blessing_disposition(true, false, false, 0, true),
        BlessingDisposition::ConsumeRegular
    );
    assert_eq!(
        blessing_disposition(true, true, false, 3, true),
        BlessingDisposition::ConsumeRegular
    );
}

#[test]
fn adventurer_precedes_skull_and_non_pvp_never_consumes_twist() {
    assert_eq!(
        blessing_disposition(true, true, true, 3, true),
        BlessingDisposition::KeepAll
    );
    assert_eq!(
        blessing_disposition(false, false, false, 3, true),
        BlessingDisposition::ConsumeRegular
    );
}

#[test]
fn pvp_death_needs_a_player_final_blow_or_five_percent_of_the_damage() {
    assert!(!pvp_death(false, 4, Some(100)));
    assert!(pvp_death(false, 5, Some(100)));
    assert!(pvp_death(true, 4, Some(100)));
    assert!(pvp_death(true, 0, Some(100)));
    assert!(!pvp_death(false, 0, Some(100)));
    assert!(!pvp_death(false, 0, Some(0)));
}

#[test]
fn pvp_death_without_a_complete_total_stays_pvp() {
    assert!(pvp_death(false, 1, None));
    assert!(
        pvp_death(false, 40, Some(10)),
        "a total younger than the player damage never hides it"
    );
}
