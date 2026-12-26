//! Within the Tides, Of Feathers and Flowers. Crystal 201189f items.xml:71376–71385,
//! 71446–71452 and the current Global Secret Chambers walkthrough give the directed pairs.

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/asuri.json"),
    asuri_talisman: u32,
);

#[test]
fn loads_asuri() -> Result<(), serde_json::Error> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../../content/items/asuri.json"))?;
    assert_eq!(
        json,
        serde_json::json!({
            "asuri_talisman": PROFILE.asuri_talisman,
        })
    );
    Ok(())
}

pub const ASURI_TALISMAN: u32 = PROFILE.asuri_talisman;

pub struct Recipe {
    pub key: &'static str,
    pub target: u32,
    pub output: u32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Talisman<'a> {
    #[serde(borrow)]
    recipes: [(&'a str, &'a str, u32, u32); 2],
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static TALISMAN: std::sync::LazyLock<Talisman<'static>> = std::sync::LazyLock::new(|| {
    let data: Talisman = serde_json::from_str(include_str!(
        "../../../../content/craft/asuri-talisman.json"
    ))
    .expect("invalid asuri-talisman content");
    assert!(data.recipes[1].3 == ASURI_TALISMAN && data.recipes[0].3 == data.recipes[1].2);
    data
});

#[test]
fn loads_talisman() {
    std::sync::LazyLock::force(&TALISMAN);
}

pub fn recipe(source: &str) -> Option<Recipe> {
    let &(_, key, target, output) = TALISMAN.recipes.iter().find(|row| row.0 == source)?;
    Some(Recipe {
        key,
        target,
        output,
    })
}
