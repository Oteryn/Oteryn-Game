//! What `MapView::drawFloor` puts under the pointer: the lit thing and the crosshair of the tile.
//! Both lie over the map and under every panel.
use super::{
    HintState,
    outline::{Lit, Outlined},
};
use crate::{
    bevy_shell::owner::HostOwner,
    map::Draw,
    scene::hover::{Silhouette, silhouette},
};
use bevy::{
    math::Affine2,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
    ui::UiGlobalTransform,
    window::PrimaryWindow,
};

/// Corners in physical pixels of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crosshair {
    pub(super) corner: Vec2,
    pub(super) side: f32,
    /// `crosshair_style` of the preferences.
    pub(super) style: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Highlight {
    pub(super) corner: Vec2,
    /// Physical pixels for one of the source.
    pub(super) zoom: f32,
    pub(super) draws: Vec<Draw>,
}

/// The middle of the mark in physical pixels of the window. While the player walks it moves with
/// every frame, which must not lay the whole interface out again, so it is not in the `Node`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Middle(Vec2);

#[derive(Component)]
pub struct TargetHighlight;
/// The mark of the hovered tile with its pictures, in the order of `PICTURES`.
#[derive(Component)]
pub struct TileCrosshair([Handle<Image>; PICTURES]);

/// The shape that the highlight shows now.
#[derive(Default)]
pub struct Shape {
    of: Option<(u64, Vec<Draw>)>,
    corner: [i32; 2],
    size: [u32; 2],
}

fn picture([width, height]: [u32; 2], rgba: Vec<u8>) -> Image {
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        default(),
    )
}

const SIDE: u32 = 32;
/// The corners at their place, one and two pixels further in, and the full frame.
const PICTURES: usize = 4;
const FULL: usize = 3;

/// Which picture the style shows at this time. The moving corners go in and out again.
fn picture_of(style: u8, milliseconds: u128) -> usize {
    match style {
        1 => FULL,
        2 => [0, 1, 2, 1][(milliseconds / 150 % 4) as usize],
        _ => 0,
    }
}

/// Four blue corners, or a closed blue frame, around two orange arrows.
fn crosshair_rgba(shown: usize) -> Vec<u8> {
    const BLUE: [u8; 4] = [0x00, 0xa2, 0xe8, 0xff];
    const ORANGE: [u8; 4] = [0xff, 0x7f, 0x27, 0xff];
    let corner = |x: u32, y: u32, wide: u32| (y < 2 && x < wide) || (x < 2 && y < 7);
    (0..SIDE * SIDE)
        .flat_map(|at| {
            let (x, y) = (at % SIDE, at / SIDE);
            let (right, below) = (SIDE - 1 - x, SIDE - 1 - y);
            let blue = if shown == FULL {
                x.min(y).min(right).min(below) < 2
            } else {
                // A pixel outside the moved corners wraps to a huge distance and stays empty.
                let inset = shown as u32;
                let [x, y, right, below] = [x, y, right, below].map(|at| at.wrapping_sub(inset));
                corner(x, y, 7)
                    || corner(right, y, 7)
                    || corner(x, below, 6)
                    || corner(right, below, 7)
            };
            let orange = match y {
                12 | 19 => matches!(x, 13 | 18),
                13 | 18 => matches!(x, 12 | 13 | 18 | 19),
                _ => false,
            };
            if blue {
                BLUE
            } else if orange {
                ORANGE
            } else {
                [0; 4]
            }
        })
        .collect()
}

pub fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let hidden = || Node {
        position_type: PositionType::Absolute,
        left: px(0),
        top: px(0),
        display: Display::None,
        ..default()
    };
    commands.spawn((
        TargetHighlight,
        Outlined::default(),
        Middle::default(),
        ImageNode::default(),
        hidden(),
        GlobalZIndex(-2),
        Pickable::IGNORE,
    ));
    let pictures =
        std::array::from_fn(|shown| images.add(picture([SIDE; 2], crosshair_rgba(shown))));
    commands.spawn((
        ImageNode::new(pictures[0].clone()),
        TileCrosshair(pictures),
        Middle::default(),
        hidden(),
        GlobalZIndex(-1),
        Pickable::IGNORE,
    ));
}

/// Shows the node over a rectangle in physical pixels, or hides it.
fn place(node: &mut Mut<Node>, middle: &mut Middle, rect: Option<(Vec2, Vec2)>, factor: f32) {
    let mut next = (**node).clone();
    if let Some((corner, size)) = rect {
        next.display = Display::Flex;
        *middle = Middle(corner + size / 2.);
        next.width = px(size.x / factor);
        next.height = px(size.y / factor);
    } else {
        next.display = Display::None;
    }
    if **node != next {
        **node = next;
    }
}

/// Puts the marks where they belong after the layout, which leaves them in the corner.
pub fn follow(mut marks: Query<(&Middle, &mut UiGlobalTransform)>) {
    for (middle, mut at) in &mut marks {
        // Nothing hangs from a mark, so nobody has to hear that it moved.
        *at.bypass_change_detection() = Affine2::from_translation(middle.0).into();
    }
}

/// How strong the yellow of the lit thing is (`Thing::updatedMarkedColor`).
/// The original mixes colours as they are stored. Here the GPU mixes them as light, where the
/// same share of yellow hides a dark outfit, so the share is lowered to look the same.
fn glow(milliseconds: u128) -> f32 {
    let stored = 0.1 + (milliseconds % 1000).abs_diff(500) as f32 / 1000.;
    stored.powf(1.6)
}

type Crosshairs<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        &'static mut Middle,
        &'static mut ImageNode,
        &'static TileCrosshair,
    ),
    Without<TargetHighlight>,
>;

type Highlights<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        &'static mut Middle,
        &'static mut ImageNode,
        &'static mut Outlined,
    ),
    With<TargetHighlight>,
>;

pub fn present(
    owner: NonSend<HostOwner>,
    state: Res<HintState>,
    (time, scale): (Res<Time<Real>>, Res<UiScale>),
    windows: Query<&Window, With<PrimaryWindow>>,
    (mut images, mut shape): (ResMut<Assets<Image>>, Local<Shape>),
    mut crosshairs: Crosshairs,
    mut highlights: Highlights,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let factor = window.scale_factor() * scale.0;
    if let Ok((mut node, mut middle, mut image, TileCrosshair(pictures))) = crosshairs.single_mut()
    {
        let style = state.crosshair.map_or(0, |mark| mark.style);
        let shown = &pictures[picture_of(style, time.elapsed().as_millis())];
        if image.image != *shown {
            image.image = shown.clone();
        }
        let rect = state
            .crosshair
            .map(|mark| (mark.corner, Vec2::splat(mark.side)));
        place(&mut node, &mut middle, rect, factor);
    }
    let Ok((mut node, mut middle, mut image, mut outlined)) = highlights.single_mut() else {
        return;
    };
    let lit = state.highlight.as_ref().zip(owner.play.as_ref());
    let Some((highlight, play)) = lit else {
        place(&mut node, &mut middle, None, factor);
        outlined.set_if_neq(Outlined(None));
        return;
    };
    let scene = play.view.scene();
    let revision = scene.artwork_revision(&highlight.draws);
    let same = shape
        .of
        .as_ref()
        .is_some_and(|(of, draws)| *draws == highlight.draws && *of == revision);
    if !same {
        let next = silhouette(scene.atlas(), &highlight.draws);
        shape.of = Some((revision, highlight.draws.clone()));
        shape.size = [0; 2];
        if let Some(Silhouette { corner, size, rgba }) = next {
            shape.corner = corner;
            shape.size = size;
            image.image = images.add(picture(size, rgba));
        }
    }
    let size = UVec2::from(shape.size).as_vec2() * highlight.zoom;
    let corner = highlight.corner + IVec2::from(shape.corner).as_vec2() * highlight.zoom;
    let rect = (size.x > 0.).then_some((corner, size));
    place(&mut node, &mut middle, rect, factor);
    outlined.set_if_neq(Outlined(rect.map(|(corner, size)| Lit {
        shape: image.image.clone(),
        place: Rect::from_corners(corner, corner + size),
        zoom: highlight.zoom,
    })));
    let color = Color::srgba(1., 1., 0., glow(time.elapsed().as_millis()));
    if image.color != color {
        image.color = color;
    }
}

#[cfg(test)]
mod tests;
