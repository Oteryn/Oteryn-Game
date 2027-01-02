//! Native presentation primitives reconstructed from the Global QML controls.
//! Callers own assets, focus scopes, actions and all application state.

use bevy::{
    input_focus::tab_navigation::TabIndex,
    prelude::*,
    text::{FontHinting, FontSize, FontSmoothing, LineHeight},
    ui::{Checked, InteractionDisabled, Pressed, UiSystems},
    ui_widgets::{Button, Checkbox},
};

mod frames;
pub use frames::{Frame, FrameFill, FramePalette, frame};
mod presentation;
pub use presentation::{DialogCaption, dialog_caption, layout_child};

pub const TEXT_COLOR: Color = Color::srgb_u8(192, 192, 192);
pub const DISABLED_TEXT_COLOR: Color = Color::srgb_u8(112, 112, 112);

/// TibiaStyle defaultTextFont / smallFont. Supply a verified bold face.
/// Qt's smallFont letterSpacing=0.1 has no TextFont equivalent in Bevy 0.20.1.
pub fn font(bold_face: Handle<Font>, small: bool) -> TextFont {
    TextFont {
        font: bold_face.into(),
        font_size: FontSize::Px(if small { 8. } else { 11. }),
        weight: bevy::text::FontWeight::BOLD,
        font_smoothing: FontSmoothing::AntiAliased,
        ..default()
    }
}

/// The two logical text sizes shared by HUD panes, lists and dialogs.
#[derive(Component)]
struct UiFace(bool);

#[derive(Resource, Clone, Copy, PartialEq, Eq)]
pub struct Typography {
    pub delta: i8,
    pub smooth: bool,
    pub bright: bool,
}

impl Default for Typography {
    fn default() -> Self {
        Self {
            delta: 0,
            smooth: true,
            bright: false,
        }
    }
}

fn apply_face(font: &mut TextFont, small: bool, look: Typography) {
    font.font_size =
        FontSize::Px((if small { 8. } else { 11. }) + f32::from(look.delta.clamp(-1, 2)));
    font.font_smoothing = if small || look.smooth {
        FontSmoothing::AntiAliased
    } else {
        FontSmoothing::None
    };
}
/// Module-specific scaling must run after the editor has applied its font settings.
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypographyApplied;

fn typography(
    theme: Option<Res<Typography>>,
    mut faces: Query<(&UiFace, &mut TextFont, &mut TextColor), Without<ButtonCaption>>,
    mut buttons: Query<(&UiFace, &mut TextFont), With<ButtonCaption>>,
    fresh: Query<Entity, Added<UiFace>>,
) {
    let Some(theme) = theme else { return };
    if theme.is_added() && *theme == Typography::default() {
        return;
    }
    let all = theme.is_changed();
    let paint = |face: &UiFace, mut font: Mut<TextFont>, mut color: Mut<TextColor>| {
        apply_face(&mut font, face.0, *theme);
        let light = Color::srgb_u8(231, 231, 231);
        if color.0 == TEXT_COLOR || color.0 == light {
            color.0 = if theme.bright { light } else { TEXT_COLOR };
        }
    };
    if all {
        for (face, font, color) in &mut faces {
            paint(face, font, color);
        }
        for (face, mut font) in &mut buttons {
            apply_face(&mut font, face.0, *theme);
        }
    } else if *theme != Typography::default() {
        for entity in &fresh {
            if let Ok((face, font, color)) = faces.get_mut(entity) {
                paint(face, font, color);
            } else if let Ok((face, mut font)) = buttons.get_mut(entity) {
                apply_face(&mut font, face.0, *theme);
            }
        }
    }
}

pub fn text(value: impl Into<String>, font: TextFont) -> impl Bundle {
    let small = font.font_size == FontSize::Px(8.);
    (
        UiFace(small),
        Text::new(value),
        font,
        FontHinting::Enabled,
        if small {
            LineHeight::RelativeToFont(1.)
        } else {
            LineHeight::Px(13.)
        },
        TextColor(TEXT_COLOR),
        TextLayout::no_wrap(),
        Pickable::IGNORE,
    )
}

#[derive(Component, Clone)]
pub struct ButtonImages {
    pub up: Handle<Image>,
    pub down: Handle<Image>,
}

/// Native Activate events are routed by the caller; Checked is projection state.
pub fn button(images: ButtonImages, width: f32) -> impl Bundle {
    button_width(images, px(width))
}

/// Button that can follow a parent or scroll area's available width.
pub fn button_width(images: ButtonImages, width: Val) -> impl Bundle {
    (
        Button,
        bevy::picking::hover::Hovered::default(),
        TabIndex(0),
        frame(images.up.clone(), [1.; 4]),
        images,
        Node {
            width,
            height: px(20.),
            border: px(1.).all(),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    )
}

#[derive(Component)]
pub struct ButtonCaption;

/// Source icon anchors in logical pixels: images shift right/down; arrows shift right.
#[derive(Component)]
pub enum ButtonIcon {
    Left(f32),
    Right(f32),
}

pub fn button_caption(value: impl Into<String>, bold_face: Handle<Font>) -> impl Bundle {
    (
        text(value, font(bold_face, true)),
        ButtonCaption,
        Node {
            flex_shrink: 0.,
            ..default()
        },
    )
}

/// The caption of a large tab, in the size of the other text.
pub fn tab_caption(value: impl Into<String>, bold_face: Handle<Font>) -> impl Bundle {
    (
        text(value, font(bold_face, false)),
        ButtonCaption,
        Node {
            flex_shrink: 0.,
            ..default()
        },
    )
}

/// A framed option has a 1px border plus 4px padding: 5px to the 12px indicator.
pub fn checkbox_row(framed: bool) -> Node {
    Node {
        min_height: px(if framed { 22. } else { 16. }),
        border: px(if framed { 1. } else { 0. }).all(),
        padding: if framed {
            px(4.).horizontal()
        } else {
            UiRect::default()
        },
        column_gap: px(4.),
        align_items: AlignItems::Center,
        flex_shrink: 0.,
        ..default()
    }
}

pub fn checkbox(node: Node) -> impl Bundle {
    (Checkbox, TabIndex(0), node)
}

pub fn checkbox_indicator(image: Handle<Image>) -> impl Bundle {
    (
        ImageNode::new(image),
        Node {
            width: px(12.),
            height: px(12.),
            flex_shrink: 0.,
            ..default()
        },
        Pickable::IGNORE,
    )
}

/// OptionsMenuDialog: one 129x470 frame; 2px border + 5px margin leaves 115px.
pub fn navigation_outer() -> Node {
    Node {
        width: px(129.),
        height: px(470.),
        border: px(2.).all(),
        padding: px(5.).all(),
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.,
        row_gap: px(10.),
        ..default()
    }
}

pub fn navigation_group(visible_rows: usize) -> Node {
    Node {
        width: px(115.),
        height: px(visible_rows as f32 * 20. + 2.),
        border: px(1.).all(),
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.,
        row_gap: px(0.),
        ..default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationArrow {
    Down,
    Right,
}

/// MenuWithSubMenu with indentSubMenuEntries=false (Options' source default).
pub fn navigation_arrow(
    first: bool,
    has_children: bool,
    active: bool,
    checked: bool,
) -> Option<NavigationArrow> {
    if checked {
        Some(NavigationArrow::Right)
    } else if first && has_children && !active {
        Some(NavigationArrow::Down)
    } else {
        None
    }
}

/// Updates presentation only. No reducer, preference store, input capture or window.
pub struct GlobalUiPlugin;
impl Plugin for GlobalUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Assets<Image>>()
            .add_systems(PostUpdate, (button_skins, button_captions, button_icons))
            .add_systems(
                PostUpdate,
                typography
                    .in_set(TypographyApplied)
                    .before(UiSystems::Layout),
            )
            .add_systems(
                PostUpdate,
                frames::regrow
                    .before(UiSystems::Layout)
                    .before(bevy::camera::visibility::VisibilitySystems::VisibilityPropagate),
            )
            .add_systems(
                PostUpdate,
                frames::project
                    .after(button_skins)
                    .after(UiSystems::Layout)
                    .before(UiSystems::Stack),
            );
    }
}

fn button_icons(
    buttons: Query<(Has<Pressed>, Has<Checked>), With<ButtonImages>>,
    mut icons: Query<(&ChildOf, &ButtonIcon, &mut Node)>,
) {
    for (parent, anchor, mut node) in &mut icons {
        if let Ok((pressed, checked)) = buttons.get(parent.parent()) {
            let offset = if pressed || checked { 1. } else { 0. };
            match anchor {
                ButtonIcon::Left(x) => node.left = px(x + offset),
                ButtonIcon::Right(x) => node.right = px(x - offset),
            }
            // A top margin of 2px shifts the centered image by 1px. Menu
            // arrows only change their right margin in MenuWithSubMenu.
            node.margin.top = px(match anchor {
                ButtonIcon::Left(_) => offset * 2.,
                ButtonIcon::Right(_) => 0.,
            });
        }
    }
}

fn button_skins(mut buttons: Query<(&ButtonImages, Has<Pressed>, Has<Checked>, &mut ImageNode)>) {
    for (images, pressed, checked, mut image) in &mut buttons {
        let selected = pressed || checked;
        let handle = if selected { &images.down } else { &images.up };
        if image.image != *handle {
            image.image = handle.clone();
        }
        // This image holds the projected source; cropped child images draw the
        // chrome. The source has no invented hover brightness multiplier.
        if image.color != Color::NONE {
            image.color = Color::NONE;
        }
    }
}

/// Captions owned by a specialist widget (e.g. active or unread chat tabs).
#[derive(Component)]
pub struct CustomCaption;

pub type CaptionTable = [([u8; 4], [i8; 2]); 32];

#[derive(Resource)]
pub struct OtuiCaptions(pub CaptionTable);

/// Same bit ordering as build_support/import_otui.py.
pub fn caption_state(
    table: &CaptionTable,
    hover: bool,
    pressed: bool,
    checked: bool,
    disabled: bool,
    on: bool,
) -> (Color, [i8; 2]) {
    let index = hover as usize
        | (pressed as usize) << 1
        | (checked as usize) << 2
        | (disabled as usize) << 3
        | (on as usize) << 4;
    let ([r, g, b, a], offset) = table[index];
    (Color::srgba_u8(r, g, b, a), offset)
}

/// Beside [`InteractionDisabled`] on a control that waits for the server and nothing else. It
/// does not act, but keeps its look, so that a window does not blink with every question.
#[derive(Component)]
pub struct Waiting;

/// The controls that are drawn as disabled.
pub type DrawnDisabled = (With<InteractionDisabled>, Without<Waiting>);

type ButtonState = (
    Option<&'static bevy::picking::hover::Hovered>,
    Has<Pressed>,
    Has<Checked>,
    Has<InteractionDisabled>,
    Option<&'static FramePalette>,
    Has<Waiting>,
);

type StyledCaption = (With<ButtonCaption>, Without<CustomCaption>);

fn button_captions(
    theme: Option<Res<Typography>>,
    style: Option<Res<OtuiCaptions>>,
    buttons: Query<ButtonState, With<ButtonImages>>,
    mut captions: Query<(&ChildOf, &mut Node, &mut TextColor), StyledCaption>,
) {
    for (parent, mut node, mut color) in &mut captions {
        if let Ok((interaction, pressed, checked, disabled, palette, waiting)) =
            buttons.get(parent.parent())
        {
            let disabled = disabled && !waiting;
            if let Some(style) = &style
                && palette.is_none()
            {
                let (ink, [x, y]) = caption_state(
                    &style.0,
                    interaction.is_some_and(|hover| hover.get()),
                    pressed,
                    checked,
                    disabled,
                    false,
                );
                let (left, top) = (px(x as f32), px(y as f32));
                if node.left != left {
                    node.left = left;
                }
                if node.top != top {
                    node.top = top;
                }
                if color.0 != ink {
                    color.0 = ink;
                }
                continue;
            }
            // Qt's 2px left/top pressed padding moves a centered caption by 1px.
            let offset = px(if pressed || checked { 1. } else { 0. });
            if node.left != offset {
                node.left = offset;
            }
            if node.top != offset {
                node.top = offset;
            }
            let next = if disabled {
                palette.map_or(DISABLED_TEXT_COLOR, |p| p.muted_ink)
            } else {
                palette.map_or_else(
                    || {
                        if theme.as_ref().is_some_and(|t| t.bright) {
                            Color::WHITE
                        } else {
                            TEXT_COLOR
                        }
                    },
                    |p| p.ink,
                )
            };
            if color.0 != next {
                color.0 = next;
            }
        }
    }
}

#[cfg(test)]
mod caption_tests {
    use super::*;
    #[test]
    fn frame_preserves_tab_ink_and_resets_pressed_button() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut app = App::new();
        let mut table = [([200, 201, 202, 255], [0, 0]); 32];
        table[2] = ([230, 231, 232, 255], [1, 1]);
        app.insert_resource(OtuiCaptions(table))
            .add_systems(PostUpdate, button_captions);
        let parent = app
            .world_mut()
            .spawn((
                ButtonImages {
                    up: default(),
                    down: default(),
                },
                Pressed,
            ))
            .id();
        let normal = app
            .world_mut()
            .spawn((ButtonCaption, Node::default(), TextColor(Color::BLACK)))
            .id();
        let tab = app
            .world_mut()
            .spawn((
                ButtonCaption,
                CustomCaption,
                Node::default(),
                TextColor(Color::WHITE),
            ))
            .id();
        app.world_mut()
            .entity_mut(parent)
            .add_children(&[normal, tab]);
        app.update();
        assert_eq!(
            app.world().get::<TextColor>(normal).ok_or("caption")?.0,
            Color::srgb_u8(230, 231, 232)
        );
        assert_eq!(
            app.world().get::<Node>(normal).ok_or("caption node")?.left,
            px(1.)
        );
        app.world_mut().entity_mut(parent).remove::<Pressed>();
        app.update();
        assert_eq!(
            app.world().get::<Node>(normal).ok_or("caption node")?.left,
            px(0.)
        );
        assert_eq!(
            app.world().get::<TextColor>(tab).ok_or("tab")?.0,
            Color::WHITE
        );
        Ok(())
    }
}
