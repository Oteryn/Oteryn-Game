use oteryn_client_domain::{ClientEntityRef, ClientWorldProjection, EntityProjection, Position};
use oteryn_foundation::ClientSessionEpoch;

#[test]
fn a_new_projection_starts_empty_at_revision_zero_in_its_session() {
    let epoch = ClientSessionEpoch::new(37);
    let projection = ClientWorldProjection::empty(epoch);

    assert_eq!(projection.session_epoch, epoch);
    assert_eq!(projection.revision, 0);
    assert!(projection.entities.is_empty());
}

#[test]
fn entity_references_keep_distinct_entities_addressable() {
    let mut projection = ClientWorldProjection::empty(ClientSessionEpoch::new(37));
    for (id, name) in [(1, "Rat"), (1 + (1_u64 << 32), "Wolf")] {
        let entity_ref = ClientEntityRef::new(id);
        projection.entities.insert(
            entity_ref,
            EntityProjection {
                entity_ref,
                position: Position {
                    x: 0,
                    y: 0,
                    floor: 0,
                },
                display_name: name.to_owned(),
            },
        );
    }

    assert_eq!(projection.entities.len(), 2);
    let name = |id| {
        projection
            .entities
            .get(&ClientEntityRef::new(id))
            .map(|entity| entity.display_name.as_str())
    };
    assert_eq!(name(1), Some("Rat"));
    assert_eq!(name(1 + (1_u64 << 32)), Some("Wolf"));
    assert_eq!(name(2), None);
}
