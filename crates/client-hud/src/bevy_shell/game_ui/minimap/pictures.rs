//! The marks and the cross of the player on the minimap from the player's own pictures, laid over
//! the small ones that the map itself draws.
use super::*;
use crate::bevy_shell::local_art::{Art, LocalArt, controls::MAP_MARKS};

const PLAYER: Art = Art::new("images/automap-crosshair-light.png", 6, 6);

/// One picture on the map: its cell in the file and its left and top pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    art: Art,
    cell: [f32; 2],
    at: [i32; 2],
}
/// The layer of the pictures with what it shows.
#[derive(Component, Default)]
pub(super) struct Layer(Vec<Shown>);

pub(super) fn spawn(commands: &mut Commands, viewport: Entity) {
    commands.spawn((
        Name::new("Minimap pictures"),
        Layer::default(),
        Scaled {
            width: Some(SIZE.x as f32),
            height: Some(SIZE.y as f32),
            ..default()
        },
        sheet::styled_as("minimap.map", whole_map()),
        Pickable::IGNORE,
        ChildOf(viewport),
    ));
}

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut layers: Query<(Entity, &mut Layer)>,
) {
    let (Some(play), Some(mut local), Some(mut images)) = (&owner.play, local, images) else {
        return;
    };
    let (marks, own) = play.view.minimap_icons();
    let mut now: Vec<Shown> = marks
        .into_iter()
        .map(|(id, [left, top])| Shown {
            art: MAP_MARKS,
            cell: [f32::from(id) * 11., 11.],
            // The middle of the 11 pixels lies over the middle of the 4 pixels of the map.
            at: [left - 4, top - 4],
        })
        .collect();
    now.extend(own.map(|[left, top]| Shown {
        art: PLAYER,
        cell: [0., 6.],
        at: [left - 1, top - 1],
    }));
    for (layer, mut shown) in &mut layers {
        if shown.0 == now {
            continue;
        }
        commands.entity(layer).despawn_children();
        for Shown { art, cell, at } in &now {
            let Some(picture) = local.get(&mut images, *art) else {
                continue;
            };
            let [x, side] = *cell;
            // Shares of the map follow the zoom of a floating minimap.
            let share = |value: f32, of: u32| percent(value / of as f32 * 100.);
            commands.spawn((
                ImageNode {
                    rect: Some(Rect::new(x, 0., x + side, side)),
                    ..ImageNode::new(picture)
                },
                sheet::styled(
                    "minimap.map.picture",
                    Node {
                        left: share(at[0] as f32, SIZE.x),
                        top: share(at[1] as f32, SIZE.y),
                        width: share(side, SIZE.x),
                        height: share(side, SIZE.y),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                ChildOf(layer),
            ));
        }
        shown.0.clone_from(&now);
    }
}
