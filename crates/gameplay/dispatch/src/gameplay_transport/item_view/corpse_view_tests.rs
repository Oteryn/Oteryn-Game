use super::*;

fn observe(contents: Vec<ViewItem>) -> ItemTargetObservation {
    let position = ActorPosition {
        x: 10,
        y: 10,
        floor: 7,
    };
    ItemTargetObservation {
        actor: position,
        target: UseItemTarget::Corpse { position, contents },
    }
}

#[test]
fn refused_corpse_open_keeps_the_previous_view_and_handles() -> Result<(), ItemViewError> {
    let first = ItemKey::Entity([7; ENTITY_IDENTITY_BYTES]);
    let second = ItemKey::Entity([8; ENTITY_IDENTITY_BYTES]);
    let mut view = SessionItemView::resume(ItemViewContinuity {
        container_revision: u64::MAX - 1,
        ..ItemViewContinuity::default()
    });
    assert_eq!(view.open(first, observe(Vec::new()))?.0, OpenDecision::Open);
    let first_handle = view.table().handle(&first).ok_or(ItemViewError::Encode)?;
    let before = view.continuity();

    assert_eq!(
        view.open(second, observe(Vec::new())),
        Err(ItemViewError::Exhausted)
    );
    assert_eq!(view.continuity(), before);
    assert_eq!(view.resolve(first_handle), Some(first));
    assert_eq!(view.table().handle(&second), None);
    Ok(())
}

#[test]
fn refused_corpse_open_with_invalid_payload_restores_handles() -> Result<(), ItemViewError> {
    let first = ItemKey::Entity([7; ENTITY_IDENTITY_BYTES]);
    let second = ItemKey::Entity([8; ENTITY_IDENTITY_BYTES]);
    let item = ViewItem {
        appearance_id: 0,
        key: ItemKey::Instance([5; 16]),
        item_definition_ref: NonZeroU32::MIN,
        count: NonZeroU32::MIN,
        sub_type: 0,
    };
    let mut view = SessionItemView::resume(ItemViewContinuity::default());
    assert_eq!(view.open(first, observe(vec![item]))?.0, OpenDecision::Open);
    let first_handle = view.table().handle(&first).ok_or(ItemViewError::Encode)?;
    let item_handle = view
        .table()
        .handle(&item.key)
        .ok_or(ItemViewError::Encode)?;
    let before = view.continuity();
    let repeated = ViewItem {
        key: ItemKey::Instance([6; 16]),
        ..item
    };

    assert_eq!(
        view.open(second, observe(vec![repeated, repeated])),
        Err(ItemViewError::Encode)
    );
    assert_eq!(view.continuity(), before);
    assert_eq!(view.resolve(first_handle), Some(first));
    assert_eq!(view.resolve(item_handle), Some(item.key));
    assert_eq!(view.table().handle(&second), None);
    assert_eq!(view.table().handle(&repeated.key), None);
    Ok(())
}
