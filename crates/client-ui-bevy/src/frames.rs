//! Fixed-width source crops. Bevy 0.20.1's Sliced mode scales borders down
//! with min(target/source), even when max_corner_scale=1. Tiled crops do not.
use bevy::{
    prelude::*,
    ui::{ComputedNode, VisualBox, widget::NodeImageMode},
};

/// Left/top/right/bottom source-pixel insets. The parent ImageNode holds the
/// source handle (including a button's current up/down state), not a drawn quad.
#[derive(Component, Clone, Copy)]
pub struct Frame {
    pub insets: [f32; 4],
}

/// Optional solid palette for themed UI frames. The original source handle stays
/// on the frame, including its pressed state and private-skin fallback.
#[derive(Component, Clone, Copy, PartialEq)]
pub struct FramePalette {
    pub fill: Color,
    pub highlight: Color,
    pub shadow: Color,
    pub ink: Color,
    pub muted_ink: Color,
}

impl FramePalette {
    fn piece(self, index: usize) -> ImageNode {
        let color = match index {
            0..=3 => self.highlight,
            4 => self.fill,
            _ => self.shadow,
        };
        // Auto preserves a square aspect ratio, leaving gaps in rectangular slices.
        ImageNode {
            image_mode: NodeImageMode::Stretch,
            ..ImageNode::solid_color(color)
        }
    }
}

/// Insets remain fixed when shrinking a large skin to a small control. Supply
/// a full image; crop/atlas/flipping on the source-holder node are not supported.
pub fn frame(image: Handle<Image>, insets: [f32; 4]) -> impl Bundle {
    (
        Frame { insets },
        ImageNode {
            image,
            color: Color::NONE,
            visual_box: VisualBox::BorderBox,
            // The hidden source must not contribute intrinsic image sizing.
            image_mode: NodeImageMode::Stretch,
            ..default()
        },
    )
}

/// Override only the centre tile, leaving the skin's four edges and corners intact.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct FrameFill(pub Color);

#[derive(PartialEq)]
struct Stamp {
    fill: Option<FrameFill>,
    brightness: u8,
    source: AssetId<Image>,
    source_size: Vec2,
    palette: Option<FramePalette>,
    target: Vec2,
    border_origin: Vec2,
    insets: [f32; 4],
}

#[derive(Component)]
pub(super) struct Pieces {
    entities: [Entity; 9],
    stamp: Option<Stamp>,
}

type FrameParts = (
    Entity,
    &'static Frame,
    &'static ComputedNode,
    &'static mut ImageNode,
    Option<&'static mut Pieces>,
    Option<&'static FramePalette>,
    // ButtonState alone has only optional fields and matches every panel.
    Option<(&'static super::ButtonImages, super::ButtonState)>,
    Option<&'static FrameFill>,
);
type PieceParts = (
    &'static mut Node,
    &'static mut ImageNode,
    &'static mut Visibility,
);

// Nine entities per live frame, reused on source/size changes and recursively
// despawned with their owner. No generated textures or size-keyed cache.
pub(super) fn project(
    mut commands: Commands,
    assets: Res<Assets<Image>>,
    mut frames: Query<FrameParts>,
    mut pieces: Query<PieceParts, Without<Frame>>,
) {
    for (entity, frame, computed, mut image, mut state, palette, button, fill) in &mut frames {
        if image.color != Color::NONE {
            image.color = Color::NONE;
        }
        let source_size = assets.get(&image.image).map(Image::size_f32).or_else(|| {
            palette.map(|_| {
                let [left, top, right, bottom] = frame.insets;
                Vec2::new(left + right + 1., top + bottom + 1.)
            })
        });
        let Some(source_size) = source_size else {
            if let Some(state) = state.as_mut() {
                state.stamp = None;
                for child in state.entities {
                    if let Ok((_, _, mut visible)) = pieces.get_mut(child) {
                        *visible = Visibility::Hidden;
                    }
                }
            }
            continue;
        };
        // A button that only waits for the server keeps its look.
        let button = button.map(
            |(_, (hover, pressed, checked, disabled, palette, waiting))| {
                (hover, pressed, checked, disabled && !waiting, palette)
            },
        );
        let brightness = match button {
            Some((_, _, _, true, None)) => 172,
            Some((Some(hover), false, false, false, None)) if hover.get() => 255,
            Some((_, false, false, false, None)) => 230,
            _ => 255,
        };
        let stamp = Stamp {
            fill: fill.copied(),
            brightness,
            source: image.image.id(),
            source_size,
            palette: palette.copied(),
            target: computed.size * computed.inverse_scale_factor,
            // Absolute children are positioned from the parent's padding box.
            // Subtract its border to cover the complete BorderBox, not ContentBox.
            border_origin: computed.border.min_inset * computed.inverse_scale_factor,
            insets: frame.insets,
        };
        if !stamp.target.is_finite()
            || !stamp.target.cmpgt(Vec2::ZERO).all()
            || frame.insets.iter().any(|v| !v.is_finite() || *v < 0.)
        {
            continue;
        }
        if state
            .as_ref()
            .is_some_and(|s| s.stamp.as_ref() == Some(&stamp))
        {
            continue;
        }
        let geometry = geometry(&stamp);
        let piece = |index: usize| {
            if index == 4
                && let Some(fill) = fill
            {
                return ImageNode {
                    image_mode: NodeImageMode::Stretch,
                    ..ImageNode::solid_color(fill.0)
                };
            }
            palette.map_or_else(
                || {
                    let mut tile = crop(image.image.clone(), geometry[index].1);
                    tile.color = Color::srgb_u8(brightness, brightness, brightness);
                    tile
                },
                |p| p.piece(index),
            )
        };
        if let Some(state) = state.as_mut() {
            for (index, child) in state.entities.iter().enumerate() {
                if let Ok((mut node, mut child_image, mut visible)) = pieces.get_mut(*child) {
                    *node = geometry[index].0.clone();
                    *child_image = piece(index);
                    *visible = Visibility::Inherited;
                }
            }
            state.stamp = Some(stamp);
        } else {
            let entities = std::array::from_fn(|index| {
                commands
                    .spawn((
                        geometry[index].0.clone(),
                        piece(index),
                        Pickable::IGNORE,
                        ZIndex(-1),
                    ))
                    .id()
            });
            commands
                .entity(entity)
                .add_children(&entities)
                .insert(Pieces {
                    entities,
                    stamp: Some(stamp),
                });
        }
    }
}

/// A window or a section that empties itself for its next content takes the pieces of its frame
/// along. They come back before the layout, so no picture shows the content without its frame.
pub(super) fn regrow(
    mut commands: Commands,
    mut frames: Query<(Entity, &mut Pieces, Option<&Children>), With<Frame>>,
) {
    for (entity, mut pieces, children) in &mut frames {
        let first = pieces.entities[0];
        if children.is_some_and(|children| children.contains(&first)) {
            continue;
        }
        for piece in pieces.entities {
            if let Ok(mut piece) = commands.get_entity(piece) {
                piece.try_despawn();
            }
        }
        // `project` gives them their pictures after the layout.
        let nodes = pieces
            .stamp
            .take()
            .map(|stamp| geometry(&stamp).map(|(node, _)| node));
        pieces.entities = std::array::from_fn(|index| {
            let node = nodes
                .as_ref()
                .and_then(|nodes| nodes.get(index))
                .cloned()
                .unwrap_or_default();
            commands
                .spawn((node, ImageNode::default(), Pickable::IGNORE, ZIndex(-1)))
                .id()
        });
        commands.entity(entity).add_children(&pieces.entities);
    }
}

fn crop(image: Handle<Image>, rect: Rect) -> ImageNode {
    ImageNode {
        image,
        rect: Some(rect),
        visual_box: VisualBox::BorderBox,
        image_mode: NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: 1.,
        },
        ..default()
    }
}

fn geometry(stamp: &Stamp) -> [(Node, Rect); 9] {
    let [left, top, right, bottom] = stamp.insets;
    let source = stamp.source_size;
    let target = stamp.target;
    // A too-small target clips an edge rather than reducing it to subpixels.
    let l = left.min(target.x);
    let t = top.min(target.y);
    let r = right.min(target.x - l);
    let b = bottom.min(target.y - t);
    let xs = [0., left, source.x - right, source.x];
    let ys = [0., top, source.y - bottom, source.y];
    let xt = [0., l, target.x - r, target.x];
    let yt = [0., t, target.y - b, target.y];
    std::array::from_fn(|index| {
        let col = index % 3;
        let row = index / 3;
        let width = xt[col + 1] - xt[col];
        let height = yt[row + 1] - yt[row];
        let valid = width > 0. && height > 0. && xs[col + 1] > xs[col] && ys[row + 1] > ys[row];
        (
            Node {
                position_type: PositionType::Absolute,
                left: px(xt[col] - stamp.border_origin.x),
                top: px(yt[row] - stamp.border_origin.y),
                width: px(width),
                height: px(height),
                display: if valid { Display::Flex } else { Display::None },
                ..default()
            },
            Rect::new(xs[col], ys[row], xs[col + 1], ys[row + 1]),
        )
    })
}

#[test]
fn only_button_frames_receive_the_idle_tint() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .add_systems(Update, project);
    let handle = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::default());
    let root = app
        .world_mut()
        .spawn((
            frame(handle.clone(), [0.; 4]),
            ComputedNode {
                size: Vec2::splat(24.),
                inverse_scale_factor: 1.,
                ..default()
            },
        ))
        .id();
    app.update();
    let centre = app.world().get::<Pieces>(root).ok_or("pieces")?.entities[4];
    let tint = |app: &App| {
        app.world()
            .get::<ImageNode>(centre)
            .map(|image| image.color)
    };
    assert_eq!(tint(&app), Some(Color::srgb_u8(255, 255, 255)));
    app.world_mut()
        .entity_mut(root)
        .insert(super::ButtonImages {
            up: handle.clone(),
            down: handle,
        });
    app.update();
    assert_eq!(tint(&app), Some(Color::srgb_u8(230, 230, 230)));
    app.world_mut()
        .entity_mut(root)
        .remove::<super::ButtonImages>();
    app.update();
    assert_eq!(tint(&app), Some(Color::srgb_u8(255, 255, 255)));
    Ok(())
}

#[test]
fn an_emptied_window_gets_its_frame_back_in_the_same_update()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .add_systems(Update, (regrow, project).chain());
    let handle = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::default());
    let root = app
        .world_mut()
        .spawn((
            frame(handle.clone(), [0.; 4]),
            ComputedNode {
                size: Vec2::splat(24.),
                inverse_scale_factor: 1.,
                ..default()
            },
        ))
        .id();
    app.update();
    let drawn = |app: &App| -> Option<Vec<(Node, AssetId<Image>)>> {
        let pieces = app.world().get::<Pieces>(root)?;
        let children = app.world().get::<Children>(root)?;
        pieces
            .entities
            .iter()
            .filter(|piece| children.contains(piece))
            .map(|piece| {
                let node = app.world().get::<Node>(*piece)?.clone();
                Some((node, app.world().get::<ImageNode>(*piece)?.image.id()))
            })
            .collect()
    };
    let before = drawn(&app).ok_or("the frame")?;
    assert_eq!(before.len(), 9);
    assert!(before.iter().all(|(_, image)| *image == handle.id()));
    // Once with the children gone, once with the pieces only taken out of the window.
    app.world_mut().entity_mut(root).despawn_children();
    app.update();
    assert_eq!(drawn(&app), Some(before.clone()));
    let old = app.world().get::<Pieces>(root).ok_or("pieces")?.entities;
    app.world_mut().entity_mut(root).detach_children(&old);
    app.update();
    assert_eq!(drawn(&app), Some(before));
    assert!(
        old.iter()
            .all(|piece| app.world().get_entity(*piece).is_err())
    );
    Ok(())
}

#[test]
fn live_fill_only_replaces_the_middle_piece_and_restores_it()
-> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .add_systems(Update, project);
    let palette = FramePalette {
        fill: Color::srgb_u8(27, 30, 37),
        highlight: Color::WHITE,
        shadow: Color::BLACK,
        ink: Color::WHITE,
        muted_ink: Color::BLACK,
    };
    let root = app
        .world_mut()
        .spawn((
            frame(Handle::default(), [1.; 4]),
            palette,
            ComputedNode {
                size: Vec2::new(176., 100.),
                inverse_scale_factor: 1.,
                ..default()
            },
        ))
        .id();
    app.update();
    let ids = app.world().get::<Pieces>(root).ok_or("pieces")?.entities;
    let colours =
        |app: &App| ids.map(|id| app.world().get::<ImageNode>(id).map(|image| image.color));
    let before = colours(&app);
    assert_eq!(before[4], Some(palette.fill));
    let grey = Color::srgb_u8(73, 73, 73);
    app.world_mut().entity_mut(root).insert(FrameFill(grey));
    app.update();
    let mut expected = before;
    expected[4] = Some(grey);
    assert_eq!(colours(&app), expected);
    app.world_mut().entity_mut(root).remove::<FrameFill>();
    app.update();
    assert_eq!(colours(&app), before);
    Ok(())
}
