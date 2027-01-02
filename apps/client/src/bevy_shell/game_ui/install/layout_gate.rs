//! Bevy 0.20.1 walks every descendant twice even for a fully static HUD.
//! Check the layout inputs after Content (including font and image measurement).
//! The order and the clipping of the nodes are walked in full every frame as well, and here only
//! after something they are made from changed.
use bevy::{
    ecs::schedule::{ScheduleCleanupPolicy, ScheduleError},
    prelude::*,
    text::{EmSize, RemSize},
    ui::{
        ComputedNode, ComputedUiRenderTargetInfo, ContentSize, FixedNode, IgnoreScroll,
        LayoutConfig, OverrideClip, UiGlobalTransform, UiSystems, update::update_clipping_system,
    },
};

pub(super) fn install(app: &mut App) {
    app.configure_sets(
        PostUpdate,
        (
            UiSystems::Layout.run_if(layout_dirty),
            UiSystems::Stack.run_if(order_dirty),
        ),
    );
    // A condition cannot be put on a system that is already there, only on a new one.
    let taken = app
        .world_mut()
        .try_schedule_scope(PostUpdate, |world, schedule| {
            schedule.remove_systems_in_set(
                update_clipping_system,
                world,
                ScheduleCleanupPolicy::RemoveSystemsOnly,
            )
        });
    match taken {
        Ok(Ok(1..)) => {
            app.add_systems(
                PostUpdate,
                update_clipping_system
                    .in_set(UiSystems::PostLayout)
                    .run_if(clip_dirty),
            );
        }
        // An application without the interface of Bevy, as in some tests.
        Ok(Ok(0) | Err(ScheduleError::SetNotFound)) | Err(_) => {}
        Ok(Err(error)) => warn!("the clipping of the interface runs every frame: {error}"),
    }
}

type OrderChanges = (
    With<Node>,
    Or<(
        Added<Node>,
        Changed<ZIndex>,
        Changed<GlobalZIndex>,
        Changed<Children>,
        Changed<ChildOf>,
    )>,
);

fn order_dirty(
    nodes: Query<(), OrderChanges>,
    mut node: RemovedComponents<Node>,
    mut z: RemovedComponents<ZIndex>,
    mut global_z: RemovedComponents<GlobalZIndex>,
    mut children: RemovedComponents<Children>,
    mut parent: RemovedComponents<ChildOf>,
) -> bool {
    let gone = removed(&mut node)
        | removed(&mut z)
        | removed(&mut global_z)
        | removed(&mut children)
        | removed(&mut parent);
    gone || !nodes.is_empty()
}

type ClipChanges = (
    With<Node>,
    Or<(
        Changed<Node>,
        Changed<ComputedNode>,
        Changed<UiGlobalTransform>,
        Changed<Children>,
        Changed<ChildOf>,
        Changed<OverrideClip>,
        Changed<FixedNode>,
    )>,
);

fn clip_dirty(
    nodes: Query<(), ClipChanges>,
    mut children: RemovedComponents<Children>,
    mut parent: RemovedComponents<ChildOf>,
    mut unclipped: RemovedComponents<OverrideClip>,
    mut fixed: RemovedComponents<FixedNode>,
) -> bool {
    let gone = removed(&mut children)
        | removed(&mut parent)
        | removed(&mut unclipped)
        | removed(&mut fixed);
    gone || !nodes.is_empty()
}

type LayoutChanges = (
    With<Node>,
    Or<(
        Changed<Node>,
        Changed<EmSize>,
        Changed<ComputedUiRenderTargetInfo>,
        Changed<UiTransform>,
        Changed<Children>,
        Changed<ChildOf>,
        Changed<FixedNode>,
        Changed<LayoutConfig>,
        Changed<Outline>,
        Changed<ScrollPosition>,
        Changed<IgnoreScroll>,
    )>,
);

/// A picture that changes writes its content size again. A node taken out of the flow with both
/// sides given in pixels has the same place whatever its content is.
fn sized_by_content(node: &Node) -> bool {
    node.position_type != PositionType::Absolute
        || !matches!((node.width, node.height), (Val::Px(_), Val::Px(_)))
}

fn removed<T: Component>(events: &mut RemovedComponents<T>) -> bool {
    let changed = !events.is_empty();
    events.clear();
    changed
}

#[allow(clippy::too_many_arguments)] // Each removed layout component has its own event cursor.
fn layout_dirty(
    nodes: Query<(), LayoutChanges>,
    contents: Query<&Node, Changed<ContentSize>>,
    rem: Option<Res<RemSize>>,
    mut node: RemovedComponents<Node>,
    mut children: RemovedComponents<Children>,
    mut fixed: RemovedComponents<FixedNode>,
    mut config: RemovedComponents<LayoutConfig>,
    mut outline: RemovedComponents<Outline>,
    mut scroll: RemovedComponents<ScrollPosition>,
    mut ignore: RemovedComponents<IgnoreScroll>,
    mut parent: RemovedComponents<ChildOf>,
) -> bool {
    // Drain every cursor even if another input already requires layout.
    let detached = removed(&mut node)
        | removed(&mut children)
        | removed(&mut fixed)
        | removed(&mut config)
        | removed(&mut outline)
        | removed(&mut scroll)
        | removed(&mut ignore)
        | removed(&mut parent);
    detached
        || rem.is_none_or(|size| size.is_changed())
        || !nodes.is_empty()
        || contents.iter().any(sized_by_content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Resource, Default)]
    struct Passes(usize);

    #[test]
    fn layout_gate_skips_stable_frames_and_reacts_to_scroll_and_removal() {
        let mut app = App::new();
        app.init_resource::<RemSize>().init_resource::<Passes>();
        install(&mut app);
        app.add_systems(
            PostUpdate,
            (|mut passes: ResMut<Passes>| passes.0 += 1).in_set(UiSystems::Layout),
        );
        let entity = app.world_mut().spawn(Node::default()).id();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Passes>().0, 1);
        app.world_mut()
            .entity_mut(entity)
            .insert(ScrollPosition::default());
        app.update();
        app.world_mut()
            .entity_mut(entity)
            .remove::<ScrollPosition>();
        app.update();
        app.world_mut().entity_mut(entity).despawn();
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Passes>().0, 4);
    }

    #[test]
    fn a_new_picture_in_a_fixed_place_needs_no_layout() {
        let mut app = App::new();
        app.init_resource::<RemSize>().init_resource::<Passes>();
        install(&mut app);
        app.add_systems(
            PostUpdate,
            (|mut passes: ResMut<Passes>| passes.0 += 1).in_set(UiSystems::Layout),
        );
        let placed = Node {
            position_type: PositionType::Absolute,
            width: px(32.),
            height: px(32.),
            ..default()
        };
        let flowing = Node {
            position_type: PositionType::Relative,
            ..placed.clone()
        };
        let [placed, flowing] = [placed, flowing]
            .map(|node| app.world_mut().spawn((node, ContentSize::default())).id());
        app.update();
        app.update();
        assert_eq!(app.world().resource::<Passes>().0, 1);
        for (entity, passes) in [(placed, 1), (flowing, 2)] {
            app.world_mut()
                .entity_mut(entity)
                .insert(ContentSize::default());
            app.update();
            assert_eq!(app.world().resource::<Passes>().0, passes);
        }
    }

    #[test]
    fn the_order_and_the_clipping_follow_a_change_and_rest_without_one() {
        use bevy::ui::CalculatedClip;
        let mut app = App::new();
        app.init_resource::<RemSize>().init_resource::<Passes>();
        app.add_systems(
            PostUpdate,
            (
                update_clipping_system.in_set(UiSystems::PostLayout),
                (|mut passes: ResMut<Passes>| passes.0 += 1).in_set(UiSystems::Stack),
            ),
        );
        install(&mut app);
        let parent = app.world_mut().spawn(Node::default()).id();
        let child = app
            .world_mut()
            .spawn((Node::default(), ChildOf(parent)))
            .id();
        let clipped = |app: &App| app.world().get::<CalculatedClip>(child).is_some();
        let orders = |app: &App| app.world().resource::<Passes>().0;
        app.update();
        app.update();
        assert!(!clipped(&app));
        assert_eq!(orders(&app), 1);

        app.world_mut().entity_mut(parent).insert(Node {
            overflow: Overflow::clip(),
            ..default()
        });
        app.update();
        assert!(clipped(&app), "a changed node is clipped anew");
        assert_eq!(orders(&app), 1, "and keeps its place in the order");
        app.world_mut().entity_mut(child).remove::<CalculatedClip>();
        app.update();
        assert!(!clipped(&app), "nothing is walked while nothing changed");

        app.world_mut().entity_mut(child).insert(ZIndex(3));
        app.update();
        assert_eq!(orders(&app), 2);
        app.world_mut().entity_mut(child).remove::<ZIndex>();
        app.update();
        assert_eq!(orders(&app), 3);
    }
}
