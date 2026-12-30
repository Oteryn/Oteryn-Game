//! Whether a player could press a control: where it is laid out and what lies on top of it.
use super::{Client, TestResult};
use bevy::{
    picking::{hover::HoverMap, pointer::PointerId},
    prelude::*,
    ui::{CalculatedClip, UiGlobalTransform},
};

impl Client {
    /// The node's physical rectangle, or why the player cannot see all of it.
    pub(super) fn place(&self, entity: Entity) -> Result<Rect, String> {
        let world = self.app.world();
        let (Some(node), Some(transform)) = (
            world.get::<ComputedNode>(entity),
            world.get::<UiGlobalTransform>(entity),
        ) else {
            return Err("has no layout".into());
        };
        if !world
            .get::<InheritedVisibility>(entity)
            .is_some_and(|visibility| visibility.get())
        {
            return Err("is hidden".into());
        }
        if !node.size().cmpgt(Vec2::ZERO).all() {
            return Err(format!("has no size: {}", node.size()));
        }
        let place = Rect::from_center_size(transform.translation, node.size());
        // The layout rounds to physical pixels; half a pixel over the edge is not a fault.
        if !place.min.cmpge(Vec2::splat(-0.5)).all()
            || !place.max.cmple(self.size.as_vec2() + 0.5).all()
        {
            return Err(format!("is outside the window: {place:?}"));
        }
        if world
            .get::<CalculatedClip>(entity)
            .is_some_and(|clip| !clip.contains_point(place.center()))
        {
            return Err(format!("is clipped away at {place:?}"));
        }
        Ok(place)
    }

    /// The nearest button of the front-most node under the pointer must be the control.
    pub(super) fn on_top(&self, what: &str, control: Entity) -> TestResult {
        let world = self.app.world();
        let front = world
            .resource::<HoverMap>()
            .get(&PointerId::Mouse)
            .into_iter()
            .flat_map(|hits| hits.iter())
            .filter(|(entity, _)| world.get::<ComputedNode>(**entity).is_some())
            .min_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth))
            .map(|(entity, _)| *entity);
        let mut path = Vec::new();
        let mut current = front;
        let mut blocked = false;
        while let Some(entity) = current {
            if entity == control && !blocked {
                return Ok(());
            }
            blocked |= world.get::<bevy::ui_widgets::Button>(entity).is_some();
            path.push(
                world
                    .get::<Name>(entity)
                    .map_or_else(|| format!("{entity}"), |name| name.as_str().to_owned()),
            );
            current = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        Err(format!(
            "{}: {what} is covered at {} by {}",
            self.size,
            self.cursor,
            if path.is_empty() {
                "nothing pickable".to_owned()
            } else {
                path.join(" in ")
            }
        )
        .into())
    }
}
