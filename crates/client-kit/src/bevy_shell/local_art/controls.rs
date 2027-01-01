//! The small controls of every window drawn from the player's own pictures: buttons that are a
//! picture of their own, radio buttons and check boxes that cannot be changed.
use super::{Art, LocalArt, skin::CHECKED};
use crate::bevy_shell::ui::Skins;
use crate::bevy_shell::ui::sheet;
use bevy::{
    prelude::*,
    ui::{Checked, UiSystems},
};
use oteryn_client_ui_bevy::{self as source, DrawnDisabled};

pub const CHECKED_OFF: Art = Art::new("images/skin/classic/checkbox-checked-disabled.png", 12, 12);
pub const RADIO_ON: Art = Art::new("images/skin/classic/radiobutton-checked.png", 12, 12);
const RADIO_ON_OFF: Art = Art::new(
    "images/skin/classic/radiobutton-checked-disabled.png",
    12,
    12,
);
pub const RADIO: Art = Art::new("images/skin/classic/radiobutton-unchecked.png", 12, 12);

/// A button that is drawn by a released and a pressed picture of its own, in their size and
/// without its caption, when the player has both.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ButtonArt(pub [Art; 2]);
impl ButtonArt {
    pub const fn new([up, down]: [&'static str; 2], width: u32, height: u32) -> Self {
        Self([Art::new(up, width, height), Art::new(down, width, height)])
    }
}

pub const CLOSE: ButtonArt = ButtonArt::new(
    [
        "images/skin/classic/exit-button-small-up.png",
        "images/skin/classic/exit-button-small-down.png",
    ],
    12,
    12,
);
pub const MAXIMISE: ButtonArt = ButtonArt::new(
    [
        "images/skin/classic/max-button-small-up.png",
        "images/skin/classic/max-button-small-down.png",
    ],
    12,
    12,
);
pub const MINIMISE: ButtonArt = ButtonArt::new(
    [
        "images/skin/classic/min-button-small-up.png",
        "images/skin/classic/min-button-small-down.png",
    ],
    12,
    12,
);
const MENU: ButtonArt = ButtonArt::new(
    [
        "images/skin/classic/button-contextmenu-12x12-idle.png",
        "images/skin/classic/button-contextmenu-12x12-pressed.png",
    ],
    12,
    12,
);
pub const LEFT: ButtonArt = ButtonArt::new(
    [
        "images/button-arrow-left-up.png",
        "images/button-arrow-left-down.png",
    ],
    20,
    20,
);
pub const RIGHT: ButtonArt = ButtonArt::new(
    [
        "images/button-arrow-right-up.png",
        "images/button-arrow-right-down.png",
    ],
    20,
    20,
);
/// The cross in a line that its button takes out of a list.
pub const REMOVE: Sign = Sign::new("images/skin/classic/exit-button-small-up.png", 12, 12);
/// Empties a field.
pub const CLEAR: ButtonArt = ButtonArt::new(
    [
        "images/button-clear-20x20-up.png",
        "images/button-clear-20x20-down.png",
    ],
    20,
    20,
);
/// The steps at the two ends of a slider: less and more.
pub const STEPS: [ButtonArt; 2] = [
    ButtonArt::new(
        [
            "images/skin/classic/slider-buttonleft-up.png",
            "images/skin/classic/slider-buttonleft-down.png",
        ],
        12,
        12,
    ),
    ButtonArt::new(
        [
            "images/skin/classic/slider-buttonright-up.png",
            "images/skin/classic/slider-buttonright-down.png",
        ],
        12,
        12,
    ),
];

/// One picture in the middle of a node instead of its caption, when the player has it.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    pub picture: Art,
    /// `[x, y, width, height]` within the picture.
    pub cell: Option<[u32; 4]>,
    /// The picture while the button cannot be used.
    pub disabled: Option<Art>,
    pub mirrored: bool,
    /// The width the node takes with the picture.
    pub width: Option<f32>,
}
impl Sign {
    pub const fn new(file: &'static str, width: u32, height: u32) -> Self {
        Self {
            picture: Art::new(file, width, height),
            cell: None,
            disabled: None,
            mirrored: false,
            width: None,
        }
    }
}
/// The marks of the maps in the order of their numbers, each in a cell of its own.
pub const MAP_MARKS: Art = Art::new("images/minimap/markers.png", 440, 11);
/// The cell of a mark that a player sets on a map.
pub fn map_mark(id: u8) -> Sign {
    Sign {
        picture: MAP_MARKS,
        cell: Some([u32::from(id) * 11, 0, 11, 11]),
        disabled: None,
        mirrored: false,
        width: Some(11.),
    }
}
/// The player on a large map.
pub const MAP_PLAYER: Sign = Sign::new("images/icon-map-player.png", 31, 31);
/// Moves a line of a list up or down.
pub const MOVE: [Sign; 2] = [
    Sign {
        disabled: Some(Art::new("images/icon-uparrow-disabled.png", 9, 6)),
        ..Sign::new("images/icon-uparrow.png", 9, 6)
    },
    Sign {
        disabled: Some(Art::new("images/icon-downarrow-disabled.png", 9, 6)),
        ..Sign::new("images/icon-downarrow.png", 9, 6)
    },
];
/// The built-in drawing of a node with a [`Sign`] or a [`ButtonArt`], hidden with the captions.
#[derive(Component)]
pub struct BuiltIn;
/// The drawn picture of a [`Sign`]: usable and not.
#[derive(Component)]
struct SignPicture([Handle<Image>; 2]);

/// A check mark of which only one in its group is set.
#[derive(Component)]
pub struct RadioMark;
/// A check mark that shows the picture of a check box that cannot be changed.
#[derive(Component)]
struct Dimmed;

pub fn install(app: &mut App) {
    app.add_systems(
        PostUpdate,
        (
            captions,
            button_art,
            (signs, sign_states).chain(),
            (dimmed, radios).chain(),
        )
            .chain()
            .before(UiSystems::Layout),
    );
}

/// The picture of a small button whose caption is only a sign.
pub fn sign(text: &str, node: &Node) -> Option<ButtonArt> {
    let title = [node.width, node.height]
        .iter()
        .all(|side| matches!(side, Val::Px(side) if *side <= 13.));
    if title {
        return match text {
            "x" | "×" => Some(CLOSE),
            "+" => Some(MAXIMISE),
            "-" | "−" => Some(MINIMISE),
            "=" => Some(MENU),
            _ => None,
        };
    }
    if [node.width, node.height] != [Val::Px(20.); 2] {
        return None;
    }
    match text {
        "<" => Some(LEFT),
        ">" => Some(RIGHT),
        "X" | "×" => Some(CLEAR),
        _ => None,
    }
}

type PlainButtons<'w, 's> =
    Query<'w, 's, &'static Node, (With<source::ButtonImages>, Without<ButtonArt>)>;

fn captions(
    mut commands: Commands,
    local: Option<Res<LocalArt>>,
    captions: Query<(&Text, &ChildOf), Added<source::ButtonCaption>>,
    buttons: PlainButtons,
) {
    if local.is_none() {
        return;
    }
    for (text, parent) in &captions {
        if let Ok(node) = buttons.get(parent.parent())
            && let Some(art) = sign(&text.0, node)
        {
            commands.entity(parent.parent()).try_insert(art);
        }
    }
}

type OwnButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ButtonArt,
        &'static mut Node,
        Option<&'static Children>,
    ),
    Added<ButtonArt>,
>;

type Drawings<'w, 's> =
    Query<'w, 's, &'static mut Node, (Or<(With<Text>, With<BuiltIn>)>, Without<ButtonArt>)>;

fn button_art(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut buttons: OwnButtons,
    mut captions: Drawings,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, ButtonArt([up, down]), mut node, children) in &mut buttons {
        let Some([released, pressed]) = local.pair(&mut images, *up, *down) else {
            continue;
        };
        node.width = px(up.width as f32);
        node.height = px(up.height as f32);
        node.min_height = Val::Auto;
        commands.entity(entity).try_insert(source::ButtonImages {
            up: released,
            down: pressed,
        });
        for child in children.into_iter().flatten() {
            if let Ok(mut caption) = captions.get_mut(*child) {
                caption.display = Display::None;
            }
        }
    }
}

type NewSigns<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Sign,
        &'static mut Node,
        Option<&'static Children>,
    ),
    Added<Sign>,
>;
type Replaced<'w, 's> =
    Query<'w, 's, &'static mut Node, (Or<(With<Text>, With<BuiltIn>)>, Without<Sign>)>;

fn signs(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    mut signs: NewSigns,
    mut replaced: Replaced,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for (entity, sign, mut node, children) in &mut signs {
        let art = sign.picture;
        let [x, y, width, height] = sign.cell.unwrap_or([0, 0, art.width, art.height]);
        if x + width > art.width || y + height > art.height {
            continue;
        }
        let Some(picture) = local.get(&mut images, art) else {
            continue;
        };
        let off = sign
            .disabled
            .and_then(|art| local.get(&mut images, art))
            .unwrap_or_else(|| picture.clone());
        if let Some(width) = sign.width {
            node.width = px(width);
        }
        node.justify_content = JustifyContent::Center;
        node.align_items = AlignItems::Center;
        for child in children.into_iter().flatten() {
            if let Ok(mut old) = replaced.get_mut(*child) {
                old.display = Display::None;
            }
        }
        let min = UVec2::new(x, y).as_vec2();
        let size = UVec2::new(width, height).as_vec2();
        commands.spawn((
            Pickable::IGNORE,
            SignPicture([picture.clone(), off]),
            ImageNode {
                rect: Some(Rect::from_corners(min, min + size)),
                flip_x: sign.mirrored,
                ..ImageNode::new(picture)
            },
            sheet::styled(
                "part.sign",
                Node {
                    width: px(size.x),
                    height: px(size.y),
                    ..default()
                },
            ),
            ChildOf(entity),
        ));
    }
}

fn sign_states(
    disabled: Query<(), DrawnDisabled>,
    mut pictures: Query<(&ChildOf, &SignPicture, &mut ImageNode)>,
) {
    for (parent, SignPicture([on, off]), mut image) in &mut pictures {
        let next = if disabled.contains(parent.parent()) {
            off
        } else {
            on
        };
        if image.image != *next {
            image.image = next.clone();
        }
    }
}

type Marks<'w, 's> = Query<'w, 's, (&'static ChildOf, &'static mut ImageNode), Without<RadioMark>>;

fn dimmed(
    mut commands: Commands,
    skins: Option<Res<Skins>>,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    fixed: Query<&Children, (With<Checked>, DrawnDisabled)>,
    shown: Query<Entity, With<Dimmed>>,
    mut marks: Marks,
) {
    let (Some(skins), Some(mut local), Some(mut images)) = (skins, local, images) else {
        return;
    };
    // The disabled picture stands only beside the player's own check box.
    if local.known(CHECKED) != Some(&skins.checked) {
        return;
    }
    let Some(picture) = local.get(&mut images, CHECKED_OFF) else {
        return;
    };
    for child in fixed.iter().flatten() {
        if let Ok((_, mut mark)) = marks.get_mut(*child)
            && mark.image == skins.checked
        {
            mark.image = picture.clone();
            commands.entity(*child).try_insert(Dimmed);
        }
    }
    for entity in &shown {
        if let Ok((parent, mut mark)) = marks.get_mut(entity)
            && !fixed.contains(parent.parent())
        {
            if mark.image == picture {
                mark.image = skins.checked.clone();
            }
            commands.entity(entity).try_remove::<Dimmed>();
        }
    }
}

fn radios(
    skins: Option<Res<Skins>>,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    rows: Query<(), DrawnDisabled>,
    mut marks: Query<(&ChildOf, &mut ImageNode), With<RadioMark>>,
) {
    let (Some(skins), Some(mut local), Some(mut images)) = (skins, local, images) else {
        return;
    };
    for (parent, mut mark) in &mut marks {
        let on = mark.image == skins.checked;
        if !on && mark.image != skins.unchecked {
            continue;
        }
        let Some([set, unset]) = local.pair(&mut images, RADIO_ON, RADIO) else {
            return;
        };
        let next = match (on, rows.contains(parent.parent())) {
            (true, true) => local.get(&mut images, RADIO_ON_OFF).unwrap_or(set),
            (true, false) => set,
            (false, _) => unset,
        };
        mark.image = next;
    }
}
