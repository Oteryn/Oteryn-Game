//! A condition over the map grows in when it starts and shrinks away when it ends, as
//! `shrinkIn` and `shrinkOut` of `statusiconbar.lua`.
use super::{ICON, Icon};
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

    /// The part of its size the icon has now.
    fn part(self) -> f32 {
        let passed = (self.passed.as_secs_f32() / TIME.as_secs_f32()).min(1.);
        if self.out { 1. - passed } else { passed }
    }

    pub(super) fn scale(self) -> UiTransform {
        UiTransform::from_scale(Vec2::splat(self.part()))
    }
}

/// The icons to draw: the active ones and, in their old places, those that end now.
pub(super) fn merged<'a>(
    old: &'a [Icon],
    now: &'a [Icon],
    animated: bool,
) -> Vec<(&'a Icon, Option<Shrink>)> {
    let missing = |icon: &Icon, list: &[Icon]| !list.iter().any(|other| other.key == icon.key);
    let mut all: Vec<_> = now
        .iter()
        .map(|icon| {
            let new = animated && missing(icon, old);
            (icon, new.then(|| Shrink::new(false)))
        })
        .collect();
    if animated {
        for (place, icon) in old.iter().enumerate() {
            if missing(icon, now) {
                all.insert(place.min(all.len()), (icon, Some(Shrink::new(true))));
            }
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
