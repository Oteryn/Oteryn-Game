//! Keeps the client open when Windows refuses to resize the picture of its window.
//!
//! Direct3D sometimes rejects the new size while the window changes. The old surface is lost
//! then, but the device and everything loaded on it are fine, so a new surface is enough.
//!
//! It rejects it whenever anything still holds the last picture of the window, and a camera that
//! was switched off does: the camera of the map is off until the map has its place on the screen.
//! Bevy lets only the drawing cameras go of the window, so here every camera lets go of it.
use bevy::{
    camera::NormalizedRenderTarget,
    prelude::*,
    render::{
        Render, RenderApp, RenderSystems,
        camera::ExtractedCamera,
        error_handler::{ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy},
        view::{ExtractedWindow, SurfaceData, ViewTarget, create_surfaces},
    },
};
use std::time::{Duration, Instant};

/// So many new surfaces in one burst; after that the window really cannot be drawn.
const ATTEMPTS: u8 = 5;
const BURST: Duration = Duration::from_secs(5);

#[derive(Resource)]
struct Attempts {
    since: Instant,
    count: u8,
}

pub(super) fn install(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(
            Render,
            let_go
                .in_set(RenderSystems::PrepareViews)
                .before(create_surfaces),
        );
        app.insert_resource(RenderErrorHandler(handle));
    }
}

/// `prepare_view_targets` gives every drawing camera its target again in the same frame.
fn let_go(
    cameras: Query<(Entity, Option<&ExtractedCamera>), With<ViewTarget>>,
    mut commands: Commands,
) {
    for (entity, camera) in &cameras {
        if may_hold_a_window(camera) {
            commands.entity(entity).try_remove::<ViewTarget>();
        }
    }
}

/// A camera that was switched off has no `ExtractedCamera`, but keeps its last target.
fn may_hold_a_window(camera: Option<&ExtractedCamera>) -> bool {
    camera.is_none_or(|camera| matches!(camera.target, Some(NormalizedRenderTarget::Window(_))))
}

fn handle(error: &RenderError, main: &mut World, render: &mut World) -> RenderErrorPolicy {
    if !is_surface(error) || !may_retry(main, Instant::now()) {
        return RenderErrorHandler::default().0(error, main, render);
    }
    warn!("The window gets a new surface");
    let mut windows = render.query::<(Entity, &mut ExtractedWindow)>();
    let mut lost = Vec::new();
    for (entity, mut window) in windows.iter_mut(render) {
        window.swap_chain_texture = None;
        window.swap_chain_texture_view = None;
        lost.push(entity);
    }
    for entity in lost {
        render.entity_mut(entity).remove::<SurfaceData>();
    }
    // Whatever still holds the old picture keeps Windows from giving the window a new one.
    let mut targets = render.query_filtered::<Entity, With<ViewTarget>>();
    let targets: Vec<_> = targets.iter(render).collect();
    for entity in targets {
        render.entity_mut(entity).remove::<ViewTarget>();
    }
    RenderErrorPolicy::Ignore
}

fn is_surface(error: &RenderError) -> bool {
    matches!(error.ty, ErrorType::Validation) && error.description.contains("Surface::configure")
}

fn may_retry(main: &mut World, now: Instant) -> bool {
    let mut attempts = main.get_resource_or_insert_with(|| Attempts {
        since: now,
        count: 0,
    });
    if now.duration_since(attempts.since) > BURST {
        attempts.since = now;
        attempts.count = 0;
    }
    attempts.count = attempts.count.saturating_add(1);
    attempts.count <= ATTEMPTS
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{ecs::schedule::ScheduleLabel, window::WindowRef};

    fn refused(text: &str) -> RenderError {
        RenderError {
            ty: ErrorType::Validation,
            description: text.into(),
            source: None,
        }
    }

    fn closes(world: &World) -> bool {
        !world.resource::<Messages<AppExit>>().is_empty()
    }

    #[test]
    fn a_refused_resize_keeps_the_client_open() {
        let (mut main, mut render) = (World::new(), World::new());
        main.init_resource::<Messages<AppExit>>();
        // The text of the crash of 2026-12-30.
        let resize = refused("Validation Error\n\nCaused by:\n  In Surface::configure\n");
        for _ in 0..ATTEMPTS {
            assert!(matches!(
                handle(&resize, &mut main, &mut render),
                RenderErrorPolicy::Ignore
            ));
        }
        assert!(!closes(&main));
        // A window that cannot be drawn at all still ends the client.
        assert!(matches!(
            handle(&resize, &mut main, &mut render),
            RenderErrorPolicy::StopRendering
        ));
        assert!(closes(&main));
        // The next resize, later in the game, starts anew.
        let later = Instant::now() + BURST * 2;
        assert!(may_retry(&mut main, later));
    }

    #[test]
    fn other_render_errors_still_end_the_client() {
        let (mut main, mut render) = (World::new(), World::new());
        main.init_resource::<Messages<AppExit>>();
        assert!(matches!(
            handle(&refused("In Queue::submit"), &mut main, &mut render),
            RenderErrorPolicy::StopRendering
        ));
        assert!(closes(&main));
    }

    fn camera(target: NormalizedRenderTarget) -> ExtractedCamera {
        ExtractedCamera {
            target: Some(target),
            physical_viewport_size: None,
            physical_target_size: None,
            viewport: None,
            schedule: Render.intern(),
            order: 0,
            output_mode: default(),
            msaa_writeback: default(),
            clear_color: default(),
            sorted_camera_index_for_target: 0,
            exposure: 1.,
            hdr: false,
        }
    }

    #[test]
    fn every_camera_that_can_hold_the_window_lets_go_of_it() {
        // Switched off, like the camera of the map before the map has its place.
        assert!(may_hold_a_window(None));
        let window = WindowRef::Primary.normalize(Some(Entity::PLACEHOLDER));
        assert!(window.is_some_and(|window| may_hold_a_window(Some(&camera(
            NormalizedRenderTarget::Window(window)
        )))));
        // The map draws into its own picture, which the window does not wait for.
        assert!(!may_hold_a_window(Some(&camera(
            NormalizedRenderTarget::Image(Handle::<Image>::default().into())
        ))));
    }
}
