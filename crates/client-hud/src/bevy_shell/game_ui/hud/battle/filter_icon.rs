//! A filter has a constant hit target and a separate, non-interactive icon.
use crate::bevy_shell::ui::sheet;
use bevy::prelude::*;

pub fn spawn(
    commands: &mut Commands,
    key: &str,
    handle: &Handle<Image>,
    size: UVec2,
    edge: f32,
) -> Entity {
    let icon = commands
        .spawn((
            Pickable::IGNORE,
            ImageNode::new(handle.clone()),
            sheet::styled(
                "battle.filters.icon",
                Node {
                    width: px(size.x as f32),
                    height: px(size.y as f32),
                    // OTUI rounds the leading inset down when the spare width is odd.
                    margin: UiRect::right(px((size.x % 2) as f32)),
                    max_width: percent(100.),
                    max_height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .spawn((
            Name::new(key.to_owned()),
            sheet::background("battle.filters.picture"),
            sheet::styled_as(
                "battle.filters.picture",
                Node {
                    width: px(edge),
                    height: px(edge),
                    flex_shrink: 0.,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .add_child(icon)
        .id()
}

#[test]
fn narrow_icons_leave_the_whole_button_clickable() -> Result<(), &'static str> {
    let mut world = World::new();
    let button = spawn(
        &mut world.commands(),
        "battle-filter-paladin",
        &default(),
        UVec2::new(13, 16),
        20.,
    );
    world.flush();
    let frame = world.get::<Node>(button).ok_or("button node")?;
    assert_eq!((frame.width, frame.height), (px(20.), px(20.)));
    let child = *world
        .get::<Children>(button)
        .and_then(|children| children.first())
        .ok_or("icon")?;
    let icon = world.get::<Node>(child).ok_or("icon node")?;
    assert_eq!((icon.width, icon.height), (px(13.), px(16.)));
    assert_eq!(icon.margin.right, px(1.));
    let picking = world.get::<Pickable>(child).ok_or("icon picking")?;
    assert!(!picking.is_hoverable && !picking.should_block_lower);
    Ok(())
}
