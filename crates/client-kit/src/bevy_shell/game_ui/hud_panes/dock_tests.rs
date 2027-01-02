//! The dock keeps its widgets, and the offline preview opens its trackers.
use super::*;

#[test]
fn dock_survives_widget_despawn_before_apply() {
    let mut world = World::new();
    let pane = world.spawn_empty().id();
    let old = world.spawn_empty().id();
    let keep = world.spawn_empty().id();
    world.despawn(old);
    let unrelated = world.spawn_empty().id();
    replace_live_widgets(&mut world, pane, &[], vec![old, keep]);
    assert_eq!(world.get::<ChildOf>(keep).map(ChildOf::parent), Some(pane));
    assert!(world.get::<ChildOf>(unrelated).is_none());
    world.despawn(pane);
    replace_live_widgets(&mut world, pane, &[], vec![unrelated]);
}

/// A tracker drawn again in the frame in which the sidebar orders its windows keeps its place.
#[test]
fn dock_keeps_a_window_that_came_since_the_projection() {
    let mut world = World::new();
    let pane = world.spawn_empty().id();
    let [top, old, bottom] = [(); 3].map(|()| world.spawn(ChildOf(pane)).id());
    let seen = [top, old, bottom];
    world.despawn(old);
    let new = world.spawn_empty().id();
    world.entity_mut(pane).insert_children(1, &[new]);
    replace_live_widgets(&mut world, pane, &seen, vec![bottom, top, old]);
    let windows = world.get::<Children>(pane).map(|all| all.to_vec());
    assert_eq!(windows, Some(vec![bottom, top, new]));
}

#[cfg(feature = "live-ui")]
#[test]
fn preview_dock_preserves_tracker_controls_and_fits_full_skill_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let mut host = HostOwner::new(None)?;
    let (link, _commands, _outbox) = crate::play::play_channel();
    host.preview_hud(link)?;
    let generation = host.generation();
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<super::super::PreyTracker>()
        .add_systems(PostStartup, open_preview_trackers);
    app.update();
    let host = app.world().non_send::<HostOwner>();
    let link = &host.play.as_ref().ok_or("play")?.link;
    assert!(link.quest_tracker_visible());
    assert!(link.imbue_panel().tracker_open);
    assert_eq!(
        app.world().resource::<super::super::PreyTracker>().visible,
        Some(generation)
    );
    link.quest_close_tracker();
    link.imbue_tracker_close();
    app.world_mut()
        .resource_mut::<super::super::PreyTracker>()
        .toggle(generation);
    app.update();
    let link = &app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link;
    assert!(!link.quest_tracker_visible());
    assert!(!link.imbue_panel().tracker_open);
    assert!(
        app.world()
            .resource::<super::super::PreyTracker>()
            .visible
            .is_none()
    );
    let mut layout = SidebarWidgets::default();
    layout.preview_layout();
    assert!(layout.left && layout.extra);
    assert_eq!(
        layout.entry(Widget::Skills).and_then(|e| e.height),
        Some(372.)
    );
    assert!(
        layout
            .entry(Widget::AnalyticsSelector)
            .is_some_and(|e| !e.open)
    );
    Ok(())
}
