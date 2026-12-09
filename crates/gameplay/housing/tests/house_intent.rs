use oteryn_gameplay_domain::domain::WorldId;
use oteryn_gameplay_housing::house_interior::{HouseCharacterSource, HouseItemAction};
use oteryn_gameplay_housing::house_scope_handoff::HouseId;

#[test]
fn house_item_intents_emit_the_persisted_shape_and_source_codes() {
    for (source, code) in [
        (
            HouseCharacterSource::Inventory {
                parent: [1; 16],
                ordinal: 2,
            },
            1,
        ),
        (HouseCharacterSource::ContainerSlot, 2),
        (HouseCharacterSource::Equipment { slot: 3 }, 3),
    ] {
        let action = HouseItemAction::Place {
            source,
            position: vec![4],
        };
        assert_eq!((action.shape(), action.source_kind()), (5, code));
    }

    let take = HouseItemAction::Take {
        placement: [1; 16],
        provenance_revision: 2,
    };
    let move_tile = HouseItemAction::TileMove {
        placement: [1; 16],
        provenance_revision: 2,
        position: vec![4],
    };
    assert_eq!((take.shape(), take.source_kind()), (6, 4));
    assert_eq!((move_tile.shape(), move_tile.source_kind()), (7, 4));
}

#[test]
fn house_identity_retains_the_world_and_exact_content_key() -> Result<(), String> {
    let mut bytes = [0; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    let world = WorldId::from_bytes(bytes).map_err(|error| format!("{error:?}"))?;
    let key = "oteryn:content.house.thais_2";
    let house = HouseId::new(world, key).ok_or("valid house key was rejected")?;
    assert_eq!(house.world_id(), world);
    assert_eq!(house.house_key(), key);
    Ok(())
}
