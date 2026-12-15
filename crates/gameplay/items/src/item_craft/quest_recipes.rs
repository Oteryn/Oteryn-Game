//! Source-authored quest recipes use the same atomic carried consume/mint owner as cooking.
use super::*;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    key: String,
    ingredients: [u32; 2],
    outputs: Vec<(u32, u32)>,
    source: String,
    #[serde(default)]
    world_station: bool,
    #[serde(default)]
    ordered: bool,
    #[serde(default)]
    reusable_source: bool,
    retail: Option<String>,
}

pub(super) fn carried(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
) -> Option<CarriedCookingConversion> {
    let (conversion, reusable_source) = resolve(native, used, target, false, carried_rows()?)?;
    Some(CarriedCookingConversion {
        conversion,
        target_debit: 1,
        requires_quantity_witness: false,
        consumes_source: !reusable_source,
    })
}

pub(super) fn station(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
) -> Option<CookingConversion> {
    resolve(native, used, target, true, carried_rows()?).map(|(conversion, _)| conversion)
}

pub(super) fn retained_tool(
    native: &NativeGameplayState,
    tool: &TypedDefinitionRef,
    material: &TypedDefinitionRef,
) -> Option<CookingConversion> {
    static ROWS: OnceLock<Option<Vec<Recipe>>> = OnceLock::new();
    let rows = ROWS
        .get_or_init(|| {
            serde_json::from_str(include_str!(
                "../../../../../content/quests/beregar-tool-recipes.json"
            ))
            .ok()
        })
        .as_deref()?;
    resolve(native, tool, material, false, rows).map(|(conversion, _)| conversion)
}

fn carried_rows() -> Option<&'static [Recipe]> {
    static ROWS: OnceLock<Option<Vec<Recipe>>> = OnceLock::new();
    ROWS.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/carried-recipes.json"
        ))
        .ok()
    })
    .as_deref()
}

fn resolve(
    native: &NativeGameplayState,
    used: &TypedDefinitionRef,
    target: &TypedDefinitionRef,
    world_station: bool,
    rows: &[Recipe],
) -> Option<(CookingConversion, bool)> {
    let used = source_ref(native, used)?;
    let target = source_ref(native, target)?;
    let id = |key: &str| key.strip_prefix("oteryn:item.tibia.i")?.parse::<u32>().ok();
    if used.family != ProjectV2Family::Item
        || target.family != ProjectV2Family::Item
        || used.revision != "definition-r1"
        || target.revision != "definition-r1"
    {
        return None;
    }
    let pair = [id(&used.key)?, id(&target.key)?];
    let mut matching = rows.iter().filter(|r| {
        r.world_station == world_station
            && (r.ingredients == pair
                || (!r.ordered && !world_station && r.ingredients == [pair[1], pair[0]]))
    });
    let row = matching.next()?;
    if matching.next().is_some()
        || row.outputs.is_empty()
        || row.outputs.len() > 4
        || (row.reusable_source && (!row.ordered || row.world_station))
        || row
            .retail
            .as_ref()
            .is_some_and(|source| !source.starts_with("https://www.tibiawiki.com.br/wiki/"))
        || !row
            .source
            .starts_with("crystal:201189f871d23597b82caf88fd611454a2ddefb8:")
    {
        return None;
    }
    let outputs = row
        .outputs
        .iter()
        .map(|(id, count)| {
            if !(1..=100).contains(count) {
                return None;
            }
            Some((
                output_definition(
                    native,
                    &ProjectV2DefinitionRef {
                        family: ProjectV2Family::Item,
                        key: format!("oteryn:item.tibia.i{id}"),
                        revision: "definition-r1".into(),
                    },
                )?,
                *count,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((
        CookingConversion {
            recipe: row.key.clone(),
            outputs,
        },
        row.reusable_source,
    ))
}
