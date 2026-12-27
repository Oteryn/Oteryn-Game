//! Source-bound AddItem assemblies of complete physical floor operands.
/// A native counterpart for an otherwise absent source action selector.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeFloorBinding {
    pub action: u16,
    pub x: u16,
    pub y: u16,
    pub floor: i8,
    pub ordinal: u8,
    pub appearance: u16,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    native_bindings: [NativeFloorBinding; 1],
    #[serde(borrow)]
    recipes: [Recipe<'a>; 1],
    #[serde(borrow)]
    transforms: [Transform<'a>; 1],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../content/craft/floor-assembly.json"
    ))
    .expect("invalid embedded floor-assembly catalogue")
});
#[test]
fn embedded_catalogue_loads() {
    std::sync::LazyLock::force(&CATALOGUE);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe<'a> {
    key: &'a str,
    action: u16,
    inputs: Vec<(&'a str, u16)>,
    output: &'a str,
    output_count: u16,
    effect: Option<u16>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Transform<'a> {
    key: &'a str,
    action: u16,
    input: &'a str,
    input_count: u16,
    target: &'a str,
    output: &'a str,
    duration_millis: u32,
    effect: Option<u16>,
    decay_target: &'a str,
}

// The north table in Ashmunrah's reward room (Global spoiler curid 5073 oldid 1174796).
// Crystal startup item.lua:2667-2671 binds AID40040 to the retained B3 counter.
pub static NATIVE_BINDINGS: std::sync::LazyLock<[NativeFloorBinding; 1]> =
    std::sync::LazyLock::new(|| CATALOGUE.native_bindings);

#[derive(Debug)]
pub struct FloorRecipe {
    pub key: &'static str,
    pub action: u16,
    pub inputs: &'static [(&'static str, u16)],
    pub output: &'static str,
    pub output_count: u16,
    pub effect: Option<u16>,
}

// Crystal 201189f: data-global/scripts/quests/the_ancient_tombs/movements_craft_helmet.lua:1-39.
pub static RECIPES: std::sync::LazyLock<[FloorRecipe; 1]> = std::sync::LazyLock::new(|| {
    CATALOGUE.recipes.each_ref().map(|row| FloorRecipe {
        key: row.key,
        action: row.action,
        inputs: &row.inputs,
        output: row.output,
        output_count: row.output_count,
        effect: row.effect,
    })
});

pub fn recipe(action: u16) -> Option<&'static FloorRecipe> {
    RECIPES.iter().find(|recipe| recipe.action == action)
}

#[derive(Debug)]
pub struct FloorTransformRecipe {
    pub key: &'static str,
    pub action: u16,
    pub input: &'static str,
    pub input_count: u16,
    pub target: &'static str,
    pub output: &'static str,
    pub duration_millis: u32,
    pub effect: Option<u16>,
    pub decay_target: &'static str,
}

// Same pinned handler:5-15; items.xml:8079-8087 fixes the original deadline.
pub static TRANSFORMS: std::sync::LazyLock<[FloorTransformRecipe; 1]> =
    std::sync::LazyLock::new(|| {
        CATALOGUE
            .transforms
            .each_ref()
            .map(|row| FloorTransformRecipe {
                key: row.key,
                action: row.action,
                input: row.input,
                input_count: row.input_count,
                target: row.target,
                output: row.output,
                duration_millis: row.duration_millis,
                decay_target: row.decay_target,
                effect: row.effect,
            })
    });

pub fn transform(action: u16, input: &str) -> Option<&'static FloorTransformRecipe> {
    TRANSFORMS
        .iter()
        .find(|recipe| recipe.action == action && recipe.input == input)
}

pub fn actions() -> impl Iterator<Item = u16> {
    RECIPES
        .iter()
        .map(|recipe| recipe.action)
        .chain(TRANSFORMS.iter().map(|recipe| recipe.action))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
}

#[cfg(test)]
#[test]
fn floor_assembly_catalogue_invariants() {
    assert_eq!(NATIVE_BINDINGS[0].action, RECIPES[0].action);
    assert_eq!(TRANSFORMS[0].target, RECIPES[0].output);
    assert_eq!(
        RECIPES[0]
            .inputs
            .iter()
            .map(|r| r.0)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        7
    );
}
