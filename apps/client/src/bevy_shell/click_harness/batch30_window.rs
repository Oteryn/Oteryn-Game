//! A window of the client that runs without the game, under the same pointer.
use super::{Client, TestResult};
use crate::{bevy_shell::render_settings::no_gui_plugins, play::play_channel};
use bevy::{prelude::*, window::PrimaryWindow, winit::RawWinitWindowEvent};

impl Client {
    /// Starts a window of this size with what `install` puts into it.
    pub fn standalone(
        [width, height]: [u32; 2],
        install: impl FnOnce(&mut App),
    ) -> TestResult<Self> {
        let (_, commands, outbox) = play_channel();
        let mut app = App::new();
        app.add_plugins(
            no_gui_plugins()
                .disable::<bevy::log::LogPlugin>()
                .disable::<bevy::ui_widgets::ButtonPlugin>(),
        )
        .add_message::<RawWinitWindowEvent>();
        install(&mut app);
        let world = app.world_mut();
        world
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(world)?
            .resolution
            .set_physical_resolution(width, height);
        app.finish();
        app.cleanup();
        let size = UVec2::new(width, height);
        let mut client = Self {
            app,
            commands,
            outbox,
            size,
            cursor: Vec2::ZERO,
        };
        client.wait("the window laid out at its size", |app| {
            let world = app.world_mut();
            world
                .query::<&Camera>()
                .iter(world)
                .any(|camera| camera.physical_target_size() == Some(size))
        })?;
        Ok(client)
    }
}
