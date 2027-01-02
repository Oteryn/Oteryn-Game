//! The map goes to the subarea that the player picked, in the whole client.
use super::*;

// Both rows lie where the pinned map art covers floor 7.
const QUAYS_BOUNDS: [u16; 4] = [32340, 32200, 32342, 32200];
const WAREHOUSE_BOUNDS: [u16; 4] = [32300, 32150, 32309, 32150];

#[test]
fn the_map_goes_to_the_picked_subarea_after_a_refused_try() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = with_files(size)?;
            harbour(&mut client, 7, QUAYS_BOUNDS, &[QUAYS])?;
            at(&mut client, (32341, 32200), 7)?;

            pick(&mut client, SUBAREA, "Warehouse")?;
            let refused = atlas(&mut client, WAREHOUSE, 7, 0)?;
            respond(&client, &refused, CommandStatus::Rejected, Vec::new());
            // The refused choice goes back, and the map stays where it was.
            client.wait("the refusal", |app| {
                reads(app, NOTICE).contains("Atlas unavailable in this scope")
                    && chosen(app, SUBAREA) == "All subareas"
            })?;
            assert_eq!(chosen(&mut client.app, REGION), "Harbour");
            assert_eq!(state(&client).camera, (32341, 32200));

            pick(&mut client, SUBAREA, "Warehouse")?;
            let warehouse = atlas(&mut client, WAREHOUSE, 7, 0)?;
            let row = tiles(WAREHOUSE, 7, WAREHOUSE_BOUNDS, &[WAREHOUSE; 10])?;
            answer(&client, &warehouse, row);
            at(&mut client, (32304, 32150), 7)?;
            client.wait("the picture of the warehouse", |app| {
                let world = app.world();
                world
                    .resource::<terrain::Cache>()
                    .painted()
                    .is_some_and(|(look, explored, _)| {
                        look.sight.centre == (32304, 32150) && !explored
                    })
                    && chosen(app, SUBAREA) == "Warehouse"
                    && !reads(app, NOTICE).contains("unavailable")
                    && tints(app).len() == 1
            })?;
        }
        Ok(())
    })
}
