//! The embedded JSON tables equal the generated Rust tables item by item.

use crate::imbuement::{ImbuementRecipe, ImbuementScroll};

#[path = "imbuement_catalogue.rs"]
mod generated;
#[path = "imbuement_catalogue_loader.rs"]
mod json;

#[test]
fn the_embedded_recipes_equal_the_generated_recipes() {
    assert_eq!(
        json::IMBUEMENT_CATALOGUE_REVISION,
        generated::IMBUEMENT_CATALOGUE_REVISION
    );
    assert_eq!(json::IMBUEMENT_RECIPES, generated::IMBUEMENT_RECIPES);
    assert_eq!(
        json::BASIC_IMBUEMENT_SCROLLS,
        generated::BASIC_IMBUEMENT_SCROLLS
    );
}
