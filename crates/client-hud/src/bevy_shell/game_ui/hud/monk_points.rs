//! The monk's harmony as five points that fill and the mark of serenity, drawn from the player's
//! own pictures in the place of the symbol with a number.
use super::{HarmonyIcon, HostOwner, MonkLabel, MonkRow, SereneIcon};
use crate::bevy_shell::local_art::{Art, LocalArt};
use crate::bevy_shell::ui::sheet;
use bevy::prelude::*;

pub const POINT: [Art; 2] = [
    Art::new("images/icon-combopoint-filled.png", 13, 13),
    Art::new("images/icon-combopoint-empty.png", 13, 13),
];
pub const SERENE: [Art; 2] = [
    Art::new("images/icon-serene-on.png", 13, 13),
    Art::new("images/icon-serene-off.png", 13, 13),
];
const POINTS: u32 = 5;

/// A picture for a reached and one for a missing state.
#[derive(Component)]
pub struct Mark {
    /// The point of this number, from 0; `None` is the mark of serenity.
    point: Option<u32>,
    pub pictures: [Handle<Image>; 2],
}
impl Mark {
    pub fn picture(&self, harmony: u32, serene: bool) -> &Handle<Image> {
        let [on, off] = &self.pictures;
        if self.point.map_or(serene, |point| point < harmony) {
            on
        } else {
            off
        }
    }
}

pub type Symbols = Or<(With<HarmonyIcon>, With<SereneIcon>, With<MonkLabel>)>;

/// Replaces the symbols of a new row when all four pictures are there.
pub fn attach(
    mut commands: Commands,
    local: Option<ResMut<LocalArt>>,
    images: Option<ResMut<Assets<Image>>>,
    rows: Query<Entity, Added<MonkRow>>,
    mut symbols: Query<&mut Node, Symbols>,
) {
    let (Some(mut local), Some(mut images)) = (local, images) else {
        return;
    };
    for row in &rows {
        let Some(points) = local.pair(&mut images, POINT[0], POINT[1]) else {
            return;
        };
        let Some(serene) = local.pair(&mut images, SERENE[0], SERENE[1]) else {
            return;
        };
        for mut node in &mut symbols {
            node.display = Display::None;
        }
        let holder = commands
            .spawn((
                Pickable::IGNORE,
                sheet::styled("monk.points", Node::default()),
                ChildOf(row),
            ))
            .id();
        for point in (0..POINTS).map(Some).chain([None]) {
            let pictures = if point.is_some() { &points } else { &serene };
            let [_, off] = pictures;
            commands.spawn((
                Pickable::IGNORE,
                ImageNode::new(off.clone()),
                sheet::styled(
                    "monk.point",
                    Node {
                        flex_shrink: 0.,
                        // The original keeps a separator between the points and this mark.
                        margin: UiRect::left(px(if point.is_none() { 8. } else { 0. })),
                        ..default()
                    },
                ),
                Mark {
                    point,
                    pictures: pictures.clone(),
                },
                ChildOf(holder),
            ));
        }
    }
}

pub fn project(owner: NonSend<HostOwner>, mut marks: Query<(&Mark, &mut ImageNode, &mut Node)>) {
    let Some(play) = &owner.play else {
        return;
    };
    let vitals = play.link.actor_vitals();
    let (harmony, serene) = vitals.map_or((0, false), |v| (v.harmony, v.serene));
    let preferences = &owner.settings.preferences;
    for (mark, mut image, mut node) in &mut marks {
        let picture = mark.picture(harmony, serene);
        if image.image != *picture {
            image.image = picture.clone();
        }
        let wanted = if mark.point.is_some() {
            preferences.show_harmony
        } else {
            preferences.show_serene
        };
        let display = if wanted { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
}
