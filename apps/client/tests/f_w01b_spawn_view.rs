use oteryn_client::play::{PlayView, Pushed, play_channel};
use oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta;
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

// Domain 1, delta type 2, with the observer at (100, 200, 7).
// The same slot is first visible at generation 1, leaves, then enters at generation 2.
const HEADER: &[u8] = b"\x0a\x20\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x01\x12\x08\x08\xc8\x01\x10\x90\x03\x18\x0e";
const ENTER: &[u8] = b"\x1a\x24\x08\x02\x12\x10\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x18\x01\x22\x08\x08\xca\x01\x10\x90\x03\x18\x0e\x28\x03\x38\x64";
const LEAVE: &[u8] =
    b"\x2a\x14\x0a\x10\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x08\x10\x01";

#[test]
fn f_w01b_creature_leave_clears_selection_and_successor_is_selectable()
-> Result<(), Box<dyn std::error::Error>> {
    let own = TileCoord::new(100, 200);
    let den = TileCoord::new(101, 200);
    let mut view = PlayView::new(own, 7, &[])?;
    let (link, _, _) = play_channel();
    let previous = EntityRef {
        identity: [8; 16],
        generation: 1,
    };
    let successor = EntityRef {
        generation: 2,
        ..previous
    };
    let first = decode_world_spatial_entities_delta(&[HEADER, ENTER].concat())
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(first.enter.len(), 1);
    assert_eq!(first.enter[0].entity, previous);
    view.apply_pushed(&Pushed {
        entities: Some(first.enter),
        ..Pushed::default()
    })?;
    view.click(den)?;
    assert_eq!(
        view.scene().target().and_then(|target| target.entity),
        Some(previous)
    );

    let death = decode_world_spatial_entities_delta(&[HEADER, LEAVE].concat())
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(death.leave, [previous]);
    assert!(death.enter.is_empty());
    view.apply_pushed(&Pushed {
        entities: Some(death.enter),
        ..Pushed::default()
    })?;
    assert!(view.scene().target().is_none());
    assert_eq!(view.attack_context(den, &link), None);

    let mut entry = ENTER.to_vec();
    entry[23] = 2;
    let spawn = decode_world_spatial_entities_delta(&[HEADER, &entry].concat())
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(spawn.enter.len(), 1);
    assert_eq!(spawn.enter[0].entity, successor);
    view.apply_pushed(&Pushed {
        entities: Some(spawn.enter),
        ..Pushed::default()
    })?;
    assert!(view.scene().target().is_none());
    assert_eq!(view.attack_context(den, &link), Some(false));
    view.click(den)?;
    assert_eq!(
        view.scene().target().and_then(|target| target.entity),
        Some(successor)
    );
    Ok(())
}
