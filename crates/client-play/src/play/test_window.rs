//! What the tests of the game logic need from the window code of `oteryn-client`.
//!
//! The bodies of these tests are here, with the private state they read. The window is in another
//! package, so with `cfg(bevy_shell)` that package runs them (`apps/client/src/window_tests.rs`)
//! after it has given its fixtures to `install`.
use super::{Outbox, PlayLink, SettingsState};
use crate::combat_input::PlayCommand;
use oteryn_client_runtime::weapon_proficiency::ModificationOperation;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Submission;
use std::{future::Future, pin::Pin, sync::OnceLock};
use tokio::sync::{mpsc::UnboundedReceiver, oneshot};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type App = Box<dyn TestWindow>;
pub type Pending<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;
pub type Submit<'a> = Box<dyn FnOnce(&mut dyn FnMut()) + 'a>;

/// A window under test. A control is known by the bits of its entity.
pub trait TestWindow {
    fn update(&mut self);
    /// Runs only the last schedule of a frame.
    fn post_update(&mut self);
    fn open_spells(&mut self);
    /// The control that carries this caption.
    fn control(&mut self, caption: &str) -> Option<u64>;
    fn named(&mut self, name: &str) -> Option<u64>;
    fn texts(&mut self) -> Vec<String>;
    fn scrolled(&mut self) -> bool;
    fn enabled(&mut self, control: u64) -> bool;
    fn activate(&mut self, control: u64);
    fn choose(&mut self, control: u64, value: usize);
    fn check(&mut self, control: u64, value: bool);
}

pub trait WindowFixtures: Sync {
    fn offline_training_logout_status(&self, link: PlayLink) -> Result<String, String>;
    fn lifecycle_app(&self, link: PlayLink, journal: bool) -> Result<App, Error>;
    fn paging_sweep_app(&self, link: PlayLink, window: &str) -> Result<App, Error>;
    fn house_bid_refresh(&self, link: PlayLink) -> Result<PlayLink, String>;
    fn force_disconnect_choice(&self, link: PlayLink) -> Result<String, String>;
    fn bound_imbue_apply(&self, link: PlayLink) -> Result<PlayLink, String>;
    fn timed_item(&self, link: PlayLink, target: oteryn_session::ItemHandle) -> Result<(), String>;
    fn aldo_repair(&self, link: PlayLink) -> Result<(), String>;
    fn three_rows(&self, settings: &mut SettingsState, enabled: bool) -> Result<(), String>;
    fn proficiency_open_text(&self, link: PlayLink) -> Result<Vec<String>, String>;
    fn proficiency_houses_world_edit(
        &self,
        link: &PlayLink,
        world: &str,
        action: &str,
        show_notice: bool,
    ) -> Result<(), String>;
    fn proficiency_close_head(
        &self,
        link: PlayLink,
        first: &str,
        second: &str,
    ) -> Result<(), String>;
    fn proficiency_deferred_close(
        &self,
        link: PlayLink,
        commands: UnboundedReceiver<PlayCommand>,
        outbox: &Outbox,
        control: &str,
        outcomes: [&str; 2],
    ) -> Result<(), String>;
    fn proficiency_reconnect_instruction(&self, link: PlayLink) -> Pending<'static>;
    fn proficiency_notice_key(&self, link: &PlayLink) -> Result<Option<[u8; 41]>, String>;
    fn proficiency_submit<'a>(
        &self,
        link: &'a PlayLink,
        submission: Submission,
        perk: u8,
    ) -> Pending<'a>;
    fn proficiency_notice_after_return<'a>(
        &self,
        link: PlayLink,
        handoff: Pending<'a>,
    ) -> Pending<'a>;
    fn proficiency_options_forget<'a>(
        &self,
        link: PlayLink,
        remember: bool,
        marker_failure: bool,
        submit: Submit<'a>,
        refusal: Pending<'a>,
    ) -> Pending<'a>;
    fn proficiency_forget_guidance<'a>(
        &self,
        link: PlayLink,
        remember: bool,
        marker_failure: bool,
        submit: Submit<'a>,
    ) -> Pending<'a>;
    fn proficiency_forget_while_writing<'a>(
        &self,
        link: PlayLink,
        operation: ModificationOperation,
        started: oneshot::Receiver<()>,
        resume: oneshot::Sender<()>,
        submit: Submit<'a>,
    ) -> Pending<'a>;
}

static FIXTURES: OnceLock<&'static dyn WindowFixtures> = OnceLock::new();

/// Every window test calls this; the first call decides.
pub fn install(fixtures: &'static dyn WindowFixtures) {
    let _ = FIXTURES.set(fixtures);
}

pub(crate) fn fixtures() -> Result<&'static dyn WindowFixtures, String> {
    FIXTURES
        .get()
        .copied()
        .ok_or_else(|| "this test runs from oteryn-client, which has the window".to_owned())
}

pub fn offline_training_logout_status(link: PlayLink) -> Result<String, String> {
    fixtures()?.offline_training_logout_status(link)
}

impl SettingsState {
    pub fn apply_three_rows_checkbox_for_test(&mut self, enabled: bool) -> Result<(), String> {
        fixtures()?.three_rows(self, enabled)
    }
}

impl PlayLink {
    pub fn fixture_house_bid_refresh(self) -> Result<Self, String> {
        fixtures()?.house_bid_refresh(self)
    }

    pub fn fixture_force_disconnect_choice(self) -> Result<String, String> {
        fixtures()?.force_disconnect_choice(self)
    }

    pub fn fixture_activate_bound_imbue_apply(self) -> Result<Self, String> {
        fixtures()?.bound_imbue_apply(self)
    }

    pub fn click_bevy_timed_item(self, target: oteryn_session::ItemHandle) -> Result<(), String> {
        fixtures()?.timed_item(self, target)
    }

    pub fn click_bevy_aldo_repair(self) -> Result<(), String> {
        fixtures()?.aldo_repair(self)
    }

    pub fn test_proficiency_open_text(self) -> Result<Vec<String>, String> {
        fixtures()?.proficiency_open_text(self)
    }

    pub fn test_proficiency_after_houses_world_edit(
        &self,
        world: &str,
        action: &str,
        show_notice: bool,
    ) -> Result<(), String> {
        fixtures()?.proficiency_houses_world_edit(self, world, action, show_notice)
    }

    pub fn test_proficiency_close_recovery_head(
        self,
        first: &str,
        second: &str,
    ) -> Result<(), String> {
        fixtures()?.proficiency_close_head(self, first, second)
    }

    pub fn test_proficiency_deferred_close(
        self,
        commands: UnboundedReceiver<PlayCommand>,
        outbox: &Outbox,
        control: &str,
        first: &str,
        second: &str,
    ) -> Result<(), String> {
        fixtures()?.proficiency_deferred_close(self, commands, outbox, control, [first, second])
    }

    pub async fn test_proficiency_render_reconnect_instruction(self) -> Result<(), String> {
        fixtures()?.proficiency_reconnect_instruction(self).await
    }

    pub fn test_proficiency_rendered_notice_key(&self) -> Result<Option<[u8; 41]>, String> {
        fixtures()?.proficiency_notice_key(self)
    }

    pub async fn test_proficiency_submit_from_panel(
        &self,
        submission: Submission,
        perk: u8,
    ) -> Result<(), String> {
        fixtures()?.proficiency_submit(self, submission, perk).await
    }

    pub async fn test_proficiency_notice_after_room_return(
        self,
        handoff: impl AsyncFnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let link = self.bevy_item_details_link();
        let handoff: Pending<'_> = Box::pin(async move { handoff(&link).await });
        fixtures()?
            .proficiency_notice_after_return(self, handoff)
            .await
    }

    pub async fn test_proficiency_projected_options_forget(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut()),
        wait_for_refusal: impl AsyncFnOnce(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let link = self.bevy_item_details_link();
        let refusal: Pending<'_> = Box::pin(async move { wait_for_refusal(&link).await });
        let submit: Submit<'_> = Box::new(submit);
        fixtures()?
            .proficiency_options_forget(self, remember, marker_failure, submit, refusal)
            .await
    }

    pub async fn test_proficiency_forget_guidance(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut()),
    ) -> Result<(), String> {
        let submit: Submit<'_> = Box::new(submit);
        fixtures()?
            .proficiency_forget_guidance(self, remember, marker_failure, submit)
            .await
    }

    pub async fn test_proficiency_forget_while_writing(
        self,
        operation: ModificationOperation,
        started: oneshot::Receiver<()>,
        resume: oneshot::Sender<()>,
        submit: impl FnOnce(&mut dyn FnMut()),
    ) -> Result<(), String> {
        let submit: Submit<'_> = Box::new(submit);
        fixtures()?
            .proficiency_forget_while_writing(self, operation, started, resume, submit)
            .await
    }
}
