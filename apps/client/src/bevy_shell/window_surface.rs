//! Keeps the client open when Windows refuses to resize the picture of its window.
//!
//! Direct3D sometimes rejects the new size while the window changes. The old surface is lost
//! then, but the device and everything loaded on it are fine, so a new surface is enough.
use bevy::{
    prelude::*,
    render::{
        RenderApp,
        error_handler::{ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy},
        view::{ExtractedWindow, SurfaceData},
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
    if app.get_sub_app(RenderApp).is_some() {
        app.insert_resource(RenderErrorHandler(handle));
    }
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
}
