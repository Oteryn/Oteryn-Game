//! A condition over the map grows in when it starts and shrinks away when it ends, as
//! `shrinkIn` and `shrinkOut` of `statusiconbar.lua`.
use super::{ICON, Icon, StatusRow};
use bevy::prelude::*;
use std::time::Duration;

/// How long an icon takes to grow or to shrink.
const TIME: Duration = Duration::from_millis(220);

/// An icon on its way in, or out of the strip.
#[derive(Component, Clone, Copy)]
pub struct Shrink {
    out: bool,
    passed: Duration,
}

impl Shrink {
    const fn new(out: bool) -> Self {
        Self {
            out,
            passed: Duration::ZERO,
        }
    }

    /// The same size on the way in or out.
    fn turned(self, out: bool) -> Self {
        if self.out == out {
            return self;
        }
        Self {
            out,
            passed: TIME.saturating_sub(self.passed),
        }
    }

    /// The part of its size the icon has now.
    fn part(self) -> f32 {
        let passed = (self.passed.as_secs_f32() / TIME.as_secs_f32()).min(1.);
        if self.out { 1. - passed } else { passed }
    }

    pub(super) fn scale(self) -> UiTransform {
        UiTransform::from_scale(Vec2::splat(self.part()))
    }
}

/// The icons to draw: the active ones and, in their old places, those that end now. An icon that
/// still grows or shrinks goes on from the size it has.
pub(super) fn merged<'a>(
    row: &'a StatusRow,
    now: &'a [Icon],
    moving: &[(&str, Shrink)],
    animated: bool,
) -> Vec<(&'a Icon, Option<Shrink>)> {
    if !animated {
        return now.iter().map(|icon| (icon, None)).collect();
    }
    let listed = |icon: &Icon, list: &[Icon]| list.iter().any(|other| other.key == icon.key);
    let under_way = |icon: &Icon| {
        let found = moving.iter().find(|(key, _)| *key == icon.key);
        found.map(|(_, shrink)| *shrink)
    };
    let mut all: Vec<_> = now
        .iter()
        .map(|icon| {
            let shrink = under_way(icon).map(|shrink| shrink.turned(false));
            let new = || (!listed(icon, &row.shown)).then(|| Shrink::new(false));
            (icon, shrink.or_else(new))
        })
        .collect();
    for (place, icon) in row.drawn.iter().enumerate() {
        if listed(icon, now) {
            continue;
        }
        let shrink = under_way(icon).map(|shrink| shrink.turned(true));
        let ends = || listed(icon, &row.shown).then(|| Shrink::new(true));
        if let Some(shrink) = shrink.or_else(ends) {
            all.insert(place.min(all.len()), (icon, Some(shrink)));
        }
    }
    all
}

pub fn run(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut icons: Query<(Entity, &mut Shrink, &mut Node, &mut UiTransform)>,
) {
    for (entity, mut shrink, mut node, mut transform) in &mut icons {
        shrink.passed += time.delta();
        if shrink.passed < TIME {
            // The icons below follow the height.
            node.height = px(ICON * shrink.part());
            *transform = shrink.scale();
        } else if shrink.out {
            commands.entity(entity).try_despawn();
        } else {
            node.height = auto();
            *transform = UiTransform::default();
            commands.entity(entity).try_remove::<Shrink>();
        }
    }
}
