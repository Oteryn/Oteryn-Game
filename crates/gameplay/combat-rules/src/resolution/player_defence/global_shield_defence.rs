//! CipSoft news 8833 raises shield defence by 30% and spellbook defence by 60%.

/// Apply the bonus to profiles that still carry the Crystal 201189f8 base value.
/// The November 14 Global Cyclopedia capture verifies these item and value pairs
/// and the rounding up. Requiring the base value prevents a second increase
/// when a profile already carries the captured Global defence.
pub(super) fn apply_bonus(production_key: &str, defence: i32) -> i32 {
    let Some(item) = production_key.strip_prefix("oteryn:item.tibia.i") else {
        return defence;
    };
    let percent = match (item, defence) {
        ("3417", 33)
        | ("3422", 38)
        | ("3423", 40)
        | ("3427", 27)
        | ("3437", 32)
        | ("3438", 32)
        | ("3444", 22)
        | ("3445", 26)
        | ("9372", 10)
        | ("9377", 8)
        | ("9380", 8)
        | ("9401", 25)
        | ("11688", 36)
        | ("16116", 37)
        | ("17810", 28)
        | ("21401", 11)
        | ("22758", 38)
        | ("27650", 38)
        | ("28721", 39)
        | ("28722", 40)
        | ("29420", 26)
        | ("29430", 37)
        | ("34154", 39)
        | ("36656", 39)
        | ("52357", 40)
        | ("52649", 41) => 30,
        ("8076", 12)
        | ("8090", 16)
        | ("11691", 14)
        | ("14769", 19)
        | ("16107", 20)
        | ("20088", 14)
        | ("20089", 16)
        | ("20090", 20)
        | ("22755", 18)
        | ("29426", 19)
        | ("29431", 17)
        | ("34153", 20)
        | ("36672", 21)
        | ("36673", 21)
        | ("40594", 20)
        | ("52355", 21)
        | ("52356", 21) => 60,
        _ => return defence,
    };
    defence + (defence * percent + 99) / 100
}
