use super::super::extensions::{Banner, NameFeedback};
use super::*;
use oteryn_client_runtime::cui3::store::browse::Banners;

pub(super) fn banner(commands: &mut Commands, skin: &Skins, parent: Entity, banners: &Banners) {
    let caption = label(commands, skin, parent, "");
    let image = commands
        .spawn((
            ImageNode::default(),
            Node {
                display: Display::None,
                width: px(330.),
                aspect_ratio: Some(3.),
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(image);
    commands
        .entity(caption)
        .try_insert(Banner::new(banners.clone(), image));
}

pub(super) fn name_change(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    key: Key,
    name: &str,
    ready: bool,
) {
    field(commands, skin, parent, 4, "New character name", name);
    button(
        commands,
        skin,
        parent,
        key,
        Kind::ValidateName,
        "Check name",
        ready,
    );
    let entity = label(commands, skin, parent, "");
    commands.entity(entity).try_insert(NameFeedback);
}
