//! Builds the Bevy app of the client window.
use super::*;

pub(super) fn build_app(
    options: Options,
    owner: HostOwner,
    plugins: bevy::app::PluginGroupBuilder,
) -> App {
    let mut app = App::new();
    install_font_fallback(&mut app, &options.ui_assets);
    app.insert_resource(ui::OptionalArt::scan(&options.ui_assets));
    app.insert_resource(local_art::LocalArt::from_env());
    if options.smoke {
        app.add_systems(Update, smoke_exit);
    }
    // A smoke run or a run without a window leaves the player's layout file alone.
    let layout = game_ui::layout::LayoutStore::load(
        options
            .preferences
            .as_ref()
            .filter(|_| !options.smoke && !options.no_gui)
            .map(|path| path.with_file_name("client-window-layout.json")),
    );
    app.add_plugins(
        plugins
            .disable::<bevy::ui_widgets::ButtonPlugin>()
            .set(AssetPlugin {
                file_path: options.ui_assets.to_string_lossy().into_owned(),
                ..default()
            })
            .set(bevy::winit::WinitPlugin {
                run_on_any_thread: cfg!(test),
            })
            .set(ImagePlugin::default_nearest())
            .set(layout.primary_window_plugin())
            .set(diagnostics::log_plugin(&owner)),
    )
    .add_plugins((
        oteryn_client_ui_bevy::GlobalUiPlugin,
        primary_button::PrimaryButtonPlugin,
        bevy::input_focus::tab_navigation::TabNavigationPlugin,
    ))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_non_send(owner)
    .insert_resource(layout)
    .insert_resource(audit::AuditOutput::new(options.ui_audit))
    .init_resource::<scene::SceneCache>()
    .init_resource::<scene::typing::DrawTyping>()
    .init_resource::<speech_bubbles::SpeechBubbles>()
    .init_resource::<game_ui::viewport::WorldViewport>()
    .add_systems(
        Startup,
        (
            ui::setup,
            game_ui::setup,
            game_ui::viewport::setup,
            login::setup,
            selection::setup,
        )
            .chain(),
    )
    .add_systems(PreUpdate, selection::poll.before(poll_owner))
    .add_systems(PreUpdate, poll_owner)
    .add_systems(
        Update,
        (
            login::keyboard,
            login::project,
            selection::keyboard,
            selection::project,
            ui::keyboard,
            ui::project,
            ui::project_toolbar,
            ui::project_manager,
            project_window,
            game_ui::project,
            scene::project,
            speech_bubbles::project,
            scene::typing::project,
        )
            .chain(),
    )
    .add_systems(
        PostUpdate,
        (
            (
                game_ui::viewport::project,
                game_ui::viewport::project_backdrop,
            )
                .chain(),
            selection::reveal_selection,
        )
            .after(bevy::ui::UiSystems::PostLayout),
    )
    .add_systems(PostUpdate, audit::write.after(bevy::ui::UiSystems::Layout))
    .init_non_send::<screenshots::Writes>()
    .add_systems(
        PostUpdate,
        audit::capture_on_key.after(game_ui::viewport::project),
    );
    app.init_non_send::<input::NativeInput>().add_systems(
        Update,
        input::route
            .before(login::keyboard)
            .before(selection::keyboard)
            .before(ui::keyboard)
            .before(ui::project),
    );
    app.add_systems(
        PreUpdate,
        input::side_buttons::press_keys.before(bevy::input::InputSystems),
    );
    account_services::install(&mut app);
    audio::install(&mut app);
    creature_bars::install(&mut app);
    if !options.no_gui && !options.smoke {
        ui::toolbar::widget_styles::install_defaults(&mut app);
        #[cfg(feature = "live-ui")]
        ui::toolbar::editor::install(&mut app);
        #[cfg(feature = "dev-tools")]
        dev_tools::install(&mut app);
    }
    app.add_plugins(diagnostics::DiagnosticsPlugin);
    if !options.no_gui && !options.smoke {
        diagnostics::gpu::install(&mut app);
    }
    exit::install(&mut app);
    frame_pacing::install(&mut app);
    frame_profile::install(&mut app);
    game_ui::install(&mut app);
    gameplay_dialogs::install(&mut app);
    health_circle::install(&mut app);
    hints::install(&mut app);
    local_art::skin::install(&mut app);
    login::install(&mut app);
    scene::picture::install(&mut app);
    scene::smooth::install(&mut app);
    scene::upload::install(&mut app);
    preview_selection::install(&mut app);
    text_messages::install(&mut app);
    updater::install(&mut app, Some(options.ui_assets.clone()));
    window_drag::install(&mut app);
    window_surface::install(&mut app);
    // These schedules contain hundreds of short systems, many serialized on
    // HostOwner. Avoid per-system worker handoffs while retaining the render
    // thread and parallel jobs inside each system.
    #[cfg(any(windows, feature = "parallel-ecs"))]
    if !options.no_gui && std::env::var_os("OTERYN_PARALLEL_SCHEDULES").is_none() {
        use bevy::ecs::schedule::SingleThreadedExecutor;
        use bevy::render::{Render, RenderApp};
        app.edit_schedule(Update, |s| {
            s.set_executor(SingleThreadedExecutor::new());
        });
        app.edit_schedule(PostUpdate, |s| {
            s.set_executor(SingleThreadedExecutor::new());
        });
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render.edit_schedule(Render, |s| {
                s.set_executor(SingleThreadedExecutor::new());
            });
        }
    }
    app
}

/// Ends a `--smoke` run once the window has drawn a few frames.
pub(super) fn smoke_exit(mut frames: Local<u8>, mut exit: MessageWriter<AppExit>) {
    *frames = frames.saturating_add(1);
    if *frames == 3 {
        exit.write(AppExit::Success);
    }
}

pub(super) fn poll_owner(
    mut owner: NonSendMut<HostOwner>,
    window: Query<&Window, With<PrimaryWindow>>,
    viewport: Res<game_ui::viewport::WorldViewport>,
    mut exit: MessageWriter<AppExit>,
) {
    if owner.phase != owner::Phase::Closed
        && let Ok(window) = window.single()
    {
        let size = if viewport.size.x > 0 && viewport.size.y > 0 {
            viewport.size.to_array()
        } else {
            [window.physical_width(), window.physical_height()]
        };
        owner.poll(size);
        if owner.phase == owner::Phase::Closed {
            exit.write(AppExit::Success);
        }
    }
}
