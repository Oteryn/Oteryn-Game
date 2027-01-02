//! Runs the tests of `oteryn-client-play` that need the window, and lends them the window.
//!
//! Their bodies stay beside the game logic whose private state they read. The traits give the
//! window tests in this package a way to keep each fixture beside the window code it drives.
use crate::{
    bevy_shell,
    combat_input::PlayCommand,
    play::{
        Outbox, PlayLink, SettingsState,
        test_window::{self, Error, Pending, Submit, TestWindow, WindowFixtures},
    },
};
use bevy::{
    prelude::*,
    ui::InteractionDisabled,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_runtime::weapon_proficiency::ModificationOperation;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Submission;
use oteryn_session::ItemHandle;
use tokio::sync::{mpsc::UnboundedReceiver, oneshot};

type AnyResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(crate) trait HouseFixtures: Sized {
    fn fixture_house_bid_refresh(self) -> Result<Self, String>;
    fn fixture_force_disconnect_choice(self) -> Result<String, String>;
}
pub(crate) trait ThreeRowsFixture {
    fn apply_three_rows_checkbox_for_test(&mut self, enabled: bool) -> AnyResult;
}
pub(crate) trait ImbueFixture: Sized {
    fn fixture_activate_bound_imbue_apply(self) -> Result<Self, String>;
}
pub(crate) trait AldoRepairFixture: Sized {
    fn click_bevy_aldo_repair(self) -> AnyResult;
}
pub(crate) trait TimedItemFixture: Sized {
    fn click_bevy_timed_item(self, target: ItemHandle) -> AnyResult;
}
pub(crate) trait ProficiencyTextFixture: Sized {
    fn test_proficiency_open_text(self) -> Result<Vec<String>, String>;
}
pub(crate) trait ProficiencyHousesFixture {
    fn test_proficiency_after_houses_world_edit(
        &self,
        world: &str,
        action: &str,
        show_notice: bool,
    ) -> Result<(), String>;
}
pub(crate) trait ProficiencyOptionsFixture: Sized {
    async fn test_proficiency_projected_options_forget(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut()),
        refusal: impl Future<Output = Result<(), String>>,
    ) -> Result<(), String>;
}
pub(crate) trait ProficiencyNoticeFixtures: Sized {
    async fn test_proficiency_submit_from_panel(
        &self,
        submission: Submission,
        perk: u8,
    ) -> Result<(), String>;
    fn test_proficiency_rendered_notice_key(&self) -> Result<Option<[u8; 41]>, String>;
    async fn test_proficiency_notice_after_room_return(
        self,
        handoff: impl Future<Output = Result<(), String>>,
    ) -> Result<(), String>;
}
pub(crate) trait ProficiencyCloseFixture: Sized {
    fn test_proficiency_close_recovery_head(self, first: &str, second: &str) -> Result<(), String>;
}
pub(crate) trait ProficiencyDeferredCloseFixture: Sized {
    fn test_proficiency_deferred_close(
        self,
        commands: UnboundedReceiver<PlayCommand>,
        outbox: &Outbox,
        control: &str,
        first: &str,
        second: &str,
    ) -> Result<(), String>;
}
pub(crate) trait ProficiencyReconnectFixture: Sized {
    async fn test_proficiency_render_reconnect_instruction(self) -> Result<(), String>;
}
pub(crate) trait ProficiencyGuidanceFixture: Sized {
    async fn test_proficiency_forget_guidance(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut(&mut App), &mut App),
    ) -> Result<(), String>;
}
pub(crate) trait ProficiencyWriteFixture: Sized {
    async fn test_proficiency_forget_while_writing(
        self,
        operation: ModificationOperation,
        started: oneshot::Receiver<()>,
        resume: oneshot::Sender<()>,
        submit: impl FnOnce(&mut dyn FnMut(&mut App), &mut App),
    ) -> Result<(), String>;
}

/// The window of the status effect tests, and those tests.
#[path = "features/0276-condition-status/tests/support.rs"]
pub(crate) mod status_support;

#[path = "features/0276-condition-status/tests/play.rs"]
mod feature_0276_condition_status;
#[path = "features/0277-rest-status/tests/play.rs"]
mod feature_0277_rest_status;
#[path = "features/0278-battle-instinct-status/tests/play.rs"]
mod feature_0278_battle_instinct_status;
#[path = "features/0384-mechanics-status/tests/play.rs"]
mod feature_0384_mechanics_status;

/// The tests of `oteryn_client_play::play` that need the window.
mod play;

struct Window(App);

impl TestWindow for Window {
    fn update(&mut self) {
        self.0.update();
    }

    fn post_update(&mut self) {
        self.0.world_mut().run_schedule(PostUpdate);
    }

    fn open_spells(&mut self) {
        bevy_shell::lifecycle_open_journal(&mut self.0);
    }

    fn control(&mut self, caption: &str) -> Option<u64> {
        self.0
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(self.0.world())
            .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent().to_bits()))
    }

    fn named(&mut self, name: &str) -> Option<u64> {
        self.0
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(self.0.world())
            .find_map(|(entity, found)| (found.as_str() == name).then_some(entity.to_bits()))
    }

    fn texts(&mut self) -> Vec<String> {
        self.0
            .world_mut()
            .query::<&Text>()
            .iter(self.0.world())
            .map(|text| text.0.clone())
            .collect()
    }

    fn scrolled(&mut self) -> bool {
        self.0
            .world_mut()
            .query::<&ScrollPosition>()
            .iter(self.0.world())
            .any(|place| place.0 != Vec2::ZERO)
    }

    fn enabled(&mut self, control: u64) -> bool {
        self.0
            .world()
            .get::<InteractionDisabled>(Entity::from_bits(control))
            .is_none()
    }

    fn activate(&mut self, control: u64) {
        self.0.world_mut().trigger(Activate {
            entity: Entity::from_bits(control),
        });
    }

    fn choose(&mut self, control: u64, value: usize) {
        self.0.world_mut().trigger(ValueChange {
            source: Entity::from_bits(control),
            value,
            is_final: true,
        });
    }

    fn check(&mut self, control: u64, value: bool) {
        self.0.world_mut().trigger(ValueChange {
            source: Entity::from_bits(control),
            value,
            is_final: true,
        });
    }
}

struct Fixtures;

fn text(error: Box<dyn std::error::Error>) -> String {
    error.to_string()
}

impl WindowFixtures for Fixtures {
    fn offline_training_logout_status(&self, link: PlayLink) -> Result<String, String> {
        bevy_shell::offline_training_logout_status(link)
    }

    fn lifecycle_app(&self, link: PlayLink, journal: bool) -> Result<test_window::App, Error> {
        Ok(Box::new(Window(bevy_shell::lifecycle_app(link, journal)?)))
    }

    fn paging_sweep_app(&self, link: PlayLink, window: &str) -> Result<test_window::App, Error> {
        Ok(Box::new(Window(bevy_shell::paging_sweep_app(
            link, window,
        )?)))
    }

    fn house_bid_refresh(&self, link: PlayLink) -> Result<PlayLink, String> {
        HouseFixtures::fixture_house_bid_refresh(link)
    }

    fn force_disconnect_choice(&self, link: PlayLink) -> Result<String, String> {
        HouseFixtures::fixture_force_disconnect_choice(link)
    }

    fn bound_imbue_apply(&self, link: PlayLink) -> Result<PlayLink, String> {
        ImbueFixture::fixture_activate_bound_imbue_apply(link)
    }

    fn timed_item(&self, link: PlayLink, target: ItemHandle) -> Result<(), String> {
        TimedItemFixture::click_bevy_timed_item(link, target).map_err(text)
    }

    fn aldo_repair(&self, link: PlayLink) -> Result<(), String> {
        AldoRepairFixture::click_bevy_aldo_repair(link).map_err(text)
    }

    fn three_rows(&self, settings: &mut SettingsState, enabled: bool) -> Result<(), String> {
        ThreeRowsFixture::apply_three_rows_checkbox_for_test(settings, enabled).map_err(text)
    }

    fn proficiency_open_text(&self, link: PlayLink) -> Result<Vec<String>, String> {
        ProficiencyTextFixture::test_proficiency_open_text(link)
    }

    fn proficiency_houses_world_edit(
        &self,
        link: &PlayLink,
        world: &str,
        action: &str,
        show_notice: bool,
    ) -> Result<(), String> {
        ProficiencyHousesFixture::test_proficiency_after_houses_world_edit(
            link,
            world,
            action,
            show_notice,
        )
    }

    fn proficiency_close_head(
        &self,
        link: PlayLink,
        first: &str,
        second: &str,
    ) -> Result<(), String> {
        ProficiencyCloseFixture::test_proficiency_close_recovery_head(link, first, second)
    }

    fn proficiency_deferred_close(
        &self,
        link: PlayLink,
        commands: UnboundedReceiver<PlayCommand>,
        outbox: &Outbox,
        control: &str,
        [first, second]: [&str; 2],
    ) -> Result<(), String> {
        ProficiencyDeferredCloseFixture::test_proficiency_deferred_close(
            link, commands, outbox, control, first, second,
        )
    }

    fn proficiency_reconnect_instruction(&self, link: PlayLink) -> Pending<'static> {
        Box::pin(ProficiencyReconnectFixture::test_proficiency_render_reconnect_instruction(link))
    }

    fn proficiency_notice_key(&self, link: &PlayLink) -> Result<Option<[u8; 41]>, String> {
        ProficiencyNoticeFixtures::test_proficiency_rendered_notice_key(link)
    }

    fn proficiency_submit<'a>(
        &self,
        link: &'a PlayLink,
        submission: Submission,
        perk: u8,
    ) -> Pending<'a> {
        Box::pin(
            ProficiencyNoticeFixtures::test_proficiency_submit_from_panel(link, submission, perk),
        )
    }

    fn proficiency_notice_after_return<'a>(
        &self,
        link: PlayLink,
        handoff: Pending<'a>,
    ) -> Pending<'a> {
        Box::pin(
            ProficiencyNoticeFixtures::test_proficiency_notice_after_room_return(link, handoff),
        )
    }

    fn proficiency_options_forget<'a>(
        &self,
        link: PlayLink,
        remember: bool,
        marker_failure: bool,
        submit: Submit<'a>,
        refusal: Pending<'a>,
    ) -> Pending<'a> {
        Box::pin(
            ProficiencyOptionsFixture::test_proficiency_projected_options_forget(
                link,
                remember,
                marker_failure,
                submit,
                refusal,
            ),
        )
    }

    fn proficiency_forget_guidance<'a>(
        &self,
        link: PlayLink,
        remember: bool,
        marker_failure: bool,
        submit: Submit<'a>,
    ) -> Pending<'a> {
        Box::pin(
            ProficiencyGuidanceFixture::test_proficiency_forget_guidance(
                link,
                remember,
                marker_failure,
                |apply: &mut dyn FnMut(&mut App), app: &mut App| submit(&mut || apply(app)),
            ),
        )
    }

    fn proficiency_forget_while_writing<'a>(
        &self,
        link: PlayLink,
        operation: ModificationOperation,
        started: oneshot::Receiver<()>,
        resume: oneshot::Sender<()>,
        submit: Submit<'a>,
    ) -> Pending<'a> {
        Box::pin(
            ProficiencyWriteFixture::test_proficiency_forget_while_writing(
                link,
                operation,
                started,
                resume,
                |apply: &mut dyn FnMut(&mut App), app: &mut App| submit(&mut || apply(app)),
            ),
        )
    }
}

/// Lends the window to the game-logic tests of this process.
pub(crate) fn install() {
    test_window::install(&Fixtures);
}
