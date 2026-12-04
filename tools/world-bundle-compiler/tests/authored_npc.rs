//! A declared authored NPC still has to pass the production source-map collision owner.
use oteryn_world_bundle_compiler::{
    bundle::{BuildClass, Identity},
    compile::{Input, realize_npcs, realize_spawns},
    source,
};
use std::error::Error;

#[test]
fn authored_lai_cell_is_realized_from_the_native_azzilon_map() -> Result<(), Box<dyn Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // The archived TibiaWiki BR Lai page (rev. 421889) places him in Azzilon.
    // Crystal 201189f8 supplies the qualified nearby carpeted cell used by the native map.
    let (east, south, floor) = (33834, 32352, -4);
    let project = source::project_regions(&root, &[(east / 256, south / 256)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: source::world_extent(&root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (spawns, _) = realize_spawns(&input, &registry)?;
    let (table, report) = realize_npcs(&input, &registry, &spawns)?;
    let npc = table
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.lai")
        .ok_or_else(|| {
            format!(
                "authored Lai not realized: {:?}",
                report
                    .held
                    .iter()
                    .filter(|row| row.npc == "oteryn:npc.lai")
                    .collect::<Vec<_>>()
            )
        })?;
    assert_eq!(npc.placements.len(), 1);
    let cell = &npc.placements[0];
    assert_eq!((cell.x, cell.y, cell.floor), (east, south, floor));
    eprintln!("NATIVE_AUTHORED_NPC_REALIZED lai x{east} y{south} floor{floor}");
    Ok(())
}

#[test]
fn drift_watch_npc_and_live_rat_are_realized_on_the_same_native_map() -> Result<(), Box<dyn Error>>
{
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let project = source::project_regions(&root, &[(126, 121)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: source::world_extent(&root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (spawns, _) = realize_spawns(&input, &registry)?;
    let (table, report) = realize_npcs(&input, &registry, &spawns)?;
    let npc = table
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.neris_vale")
        .ok_or_else(|| {
            format!(
                "Neris Vale held: {:?}",
                report
                    .held
                    .iter()
                    .find(|row| row.npc == "oteryn:npc.neris_vale")
            )
        })?;
    let [cell] = npc.placements.as_slice() else {
        return Err("expected exactly one Neris Vale placement".into());
    };
    assert_eq!((cell.x, cell.y, cell.floor), (32403, 31051, -7));
    assert!(spawns.sources.iter().any(|source| {
        source.floor == cell.floor
            && source.points.iter().any(|point| {
                (point.x, point.y) == (32402, 31054)
                    && spawns.creatures[point.creature as usize].key == "oteryn:creature.rat"
            })
    }));
    Ok(())
}
