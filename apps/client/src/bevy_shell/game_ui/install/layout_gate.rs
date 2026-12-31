//! Bevy 0.20.1 walks every descendant twice even for a fully static HUD.
//! Check the layout inputs after Content (including font and image measurement).
use bevy::{
    prelude::*,
    text::{EmSize, RemSize},
    ui::{
        ComputedUiRenderTargetInfo, ContentSize, FixedNode, IgnoreScroll, LayoutConfig, UiSystems,
    },
};

pub(super) fn install(app: &mut App) {
    app.configure_sets(PostUpdate, UiSystems::Layout.run_if(layout_dirty));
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
}
