use super::{CellFacts, HoldReason, npc_contact_cell_reason};

fn solid_ground() -> CellFacts {
    CellFacts {
        tile: true,
        ground: Some(true),
        block_solid: true,
        ..CellFacts::default()
    }
}

#[test]
fn solid_contact_permission_changes_only_the_npc_admission() {
    let cell = solid_ground();
    assert_eq!(
        npc_contact_cell_reason(cell, false),
        Some(HoldReason::BlockSolid)
    );
    assert_eq!(npc_contact_cell_reason(cell, true), None);
    assert!(cell.block_solid, "the collision facts remain solid");
}

#[test]
fn explicit_solid_contacts_retain_every_other_terrain_hold() {
    let base = solid_ground();
    let cases = [
        (
            CellFacts {
                tile: false,
                ..base
            },
            HoldReason::NoTile,
        ),
        (
            CellFacts {
                ground: None,
                ..base
            },
            HoldReason::NoGround,
        ),
        (
            CellFacts {
                ground: Some(false),
                ..base
            },
            HoldReason::NotWalkable,
        ),
        (
            CellFacts {
                unclassified: true,
                ..base
            },
            HoldReason::UnclassifiedTerrain,
        ),
        (
            CellFacts {
                floor_change: true,
                ..base
            },
            HoldReason::FloorChange,
        ),
        (
            CellFacts {
                teleport: true,
                ..base
            },
            HoldReason::Teleport,
        ),
        (CellFacts { wall: true, ..base }, HoldReason::Wall),
    ];
    for (cell, expected) in cases {
        assert_eq!(npc_contact_cell_reason(cell, true), Some(expected));
        assert_eq!(npc_contact_cell_reason(cell, false), Some(expected));
    }
}

#[test]
fn feyrist_contacts_publish_the_ghostly_wolf_and_valindara() -> Result<(), crate::Error> {
    use super::{Input, realize_npcs, realize_spawns};
    use crate::{
        bundle::{BuildClass, Identity},
        source,
    };

    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let project = source::project_regions(root, &[(130, 125)])?;
    let (registry, palette) = source::registry(root, &project)?;
    let input = Input {
        regions: &project.regions,
        palette: &palette,
        identity: Identity::default(),
        world: source::world_extent(root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: Vec::new(),
        families: &project.families,
    };
    let (spawns, _) = realize_spawns(&input, &registry)?;
    let (table, report) = realize_npcs(&input, &registry, &spawns)?;
    for (key, cell) in [
        ("oteryn:npc.ghostly_wolf", (33335, 32053, -7)),
        ("oteryn:npc.valindara", (33507, 32223, -7)),
    ] {
        let placements: Vec<_> = table
            .npcs
            .iter()
            .filter(|entry| entry.key == key)
            .flat_map(|entry| entry.placements.iter().map(|p| (p.x, p.y, p.floor)))
            .collect();
        assert_eq!(
            placements,
            [cell],
            "{key} holds: {:?}",
            report
                .held
                .iter()
                .filter(|held| held.npc == key)
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}
