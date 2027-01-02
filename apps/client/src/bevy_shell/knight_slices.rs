//! The wheel of a knight for the tests and the preview of its window.
use oteryn_client_runtime::wheel_presentation as wire;

/// The slices of `rulesets/progression/wheel-of-destiny/wheel.json` for a knight.
pub(super) fn knight_slices() -> Vec<wire::Node> {
    let slices: [(u8, u16, u32, &[u8], &str); 36] = [
        (0, 200, 375, &[1, 6], "Battle Instinct"),
        (0, 150, 225, &[2, 6, 7], "Mana Leech"),
        (0, 100, 125, &[3, 7, 8], "Life Leech"),
        (1, 100, 125, &[2, 4, 9, 10], "Weapon Skill Boost"),
        (1, 150, 225, &[3, 10, 11], "Gem Vessel"),
        (1, 200, 375, &[4, 11], "Augmented Front Sweep"),
        (0, 150, 225, &[1, 7, 12], "Gem Vessel"),
        (0, 100, 125, &[2, 8, 12, 13], "Augmented Shield Slam"),
        (0, 75, 50, &[2, 7, 9, 13, 14], "Revelation Mastery"),
        (1, 75, 50, &[3, 8, 10, 15, 16], "Gem Vessel"),
        (1, 100, 125, &[3, 9, 16, 17], "Augmented Groundshaker"),
        (1, 150, 225, &[4, 10, 17], "Mana Leech"),
        (
            0,
            100,
            125,
            &[6, 7, 13, 18],
            "Augmented Intense Wound Cleansing",
        ),
        (0, 75, 50, &[7, 8, 12, 14, 19], "Weapon Skill Boost"),
        (0, 50, 0, &[], "Gem Vessel"),
        (1, 50, 0, &[], "Augmented Fierce Berserk"),
        (1, 75, 50, &[9, 10, 15, 17, 22], "Revelation Mastery"),
        (1, 100, 125, &[10, 11, 16, 23], "Life Leech"),
        (3, 100, 125, &[12, 19, 24, 25], "Mana Leech"),
        (3, 75, 50, &[13, 18, 20, 25, 26], "Revelation Mastery"),
        (3, 50, 0, &[], "Augmented Front Sweep"),
        (2, 50, 0, &[], "Gem Vessel"),
        (2, 75, 50, &[16, 21, 23, 27, 28], "Weapon Skill Boost"),
        (2, 100, 125, &[17, 22, 28, 29], "Augmented Shield Slam"),
        (3, 150, 225, &[18, 25, 31], "Life Leech"),
        (3, 100, 125, &[18, 19, 26, 32], "Augmented Groundshaker"),
        (3, 75, 50, &[19, 20, 25, 27, 32], "Gem Vessel"),
        (2, 75, 50, &[21, 22, 26, 28, 33], "Revelation Mastery"),
        (
            2,
            100,
            125,
            &[22, 23, 27, 33],
            "Augmented Intense Wound Cleansing",
        ),
        (2, 150, 225, &[23, 28, 34], "Gem Vessel"),
        (3, 200, 375, &[24, 31], "Augmented Fierce Berserk"),
        (3, 150, 225, &[24, 25, 32], "Gem Vessel"),
        (3, 100, 125, &[25, 26, 31, 33], "Weapon Skill Boost"),
        (2, 100, 125, &[27, 28, 32, 34], "Mana Leech"),
        (2, 150, 225, &[28, 29, 33], "Life Leech"),
        (2, 200, 375, &[29, 34], "Battle Healing"),
    ];
    slices
        .into_iter()
        .map(
            |(domain, capacity, minimum_points, unlock_from, name)| wire::Node {
                domain,
                capacity,
                minimum_points,
                unlock_from: unlock_from.to_vec(),
                name: name.into(),
                per_point: gives(name, "Mitigation multiplier: +0.03 percentage points"),
                full_slot: gives(name, "+0.75% life leech"),
            },
        )
        .collect()
}

/// Only this slice tells what it gives.
fn gives(name: &str, gain: &str) -> Vec<String> {
    (name == "Life Leech")
        .then(|| gain.to_owned())
        .into_iter()
        .collect()
}
