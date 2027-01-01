//! What a player says after eating. The words are those of the donor's food script.

use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoodActions {
    pub units: std::collections::HashMap<String, u16>,
    pub empty_speech: String,
    pub speech: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static FOODS: std::sync::LazyLock<FoodActions> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../content/items/food-actions.json"))
        .expect("invalid embedded items/food-actions.json")
});

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    #[serde(rename = "source")]
    _source: serde::de::IgnoredAny,
    /// The item id and its word, by rising id.
    #[serde(borrow)]
    words: Vec<(u16, &'static str)>,
}

/// A file that does not parse gives no words; its test fails.
static WORDS: LazyLock<Vec<(u16, &'static str)>> = LazyLock::new(|| {
    serde_json::from_str::<Source>(include_str!("../../../../content/items/food-words.json"))
        .map(|source| source.words)
        .unwrap_or_default()
});

/// The word of one food (Crystal 201189f8, `data/scripts/actions/items/foods.lua:1-134,151`).
pub fn food_words(production_key: &str) -> Option<&'static str> {
    let id = production_key
        .strip_prefix("oteryn:item.tibia.i")?
        .parse::<u16>()
        .ok()?;
    let row = WORDS.binary_search_by_key(&id, |(food, _)| *food).ok()?;
    WORDS.get(row).map(|(_, words)| *words)
}

/// The ids of every food that has a word.
pub fn spoken_foods() -> impl Iterator<Item = u16> {
    WORDS.iter().map(|(food, _)| *food)
}

#[test]
fn every_food_says_the_word_of_the_donor() {
    assert_eq!(WORDS.len(), 132);
    assert!(WORDS.is_sorted_by(|(a, _), (b, _)| a < b));
    assert!(WORDS.iter().all(|(_, words)| !words.is_empty()));
    let words = |id: u16| food_words(&format!("oteryn:item.tibia.i{id}"));
    for (id, word) in [
        (3577, "Munch."),
        (3582, "Chomp."),
        (3585, "Yum."),
        (3600, "Crunch."),
        (3606, "Gulp."),
        (3607, "Smack."),
        (15795, "Phew!"),
        (21145, "Burp."),
    ] {
        assert_eq!(words(id), Some(word), "{id}");
    }
    assert_eq!(words(3031), None, "a gold coin");
    assert_eq!(food_words("oteryn:item/3577"), None);
}
