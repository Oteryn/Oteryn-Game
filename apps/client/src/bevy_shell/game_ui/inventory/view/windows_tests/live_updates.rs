//! The slots of an open container window while the server adds, changes and removes items.
use super::*;

const VIEW: u8 = 4;

/// The open bag with these items.
fn bag(entries: Vec<ItemEntry>) -> Result<ContainerViews, Error> {
    Ok(ContainerViews {
        views: vec![ContainerView {
            view_id: VIEW,
            container_handle: 100.try_into()?,
            parent_handle: None,
            capacity: 8,
            entries,
            browse: None,
        }],
    })
}

/// Handle and count of every filled slot of the window, in display order, and its slot number.
/// Each slot must draw the picture of the item it holds.
fn slots(app: &mut App) -> Result<Vec<(usize, u64, u32)>, Error> {
    let world = app.world_mut();
    let grid = world
        .query::<(&Slot, &ChildOf)>()
        .iter(world)
        .find_map(|(slot, parent)| {
            matches!(slot.location, Location::Container { view: VIEW, .. }).then(|| parent.parent())
        })
        .ok_or("container window")?;
    let cells: Vec<Entity> = world
        .get::<Children>(grid)
        .into_iter()
        .flatten()
        .copied()
        .collect();
    assert_eq!(cells.len(), 8, "one slot for each place in the bag");
    let mut filled = Vec::new();
    for (index, cell) in cells.into_iter().enumerate() {
        let slot = world.get::<Slot>(cell).ok_or("slot")?;
        let icons: Vec<_> = world
            .get::<Children>(cell)
            .into_iter()
            .flatten()
            .filter_map(|child| world.get::<ItemIcon>(*child))
            .map(|icon| icon.0)
            .collect();
        assert_eq!(icons, slot.item.into_iter().collect::<Vec<_>>());
        if let Some(item) = slot.item {
            filled.push((index, item.handle.get(), item.count.get()));
        }
    }
    Ok(filled)
}

#[test]
fn an_open_container_follows_an_added_a_changed_and_a_removed_item() -> Result<(), Error> {
    scenario(|| async {
        let sword = item(101)?;
        let coins = ItemEntry {
            count: 10.try_into()?,
            ..item(102)?
        };
        let more_coins = ItemEntry {
            count: 25.try_into()?,
            ..coins
        };
        let rope = item(103)?;
        let (mut app, mut peer, task) =
            fixture(&[], &Default::default(), &bag(vec![sword, coins])?).await?;
        until(&mut app, |app| slot(app, coins).is_some()).await?;
        assert_eq!(slots(&mut app)?, [(0, 101, 1), (1, 102, 10)]);

        for (sequence, entries, shown) in [
            // A new item goes to the front of the bag.
            (
                1,
                vec![rope, sword, coins],
                vec![(0, 103, 1), (1, 101, 1), (2, 102, 10)],
            ),
            (
                2,
                vec![rope, sword, more_coins],
                vec![(0, 103, 1), (1, 101, 1), (2, 102, 25)],
            ),
            (3, vec![rope, more_coins], vec![(0, 103, 1), (1, 102, 25)]),
        ] {
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    wire::container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
                    sequence,
                    sequence + 1,
                    wire::container_tree::DELTA_TYPE_CONTAINER_VIEWS_V1,
                    &tree_bytes(&bag(entries)?)?,
                )?,
            )
            .await?;
            let reached = until(&mut app, |app| {
                slots(app).is_ok_and(|filled| filled == shown)
            })
            .await;
            assert_eq!(slots(&mut app)?, shown, "update {sequence}: {reached:?}");
        }
        task.abort();
        Ok(())
    })
}
