//! Crystal 201189f8 actions_reward.lua and actions_ursagrodon.lua.
//! Calendar checks happen before any interaction payment or reward claim.
oteryn_gameplay_domain::content_profile!(
    include_str!("../../../../../../content/encounters/world-changes/annual-refusals.json"),
    quest: Key,
    refusal: Key,
    default: Key,
);

pub(super) fn refusal(quest: &str) -> Key {
    if quest == PROFILE.quest {
        PROFILE.refusal
    } else {
        PROFILE.default
    }
}

#[test]
fn unrelated_windows_keep_the_standard_refusal() {
    assert_eq!(
        refusal("other"),
        "This object is unavailable at this time of year."
    );
    assert_ne!(refusal(PROFILE.quest), refusal("other"));
}
