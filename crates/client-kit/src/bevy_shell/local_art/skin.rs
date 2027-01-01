//! The shared skins drawn from the player's own pictures: frames, buttons, check boxes, scroll
//! bars, sliders, combo boxes, menu separators and progress bars. Every window uses these parts,
//! so one place changes them all.
use super::{Art, LocalArt};
use crate::bevy_shell::ui::sheet;
use bevy::{
    prelude::*,
    ui::{Checked, Pressed, UiSystems, VisualBox},
    ui_widgets::{ControlOrientation, Scrollbar, ScrollbarThumb, Slider, SliderThumb},
};
use oteryn_client_ui_bevy as source;

const SKIN: &str = "images/skin/classic/";
/// The window frame: four pixels of bevel and a title bar that ends at row 17.
pub const FRAME: Art = Art::new("images/skin/classic/dialog-frame-borderimage.png", 104, 117);
const TITLE: f32 = 17.;
const BEVEL: f32 = 4.;
const WIDGET: Art = Art::new("images/skin/classic/widget-borderimage.png", 104, 115);
pub const INSET: Art = Art::new("images/1pixel-down-frame.png", 96, 96);
/// The square of an item: dark stone with a lit right and lower edge.
pub const SLOT: Art = Art::new("images/containerslot.png", 34, 44);
pub const CHECKED: Art = Art::new("images/skin/classic/checkbox-checked.png", 12, 12);
const UNCHECKED: Art = Art::new("images/skin/classic/checkbox-unchecked.png", 12, 12);
pub const TABS: [Art; 2] = [
    Art::new("images/console-tab-passive.png", 96, 18),
    Art::new("images/console-tab-active.png", 96, 18),
];
pub const TRACK: Art = Art::new("images/skin/classic/scrollbar-texture-vertical.png", 12, 96);
pub const THUMB: Art = Art::new("images/skin/classic/scrollbar-handle-vertical.png", 12, 44);
pub const SLIDER: Art = Art::new("images/skin/classic/slider-texture.png", 96, 12);
pub const SLIDER_THUMB: Art = Art::new(
    "images/skin/classic/scrollbar-handle-horizontal.png",
    44,
    12,
);
pub const STONE: Art = Art::new("images/background.png", 96, 96);
const SEPARATOR: Art = Art::new("images/context-menu-separator.png", 158, 2);
pub const DARK_LINE: Art = Art::new("images/skin/classic/horizontal-line-dark.png", 96, 1);
pub const BRIGHT_LINE: Art = Art::new("images/skin/classic/horizontal-line-bright.png", 96, 1);

/// The pictures of the shared windows and dialogs.
pub struct Base {
    pub buttons: source::ButtonImages,
    pub checked: Handle<Image>,
    pub unchecked: Handle<Image>,
    pub frame: Handle<Image>,
    pub inset: Handle<Image>,
}

/// The player's pictures where present, else the installed ones.
pub fn base(
    mut local: Option<&mut LocalArt>,
    images: &mut Assets<Image>,
    assets: &AssetServer,
) -> Base {
    let buttons = local
        .as_deref_mut()
        .and_then(|art| button(art, images, ButtonColor::Grey))
        .unwrap_or_else(|| crate::bevy_shell::ui::classic_buttons(images));
    let [checked, unchecked] = local
        .as_deref_mut()
        .and_then(|art| art.pair(images, CHECKED, UNCHECKED))
        .unwrap_or_else(|| {
            [
                assets.load(format!("{SKIN}checkbox-checked.png")),
                assets.load(format!("{SKIN}checkbox-unchecked.png")),
            ]
        });
    let mut one = |art: Art| {
        local
            .as_deref_mut()
            .and_then(|local| local.get(images, art))
            .unwrap_or_else(|| assets.load(art.file))
    };
    Base {
        buttons,
        checked,
        unchecked,
        frame: one(FRAME),
        inset: one(INSET),
    }
}

/// The colour of a button. Without the player's pictures every button keeps the grey look.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonColor {
    Grey,
    /// Leads to the Store.
    Blue,
    /// Accepts or collects.
    Green,
    /// Costs a special currency.
    Gold,
    /// A chat tab: passive, and active while it is checked.
    Tab,
}

pub fn button(
    local: &mut LocalArt,
    images: &mut Assets<Image>,
    color: ButtonColor,
) -> Option<source::ButtonImages> {
    if color == ButtonColor::Tab {
        let [up, down] = local.pair(images, TABS[0], TABS[1])?;
        return Some(source::ButtonImages { up, down });
    }
    let (up, down) = match color {
        ButtonColor::Grey | ButtonColor::Tab => (
            "images/skin/classic/button-grey-up.png",
            "images/skin/classic/button-grey-down.png",
        ),
        ButtonColor::Blue => (
            "images/skin/classic/button-blue-up.png",
            "images/skin/classic/button-blue-down.png",
        ),
        ButtonColor::Green => (
            "images/skin/classic/button-green-up.png",
            "images/skin/classic/button-green-down.png",
        ),
        ButtonColor::Gold => (
            "images/skin/classic/button-gold-up.png",
            "images/skin/classic/button-gold-down.png",
        ),
    };
    let [up, down] = local.pair(images, Art::new(up, 98, 40), Art::new(down, 98, 40))?;
    Some(source::ButtonImages { up, down })
}

/// Marks a node whose look comes from a picture when the player has it.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dress {
    ScrollUp,
    ScrollDown,
    /// The arrow at the right end of a combo box.
    DropDown,
    Separator,
    /// The square that holds an item, in the equipment, a container, a trade or a dialog.
    Slot,
    /// A docked widget with its lower title bar.
    Widget,
    /// The stone ground of a log, over its colour.
    Stone,
    /// The groove between two parts of a window, two pixels high.
    Groove,
    /// The filled part of a progress bar; its background colour picks the picture.
    Progress,
    /// The filled part of a bar of unjustified points, picked in the same way.
    Points,
    /// One picture behind the node's children, over its colour.
    Back(Art),
    /// The filled part of a bar whose picture is as wide as the whole bar.
    Filled(Art),
}

/// The frame of an item square: the player's picture, else the sunken frame around the same
/// dark ground.
pub fn slot_frame(inset: &Handle<Image>) -> impl Bundle {
    (
        source::frame(inset.clone(), [1.; 4]),
        source::FrameFill(Color::srgb_u8(39, 39, 39)),
        Dress::Slot,
    )
}

/// The shared picture a dressed frame had before, by which a theme knows its role.
#[derive(Component)]
pub struct Original(pub Handle<Image>);

/// The up and down picture laid over a button.
#[derive(Component)]
struct States([Handle<Image>; 2]);

pub fn install(app: &mut App) {
    super::controls::install(app);
    app.add_systems(
        PostUpdate,
        (
            colored_buttons,
            plain_frames,
            scroll_bars,
            sliders,
            marked,
            fills,
            filled,
            states,
        )
            .chain()
            .before(UiSystems::Layout),
    );
}

fn colored_buttons(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    buttons: Query<(Entity, &ButtonColor), Added<ButtonColor>>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, color) in &buttons {
        if let Some(pictures) = button(&mut local, &mut images, *color) {
            commands.entity(entity).try_insert(pictures);
        }
    }
}

const PLAIN: &str = "plain frame";
fn plain_frame(local: &mut LocalArt, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    local.made(images, PLAIN, |art| {
        let [top, title] = [BEVEL as u32, TITLE as u32];
        let body = FRAME.height - title;
        art.sheet(
            [FRAME.width, top + body],
            &[
                (FRAME, [0, 0, FRAME.width, top], [0, 0]),
                (FRAME, [0, title, FRAME.width, body], [0, top]),
            ],
        )
    })
}
const GROOVE: &str = "groove";
fn groove(local: &mut LocalArt, images: &mut Assets<Image>) -> Option<Handle<Image>> {
    local.made(images, GROOVE, |art| {
        let line = [0, 0, DARK_LINE.width, 1];
        art.sheet(
            [DARK_LINE.width, 2],
            &[(DARK_LINE, line, [0, 0]), (BRIGHT_LINE, line, [0, 1])],
        )
    })
}
/// Makes the pictures of this skin again that are in use and hold a changed one.
#[cfg(any(test, feature = "live-ui"))]
pub(in crate::bevy_shell) fn remake(local: &mut LocalArt, images: &mut Assets<Image>) {
    if local.has_made(PLAIN) {
        plain_frame(local, images);
    }
    if local.has_made(GROOVE) {
        groove(local, images);
    }
}

/// Panels without a title bar draw the window picture without its title rows.
fn plain_frames(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut frames: Query<(Entity, &mut source::Frame, &mut ImageNode), Changed<source::Frame>>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    let Some(window) = local.known(FRAME).cloned() else {
        return;
    };
    for (entity, mut frame, mut image) in &mut frames {
        if image.image != window || frame.insets[1] >= TITLE {
            continue;
        }
        if let Some(plain) = plain_frame(&mut local, &mut images) {
            image.image = plain;
            frame.insets = [BEVEL; 4];
            commands.entity(entity).try_insert(Original(window.clone()));
        }
    }
}

fn scroll_bars(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    tracks: Query<(Entity, &Scrollbar, &Children), Added<Scrollbar>>,
    mut thumbs: Query<&mut ScrollbarThumb>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (track, bar, children) in &tracks {
        if bar.orientation != ControlOrientation::Vertical {
            continue;
        }
        let Some([texture, handle]) = local.pair(&mut images, TRACK, THUMB) else {
            return;
        };
        // The thumb has no layout node, so it cannot hold frame pieces: it takes the shading of
        // the picture's middle row and the colours of its ends.
        let Some((shades, ends)) = images.get(&handle).and_then(shading) else {
            return;
        };
        commands
            .entity(track)
            .try_insert(source::frame(texture, [1.; 4]));
        for child in children.iter() {
            if let Ok(mut thumb) = thumbs.get_mut(child) {
                thumb.border = UiRect::vertical(px(1.));
                commands.entity(child).try_insert((
                    BackgroundGradient::from(LinearGradient::to_right(shades.clone())),
                    ends,
                ));
            }
        }
    }
}

fn shading(image: &Image) -> Option<(Vec<ColorStop>, BorderColor)> {
    let (width, height) = (image.width(), image.height());
    let stops = (0..width)
        .map(|x| {
            let at = (x as f32 + 0.5) / width as f32 * 100.;
            let color = image.get_color_at(x, height / 2).ok()?;
            Some(ColorStop::new(color, percent(at)))
        })
        .collect::<Option<Vec<_>>>()?;
    let end = |y| image.get_color_at(width / 2, y).ok();
    Some((
        stops,
        BorderColor {
            top: end(0)?,
            bottom: end(height.checked_sub(1)?)?,
            left: Color::NONE,
            right: Color::NONE,
        },
    ))
}

fn sliders(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut tracks: Query<(Entity, &ImageNode, &mut Node), Added<Slider>>,
    thumbs: Query<Entity, Added<SliderThumb>>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    if tracks.is_empty() && thumbs.is_empty() {
        return;
    }
    let Some([texture, handle]) = local.pair(&mut images, SLIDER, SLIDER_THUMB) else {
        return;
    };
    for (track, image, mut node) in &mut tracks {
        node.height = px(SLIDER.height as f32);
        commands.entity(track).try_insert((
            source::frame(texture.clone(), [1.; 4]),
            Original(image.image.clone()),
        ));
    }
    for thumb in &thumbs {
        commands
            .entity(thumb)
            .try_insert(source::frame(handle.clone(), [3.; 4]));
    }
}

type NewlyMarked<'w, 's> = Query<'w, 's, (Entity, &'static Dress, &'static mut Node), Added<Dress>>;

fn marked(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut nodes: NewlyMarked,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, dress, mut node) in &mut nodes {
        let (up, down, side) = match dress {
            Dress::ScrollUp => (
                "images/skin/classic/scrollbar-buttonup-up.png",
                "images/skin/classic/scrollbar-buttonup-down.png",
                12,
            ),
            Dress::ScrollDown => (
                "images/skin/classic/scrollbar-buttondown-up.png",
                "images/skin/classic/scrollbar-buttondown-down.png",
                12,
            ),
            Dress::DropDown => (
                "images/skin/classic/button-dropdown-20x20-idle.png",
                "images/skin/classic/button-dropdown-20x20-pressed.png",
                20,
            ),
            Dress::Separator => {
                if let Some(line) = local.get(&mut images, SEPARATOR) {
                    node.height = px(SEPARATOR.height as f32);
                    commands.entity(entity).try_insert(stretched(line));
                }
                continue;
            }
            Dress::Widget => {
                if let Some(frame) = local.get(&mut images, WIDGET) {
                    commands
                        .entity(entity)
                        .try_insert(source::frame(frame, [BEVEL, 15., BEVEL, BEVEL]));
                }
                continue;
            }
            Dress::Slot => {
                if let Some(slot) = local.get(&mut images, SLOT) {
                    commands
                        .entity(entity)
                        .try_insert(source::frame(slot, [1.; 4]))
                        .try_remove::<source::FrameFill>();
                }
                continue;
            }
            Dress::Groove => {
                if let Some(groove) = groove(&mut local, &mut images) {
                    commands.entity(entity).try_insert(stretched(groove));
                }
                continue;
            }
            Dress::Back(art) | Dress::Filled(art) => {
                if let Some(picture) = local.get(&mut images, *art) {
                    commands
                        .entity(entity)
                        .try_insert(stretched(picture))
                        .try_remove::<BackgroundGradient>();
                }
                continue;
            }
            Dress::Stone => {
                if let Some(stone) = local.get(&mut images, STONE) {
                    commands.entity(entity).try_insert(ImageNode {
                        image_mode: bevy::ui::widget::NodeImageMode::Tiled {
                            tile_x: true,
                            tile_y: true,
                            stretch_value: 1.,
                        },
                        ..ImageNode::new(stone)
                    });
                }
                continue;
            }
            Dress::Progress | Dress::Points => continue,
        };
        if let Some(pictures) = local.pair(
            &mut images,
            Art::new(up, side, side),
            Art::new(down, side, side),
        ) {
            // Absolute children start inside the control's border of one pixel.
            commands.spawn((
                ImageNode::new(pictures[0].clone()),
                States(pictures),
                sheet::styled(
                    "part.control_picture",
                    Node {
                        position_type: PositionType::Absolute,
                        right: px(-1.),
                        top: px(-1.),
                        width: px(side as f32),
                        height: px(side as f32),
                        ..default()
                    },
                ),
                Pickable::IGNORE,
                ChildOf(entity),
            ));
        }
    }
}

type RecolouredFills<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Dress,
        &'static BackgroundColor,
        Option<&'static ChildOf>,
    ),
    Or<(Added<Dress>, Changed<BackgroundColor>)>,
>;

/// The colour of a bar may change while it is shown, and its picture with it.
fn fills(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    fills: RecolouredFills,
    tracks: Query<&Node>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, dress, color, parent) in &fills {
        let art = match dress {
            Dress::Progress => {
                let low = parent
                    .and_then(|parent| tracks.get(parent.parent()).ok())
                    .is_some_and(|track| matches!(track.height, Val::Px(high) if high < 14.));
                progress_fill(color.0, low)
            }
            Dress::Points => points_fill(color.0),
            _ => continue,
        };
        if let Some(bar) = local.get(&mut images, art) {
            commands.entity(entity).try_insert(stretched(bar));
        }
    }
}

/// Shows as much of the picture as the bar is filled, so that it is not squeezed.
fn filled(mut bars: Query<(&Dress, &Node, &mut ImageNode), Changed<Node>>) {
    for (dress, node, mut image) in &mut bars {
        if let (Dress::Filled(art), Val::Percent(share)) = (dress, node.width) {
            let part = Vec2::new((share / 100.).clamp(0., 1.), 1.);
            let whole = Vec2::new(art.width as f32, art.height as f32);
            image.rect = Some(Rect::from_corners(Vec2::ZERO, whole * part));
        }
    }
}

fn stretched(image: Handle<Image>) -> ImageNode {
    ImageNode {
        image_mode: bevy::ui::widget::NodeImageMode::Stretch,
        visual_box: VisualBox::BorderBox,
        ..ImageNode::new(image)
    }
}

/// A colour and its large and small bar, each a file and its height.
type Fill = ([f32; 3], [(&'static str, u32); 2]);

/// The bar whose colour is nearest to `color` at full strength; `low` bars have their own.
pub fn progress_fill(color: Color, low: bool) -> Art {
    const FILLS: [Fill; 7] = [
        (
            [0.1, 1., 0.1],
            [
                ("images/progressbar-green-large.png", 18),
                ("images/progressbar-green-small.png", 12),
            ],
        ),
        (
            [1., 0.9, 0.1],
            [
                ("images/progressbar-yellow-large.png", 18),
                ("images/progressbar-yellow-small.png", 12),
            ],
        ),
        (
            [1., 0.5, 0.1],
            [
                ("images/progressbar-orange-large.png", 18),
                ("images/progressbar-orange-small.png", 12),
            ],
        ),
        (
            [1., 0.1, 0.1],
            [
                ("images/progressbar-red-large.png", 18),
                ("images/progressbar-red-small.png", 12),
            ],
        ),
        (
            [0.2, 0.4, 1.],
            [
                ("images/progressbar-blue-large.png", 25),
                ("images/progressbar-blue-small.png", 12),
            ],
        ),
        (
            [0.1, 1., 1.],
            [
                ("images/progressbar-teal-18px.png", 18),
                ("images/progressbar-teal-11px.png", 11),
            ],
        ),
        (
            [1., 1., 1.],
            [
                ("images/progressbar-grey-large.png", 18),
                ("images/progressbar-grey-12px.png", 12),
            ],
        ),
    ];
    let (file, height) = FILLS[nearest(color, FILLS.map(|fill| fill.0))].1[usize::from(low)];
    Art::new(file, 1, height)
}

pub fn points_fill(color: Color) -> Art {
    const FILLS: [([f32; 3], &str); 3] = [
        (
            [0.1, 1., 0.1],
            "images/skin/classic/unjustified-points-bar-texture-green.png",
        ),
        (
            [1., 0.9, 0.1],
            "images/skin/classic/unjustified-points-bar-texture-yellow.png",
        ),
        (
            [1., 0.1, 0.1],
            "images/skin/classic/unjustified-points-bar-texture-red.png",
        ),
    ];
    Art::new(FILLS[nearest(color, FILLS.map(|fill| fill.0))].1, 69, 3)
}

fn nearest<const N: usize>(color: Color, fills: [[f32; 3]; N]) -> usize {
    let color = color.to_srgba();
    let strength = color.red.max(color.green).max(color.blue).max(0.01);
    let color = [color.red, color.green, color.blue].map(|part| part / strength);
    let distance =
        |fill: [f32; 3]| -> f32 { fill.iter().zip(color).map(|(a, b)| (a - b) * (a - b)).sum() };
    let mut nearest = 0;
    for (index, fill) in fills.iter().enumerate() {
        if distance(*fill) < distance(fills[nearest]) {
            nearest = index;
        }
    }
    nearest
}

fn states(
    parents: Query<(Has<Pressed>, Has<Checked>)>,
    mut pictures: Query<(&ChildOf, &States, &mut ImageNode)>,
) {
    for (parent, states, mut image) in &mut pictures {
        let down = parents
            .get(parent.parent())
            .is_ok_and(|(pressed, checked)| pressed || checked);
        let next = &states.0[usize::from(down)];
        if image.image != *next {
            image.image = next.clone();
        }
    }
}
