//! Test-only pointer driver over the whole client: production layout, picking and widgets.
//! A control is clicked only where a player could: visible, sized, inside the window and on top.
use super::{
    Options, build_app,
    game_ui::layout::LayoutStore,
    owner::{ActivePlay, HostOwner, Phase},
};
use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink, PlayView, play_channel},
};
use bevy::{
    input::ButtonState, prelude::*, ui::InteractionDisabled, window::PrimaryWindow,
    winit::RawWinitWindowEvent,
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

mod batch10_wheel;
mod batch19_pointer;
mod batch30_window;
mod batch31_touch;
mod checks;
mod held_drag;
pub(in crate::bevy_shell) mod options_page;
mod player_input;
pub(in crate::bevy_shell) mod player_keys;
mod pointer;
mod tests;
mod world;

pub(in crate::bevy_shell) use player_input::{actor, show_actors};

pub(in crate::bevy_shell) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The two window sizes the reachability tests cover.
pub(in crate::bevy_shell) const SIZES: [[u32; 2]; 2] = [[1280, 720], [1920, 1080]];

/// The windows the layout tests measure on: a large one and the smallest one a dialog must fit.
/// The client starts at 1:1 there, because the sizes come from the original at 100%.
pub(in crate::bevy_shell) const SCREENS: [[u32; 2]; 2] = [[1444, 1328], [1024, 768]];

/// Lets one UI pixel be one pixel of a window of this size, as in the original at 100%.
pub(in crate::bevy_shell) fn one_to_one(owner: &mut HostOwner, [width, height]: [u32; 2]) {
    let size = Vec2::new(width as f32, height as f32);
    let scale = |percent| super::render_settings::responsive_scale(size, f32::from(percent) / 100.);
    let percent = (50..=200_u16).find(|percent| scale(*percent) == 1.);
    owner.settings.preferences.interface_scale = percent.unwrap_or(100);
}

/// How long a control or a command may take to appear before the test reports it missing.
const DEADLINE: Duration = Duration::from_secs(5);

/// The running client in the game, with the session's end of its channel.
pub(in crate::bevy_shell) struct Client {
    pub app: App,
    pub commands: UnboundedReceiver<PlayCommand>,
    pub outbox: Outbox,
    size: UVec2,
    cursor: Vec2,
}

/// Runs a whole-client scenario on a stack that holds it.
pub(in crate::bevy_shell) fn scenario(
    test: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || test().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "client scenario thread failed")?
        .map_err(Into::into)
}

impl Client {
    /// Starts the client in the game at the window size; `prepare` sets server and saved state.
    pub fn new(
        size: [u32; 2],
        prepare: impl FnOnce(&mut HostOwner, &Outbox) -> TestResult,
    ) -> TestResult<Self> {
        Self::start(size, |_| {}, prepare)
    }

    /// As `new`, with the places that an earlier run left in the layout file.
    pub fn with_layout(
        size: [u32; 2],
        layout: LayoutStore,
        prepare: impl FnOnce(&mut HostOwner, &Outbox) -> TestResult,
    ) -> TestResult<Self> {
        let install = |app: &mut App| {
            app.insert_resource(layout);
        };
        Self::start(size, install, prepare)
    }

    /// As `new`, with the bars and the language that `run_host` gives the entry screens. The
    /// language is one for the whole process, so only a test in a process of its own calls this.
    #[cfg(target_os = "linux")]
    pub fn with_entry_bars(
        size: [u32; 2],
        prepare: impl FnOnce(&mut HostOwner, &Outbox) -> TestResult,
    ) -> TestResult<Self> {
        let install = |app: &mut App| {
            super::login::install_chrome(app);
            super::entry_footer::install(app);
        };
        Self::start(size, install, prepare)
    }

    fn start(
        [width, height]: [u32; 2],
        install: impl FnOnce(&mut App),
        prepare: impl FnOnce(&mut HostOwner, &Outbox) -> TestResult,
    ) -> TestResult<Self> {
        let mut owner = HostOwner::new(None)?;
        let (link, commands, outbox) = play_channel();
        link.use_shared_frontend();
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        view.use_shared_frontend();
        owner.play = Some(ActivePlay { view, link });
        owner.phase = Phase::Playing;
        if SCREENS.contains(&[width, height]) {
            one_to_one(&mut owner, [width, height]);
        }
        prepare(&mut owner, &outbox)?;
        let options = Options {
            ui_assets: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("installer/ui-assets"),
            preferences: None,
            ui_audit: None,
            login_settings: None,
            smoke: false,
            no_gui: false,
        };
        let plugins = super::render_settings::no_gui_plugins().disable::<bevy::log::LogPlugin>();
        let mut app = build_app(options, owner, plugins);
        install(&mut app);
        app.add_message::<RawWinitWindowEvent>();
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
        client.wait("the game laid out at the window size", |app| {
            let world = app.world_mut();
            let camera = world
                .query::<&Camera>()
                .iter(world)
                .any(|camera| camera.physical_target_size() == Some(size));
            camera
                && world
                    .get_resource::<super::game_ui::GameRegions>()
                    .and_then(|regions| world.get::<ComputedNode>(regions.world))
                    .is_some_and(|node| node.size().cmpgt(Vec2::ZERO).all())
        })?;
        Ok(client)
    }

    pub fn link(&self) -> TestResult<&PlayLink> {
        let owner = self.app.world().non_send::<HostOwner>();
        Ok(&owner.play.as_ref().ok_or("the session ended")?.link)
    }

    /// Runs frames until the client reaches the state.
    pub fn wait(&mut self, what: &str, mut ready: impl FnMut(&mut App) -> bool) -> TestResult {
        let end = Instant::now() + DEADLINE;
        loop {
            self.app.update();
            if ready(&mut self.app) {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(format!("{}: {what} did not happen", self.size).into());
            }
            std::thread::yield_now();
        }
    }

    /// Forgets the commands sent so far.
    pub fn drain(&mut self) {
        while self.commands.try_recv().is_ok() {}
    }

    /// The next queued command `pick` accepts.
    pub fn command<T>(
        &mut self,
        what: &str,
        mut pick: impl FnMut(PlayCommand) -> Option<T>,
    ) -> TestResult<T> {
        let end = Instant::now() + DEADLINE;
        let mut other = Vec::new();
        loop {
            while let Ok(command) = self.commands.try_recv() {
                let seen = format!("{command:?}");
                if let Some(found) = pick(command) {
                    return Ok(found);
                }
                other.push(seen);
            }
            if Instant::now() >= end {
                return Err(format!("{}: no {what} command, only {other:?}", self.size).into());
            }
            self.app.update();
        }
    }

    /// Waits until the node is laid out where the player sees it and returns its place.
    pub fn shown(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult<(Entity, Rect)> {
        let end = Instant::now() + DEADLINE;
        let mut previous = None;
        // A busy machine can spend the whole time on one frame, which proves no movement.
        let mut frames = 0;
        loop {
            frames += 1;
            self.app.update();
            let place = find(&mut self.app)
                .ok_or_else(|| "is missing or disabled".to_owned())
                .and_then(|entity| Ok((entity, self.place(entity)?)));
            let before = previous;
            if let Ok(place) = place
                && previous.replace(place) == Some(place)
            {
                return Ok(place);
            }
            if Instant::now() >= end && frames > 5 {
                let fault = place
                    .err()
                    .unwrap_or_else(|| format!("keeps moving from {before:?} to {previous:?}"));
                return Err(format!("{}: {what} {fault}", self.size).into());
            }
            std::thread::yield_now();
        }
    }

    /// Moves the pointer onto the control's centre, where it must be enabled and on top.
    pub fn reach(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult<Vec2> {
        // A control that waits for the server is disabled until its state arrives.
        let end = Instant::now() + DEADLINE;
        loop {
            let (entity, place) = self.shown(what, |app| {
                find(app).filter(|entity| app.world().get::<InteractionDisabled>(*entity).is_none())
            })?;
            let point = place.center().round();
            self.move_to(point)?;
            // The frame of the move can lay the control out elsewhere, after its picking.
            if self.place(entity) == Ok(place) {
                self.on_top(what, entity)?;
                return Ok(point);
            }
            if Instant::now() >= end {
                return Err(format!("{}: {what} moves away from the pointer", self.size).into());
            }
        }
    }

    /// Clicks the control with a pointer press and release at its centre.
    pub fn click(&mut self, what: &str, find: impl Fn(&mut App) -> Option<Entity>) -> TestResult {
        self.reach(what, find)?;
        self.button(ButtonState::Pressed)?;
        self.button(ButtonState::Released)
    }

    /// Drags from one control and releases over another, on top with the button still held.
    pub fn drag(
        &mut self,
        from: (&str, impl Fn(&mut App) -> Option<Entity>),
        to: (&str, impl Fn(&mut App) -> Option<Entity>),
    ) -> TestResult {
        self.drag_watched(from, to, |_| Ok(()))
    }

    /// As `drag`; `watch` sees the client over the target before the release.
    pub fn drag_watched(
        &mut self,
        (what, find): (&str, impl Fn(&mut App) -> Option<Entity>),
        (onto, target): (&str, impl Fn(&mut App) -> Option<Entity>),
        watch: impl FnOnce(&mut App) -> TestResult,
    ) -> TestResult {
        let deadline = Instant::now() + DEADLINE;
        let (from, end) = loop {
            let (_, before) = self.shown(onto, &target)?;
            let from = self.reach(what, &find)?;
            // The sidebar can still make room for a window while the pointer goes to the item.
            let (_, end) = self.shown(onto, &target)?;
            if before == end {
                break (from, end);
            }
            if Instant::now() >= deadline {
                return Err(format!("{}: {onto} keeps moving", self.size).into());
            }
        };
        let to = end.center().round();
        self.button(ButtonState::Pressed)?;
        for step in 1..=4_u8 {
            self.move_to(from.lerp(to, f32::from(step) / 4.).round())?;
        }
        let entity = target(&mut self.app).ok_or_else(|| format!("{onto} vanished"))?;
        self.on_top(onto, entity)?;
        watch(&mut self.app)?;
        self.button(ButtonState::Released)
    }
}
