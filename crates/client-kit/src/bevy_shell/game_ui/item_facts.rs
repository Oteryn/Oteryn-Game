//! What the client knows of an item from its definition alone: its picture and its name. The
//! lists of the shop, the stash, the shrine and quick looting carry no more than that.
use super::projection::ItemArtwork;
use crate::bevy_shell::ui::sheet;
use crate::play::PlayLink;
use bevy::prelude::*;
use std::collections::BTreeMap;

/// The names the server has told this session, by definition.
pub type Names = BTreeMap<u32, String>;

pub fn names(link: &PlayLink) -> Names {
    let mut names: Names = link
        .market_panel()
        .details
        .items
        .into_iter()
        .map(|ware| (ware.definition, ware.name))
        .collect();
    link.with_inspected_items(|panel| {
        names.extend(
            panel
                .catalogue
                .iter()
                .map(|(definition, item)| (*definition, item.name.clone())),
        );
    });
    names.retain(|_, name| !name.trim().is_empty());
    names
}

/// The name of an item, or its Tibia number while the session has not named it.
pub fn label(names: &Names, definition: u32) -> String {
    names.get(&definition).cloned().unwrap_or_else(|| {
        PlayLink::definition_key(definition)
            .map_or_else(|| format!("Item #{definition}"), key_label)
    })
}

/// The same for a list that names its items by key.
pub fn key_name(names: &Names, key: &str) -> String {
    PlayLink::key_definition(key)
        .and_then(|definition| names.get(&definition).cloned())
        .unwrap_or_else(|| key_label(key))
}

pub fn key_label(key: &str) -> String {
    if let Some(number) = key.strip_prefix("oteryn:item.tibia.i") {
        return format!("Item {number}");
    }
    key.rsplit('.').next().unwrap_or(key).replace('_', " ")
}

/// A 32 pixel picture that lets the pointer through to what it stands on.
pub fn picture(
    commands: &mut Commands,
    parent: Entity,
    appearance: u16,
    count: u32,
    show_count: bool,
) -> Entity {
    let picture = commands
        .spawn((
            ItemArtwork {
                key: (appearance, count, 0),
                show_count,
            },
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            sheet::styled(
                "item.picture",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(parent).add_child(picture);
    picture
}

/// The appearances of the pictures below an entity.
#[cfg(any(test, feature = "test-support"))]
pub fn pictures_in(app: &App, entity: Entity) -> Vec<u16> {
    let world = app.world();
    let mut found = Vec::new();
    let mut open = vec![entity];
    while let Some(entity) = open.pop() {
        if let Some(artwork) = world.get::<ItemArtwork>(entity) {
            found.push(artwork.key.0);
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_definition_leads_to_the_picture_and_a_readable_label() {
        let coin = PlayLink::key_definition("oteryn:item.tibia.i3031");
        assert_eq!(coin.and_then(PlayLink::definition_appearance), Some(3031));
        assert_eq!(
            coin.map(|coin| label(&Names::new(), coin)).as_deref(),
            Some("Item 3031")
        );
        assert_eq!(
            key_label("oteryn:item.weapon.club.war_hammer"),
            "war hammer"
        );
        assert_eq!(PlayLink::definition_appearance(0), None);
        assert_eq!(PlayLink::definition_appearance(u32::MAX), None);
    }
}
