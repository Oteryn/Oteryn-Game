//! Within the Tides, Of Feathers and Flowers. Crystal 201189f items.xml:71376–71385,
//! 71446–71452 and the current Global Secret Chambers walkthrough give the directed pairs.

pub const ASURI_TALISMAN: u32 = 38844;

pub struct Recipe {
    pub key: &'static str,
    pub target: u32,
    pub output: u32,
}

pub fn recipe(source: &str) -> Option<Recipe> {
    Some(match source {
        "oteryn:item.tibia.i38649" => Recipe {
            key: "oteryn:within-the-tides.join-silver-and-golden-hands",
            target: 38650,
            output: 38843,
        },
        "oteryn:item.tibia.i38651" => Recipe {
            key: "oteryn:within-the-tides.complete-asuri-talisman",
            target: 38843,
            output: ASURI_TALISMAN,
        },
        _ => return None,
    })
}
