//! The monk's harmony as five points that fill and the mark of serenity, drawn from the player's
//! own pictures in the place of the symbol with a number.
use super::{HarmonyIcon, HostOwner, MonkLabel, MonkRow, SereneIcon};
use crate::bevy_shell::local_art::{Art, LocalArt};
use bevy::prelude::*;

const POINT: [Art; 2] = [
    Art::new("images/icon-combopoint-filled.png", 13, 13),
    Art::new("images/icon-combopoint-empty.png", 13, 13),
];
const SERENE: [Art; 2] = [
    Art::new("images/icon-serene-on.png", 13, 13),
    Art::new("images/icon-serene-off.png", 13, 13),
];
const POINTS: u32 = 5;

/// A picture for a reached and one for a missing state.
#[derive(Component)]
pub(super) struct Mark {
    /// The point of this number, from 0; `None` is the mark of serenity.
    point: Option<u32>,
    pictures: [Handle<Image>; 2],
}
impl Mark {
    fn picture(&self, harmony: u32, serene: bool) -> &Handle<Image> {
        let [on, off] = &self.pictures;
        if self.point.map_or(serene, |point| point < harmony) {
            on
        } else {
            off
        }
    }
}

type Symbols = Or<(With<HarmonyIcon>, With<SereneIcon>, With<MonkLabel>)>;

/// Replaces the symbols of a new row when all four pictures are there.
pub(super) fn attach(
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
                Node {
                    column_gap: px(2.),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        for point in (0..POINTS).map(Some).chain([None]) {
            let pictures = if point.is_some() { &points } else { &serene };
            let [_, off] = pictures;
            commands.spawn((
                Pickable::IGNORE,
                ImageNode::new(off.clone()),
                Node {
                    width: px(13.),
                    height: px(13.),
                    flex_shrink: 0.,
                    // The original keeps a separator between the points and this mark.
                    margin: UiRect::left(px(if point.is_none() { 8. } else { 0. })),
                    ..default()
                },
                Mark {
                    point,
                    pictures: pictures.clone(),
                },
                ChildOf(holder),
            ));
        }
    }
}

pub(super) fn project(
    owner: NonSend<HostOwner>,
    mut marks: Query<(&Mark, &mut ImageNode, &mut Node)>,
) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bevy_shell::local_art::tests::{TestResult, cells, write};

    #[test]
    fn five_points_and_the_mark_replace_the_symbols_only_with_all_pictures() -> TestResult {
        for present in [true, false] {
            let folder = tempfile::tempdir()?;
            for art in POINT.into_iter().chain([SERENE[0]]) {
                write(folder.path(), art)?;
            }
            if present {
                write(folder.path(), SERENE[1])?;
            }
            let mut app = App::new();
            app.insert_resource(Assets::<Image>::default())
                .insert_resource(LocalArt::at(folder.path()))
                .add_systems(Update, attach);
            let row = app.world_mut().spawn((MonkRow, Node::default())).id();
            let symbol = app
                .world_mut()
                .spawn((HarmonyIcon, Node::default(), ChildOf(row)))
                .id();
            app.update();
            let hidden = app
                .world()
                .get::<Node>(symbol)
                .is_some_and(|node| node.display == Display::None);
            assert_eq!(hidden, present);
            // Before the first word of the server every point is empty.
            let count = |art| cells(&app, row, art).len();
            assert_eq!(count(POINT[1]), if present { 5 } else { 0 });
            assert_eq!(count(SERENE[1]), usize::from(present));
            let filled = app
                .world_mut()
                .query::<&Mark>()
                .iter(app.world())
                .filter(|mark| *mark.picture(3, true) == mark.pictures[0])
                .count();
            // Three points and the mark of serenity.
            assert_eq!(filled, if present { 4 } else { 0 });
        }
        Ok(())
    }
}
