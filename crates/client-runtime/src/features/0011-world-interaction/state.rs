//! Revalidate popup selections against the session stores at dispatch, not the held UI frame.
use super::{Command, Target};
use oteryn_session::{
    EntityDetail, Session, SessionStream,
    world_map::{MapOrigin, MapViewHeader},
};

pub(super) fn current<S: SessionStream>(
    session: &Session<S>,
    command: &Command,
    raw_wire: bool,
) -> bool {
    if matches!(
        command.action,
        super::Action::UseOn(_) | super::Action::UseDefinitionOn(_)
    ) {
        if matches!(command.action, super::Action::UseOn(source) if !item_current(session, source))
        {
            return false;
        }
        if command.selection.is_none() {
            return match command.target {
                Target::Item(handle) => inventory_or_container_has(session, handle),
                // Party rows bind the visible player, independently of its tile.
                Target::Creature(reference) => session.world_entities().is_some_and(|entities| {
                    entities.get(&reference).is_some_and(|entity| {
                        entity.kind == oteryn_session::EntityKind::Player
                            && live_actor(entity.detail)
                            && entities.iter().any(|own| {
                                own.entity.identity == *entities.own_identity()
                                    && own.position.floor == entity.position.floor
                            })
                    })
                }),
                _ => false,
            };
        }
    }
    let Some(selection) = &command.selection else {
        if matches!(
            (&command.target, command.action),
            (Target::Definition(_), super::Action::Use)
        ) {
            return true;
        }
        return matches!(
            (command.action, &command.target),
            (super::Action::Use | super::Action::Look | super::Action::Open, Target::Item(handle))
                if inventory_or_container_has(session, *handle)
        );
    };
    let map = session.world_map_snapshot();
    if let Some(binding) = selection.binding
        && map.as_ref().map(|map| {
            (
                map.header.content_generation,
                map.header.bundle_digest,
                map.header.reset_epoch,
            )
        }) != Some(binding)
    {
        return false;
    }
    if let Target::Position(position) = command.target {
        return position == selection.position
            && map.is_some_and(|map| map.tiles.iter().any(|tile| tile.position == position));
    }
    let spatial_position = if raw_wire {
        super::wire_floor(selection.position)
    } else {
        selection.position
    };
    if let Target::Creature(reference) = command.target {
        return session.world_entities().is_some_and(|entities| {
            entities.iter().any(|entity| {
                (entity.entity.identity != *entities.own_identity()
                    || matches!(
                        command.action,
                        super::Action::UseOn(_)
                            | super::Action::UseDefinitionOn(_)
                            | super::Action::Look
                    ))
                    && entity.entity == reference
                    // The own character may be a step ahead of the server's last word.
                    && (entity.position == spatial_position
                        || command.action == super::Action::Look
                            && entity.entity.identity == *entities.own_identity())
                    && live_actor(entity.detail)
            })
        });
    }
    if let Some(map) = map {
        let found = map
            .tiles
            .iter()
            .filter(|tile| tile.position == selection.position)
            .flat_map(|tile| tile.items.iter())
            .any(|item| match (&command.target, item.origin) {
                (Target::Item(handle), MapOrigin::Handle(current)) => *handle == current,
                (
                    Target::Object(object),
                    MapOrigin::BaseOrdinal {
                        ordinal,
                        object_revision,
                    },
                ) => {
                    object.expected_revision == object_revision
                        && placement(map.header, selection.position, ordinal).as_ref()
                            == Some(&object.placement)
                }
                _ => false,
            });
        if found {
            return true;
        }
    }
    session.world_entities().is_some_and(|entities| entities.iter().any(|entity| {
        entity.position == spatial_position && matches!((&command.target, entity.detail), (Target::Item(handle), EntityDetail::Object { item_handle: Some(current), .. } | EntityDetail::ObjectWithAppearance { item_handle: Some(current), .. }) if *handle == current)
    }))
}
fn live_actor(detail: EntityDetail) -> bool {
    matches!(
        detail,
        EntityDetail::Actor {
            health_percent: 1..=100,
            ..
        } | EntityDetail::ActorWithIcons {
            health_percent: 1..=100,
            ..
        }
    )
}
fn placement(
    header: MapViewHeader,
    position: oteryn_session::ActorPosition,
    ordinal: u8,
) -> Option<Vec<u8>> {
    let x = u16::try_from(position.x).ok()?;
    let y = u16::try_from(position.y).ok()?;
    let z = u8::try_from(position.floor).ok()?;
    let key =
        (u64::from(x) << 32) | (u64::from(y) << 16) | (u64::from(z) << 8) | u64::from(ordinal);
    let mut placement = header.bundle_digest.to_vec();
    placement.extend(key.to_be_bytes());
    Some(placement)
}

pub(super) fn carried_item<S: SessionStream>(
    session: &Session<S>,
    handle: oteryn_session::ItemHandle,
) -> Option<oteryn_session::ItemEntry> {
    session
        .inventory()
        .into_iter()
        .flat_map(|inventory| inventory.entries.iter())
        .chain(
            session
                .container_views()
                .into_iter()
                .flat_map(|containers| &containers.views)
                .flat_map(|view| &view.entries),
        )
        .find(|item| item.handle == handle)
        .copied()
}

fn inventory_or_container_has<S: SessionStream>(
    session: &Session<S>,
    handle: oteryn_session::ItemHandle,
) -> bool {
    session.inventory().is_some_and(|inventory| {
        inventory
            .main_backpack
            .iter()
            .chain(&inventory.entries)
            .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
            .any(|item| item.handle == handle)
    }) || session
        .open_container()
        .is_some_and(|corpse| corpse.entries.iter().any(|item| item.handle == handle))
        || session.container_views().is_some_and(|containers| {
            containers.views.iter().any(|view| {
                view.container_handle == handle
                    || view.entries.iter().any(|item| item.handle == handle)
            })
        })
}
pub fn item_current<S: SessionStream>(
    session: &Session<S>,
    handle: oteryn_session::ItemHandle,
) -> bool {
    inventory_or_container_has(session, handle)
        || session.world_map_snapshot().is_some_and(|map| map.tiles.iter().flat_map(|tile| &tile.items).any(|item| item.origin == MapOrigin::Handle(handle)))
        || session.world_entities().is_some_and(|entities| entities.iter().any(|entity| matches!(entity.detail, EntityDetail::Object { item_handle: Some(current), .. } | EntityDetail::ObjectWithAppearance { item_handle: Some(current), .. } if current == handle)))
}
