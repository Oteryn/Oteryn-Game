use super::*;

#[test]
fn m38_zarifan_contact_is_admitted_at_its_source_anchor() -> TestResult {
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let (x, y, z) = (33040, 32484, 11);
    let key = "oteryn:npc.zarifan";
    // An Idol's source contact stands on an Item that Crystal still classifies as solid.
    let (idol_key, idol_cell) = ("oteryn:npc.an_idol", (32398, 32509, 7));
    let project = oteryn_world_bundle_compiler::source::project_regions(
        root,
        &[(x / 256, y / 256), (idol_cell.0 / 256, idol_cell.1 / 256)],
    )?;
    let (resolver, palette) = oteryn_world_bundle_compiler::source::registry(root, &project)?;
    assert!(
        project
            .families
            .npc_placements
            .iter()
            .any(|p| p.npc == key && p.cell == (x, y, z)),
        "M38 Zarifan source placement is not published"
    );
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: oteryn_world_bundle_compiler::source::world_extent(root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (spawns, _) = realize_spawns(&input, &resolver)?;
    let (npcs, report) = realize_npcs(&input, &resolver, &spawns)?;
    let zarifan = npcs.npcs.iter().find(|npc| npc.key == key);
    assert!(
        zarifan.is_some(),
        "Zarifan anchor refused: {:?}",
        report
            .held
            .iter()
            .filter(|held| held.npc == key)
            .collect::<Vec<_>>()
    );
    let placements = &zarifan.ok_or("admitted Zarifan contact")?.placements;
    assert_eq!(placements.len(), 1);
    assert_eq!(
        (placements[0].x, placements[0].y, placements[0].floor),
        (x, y, -(z as i8))
    );
    let mut ordinary_families = project.families.clone();
    ordinary_families.npc_block_solid_contacts.clear();
    let ordinary = Input {
        families: &ordinary_families,
        ..input
    };
    // The Crystal collision table (`terrain/crystal-item-collision.bin`) classifies the
    // anchor's unprofiled Item as not solid, so ordinary rules admit the contact as well.
    let (ordinary_npcs, report) = realize_npcs(&ordinary, &resolver, &spawns)?;
    assert!(ordinary_npcs.npcs.iter().any(|npc| npc.key == key));
    assert!(!report.held.iter().any(|held| held.npc == key));
    // The reviewed solid contact still admits a placement on a solid source object.
    assert!(npcs.npcs.iter().any(|npc| npc.key == idol_key));
    assert!(!ordinary_npcs.npcs.iter().any(|npc| npc.key == idol_key));
    assert!(report.held.iter().any(|held| held.npc == idol_key
        && held.cell == idol_cell
        && held.reason == oteryn_world_bundle_compiler::compile::HoldReason::BlockSolid));
    Ok(())
}
