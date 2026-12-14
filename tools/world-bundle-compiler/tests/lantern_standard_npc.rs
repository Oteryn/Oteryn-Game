//! Check the Oteryn-authored contact against the same B3 and NPC owners used to publish the World.
use oteryn_world_bundle_compiler::{
    bundle::{BuildClass, Identity},
    compile::{Input, realize_npcs, realize_spawns},
    source,
};
use std::error::Error;

#[test]
fn lantern_standard_contact_is_realized_on_the_native_yard() -> Result<(), Box<dyn Error>> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (x, y, floor) = (32559, 32489, -7);
    let project = source::project_regions(&root, &[(x / 256, y / 256)])?;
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
    let key = "oteryn:npc.zella_fenwick";
    let npc = table
        .npcs
        .iter()
        .find(|npc| npc.key == key)
        .ok_or_else(|| {
            format!(
                "Lantern Standard contact not realized: {:?}",
                report.held.iter().find(|row| row.npc == key)
            )
        })?;
    assert_eq!(npc.placements.len(), 1);
    let cell = &npc.placements[0];
    assert_eq!((cell.x, cell.y, cell.floor), (x, y, floor));
    Ok(())
}
