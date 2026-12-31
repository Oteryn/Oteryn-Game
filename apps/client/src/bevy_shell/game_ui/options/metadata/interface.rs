//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::metadata::interface::*;

#[cfg(test)]
impl crate::window_tests::ThreeRowsFixture for crate::play::SettingsState {
    fn apply_three_rows_checkbox_for_test(
        &mut self,
        enabled: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        use super::super::{Control, HostOwner, OptionsState, activate, toggle};
        use bevy::{
            prelude::*,
            ui_widgets::{Activate, ValueChange},
        };

        let mut owner = HostOwner::new(None)?;
        std::mem::swap(&mut owner.settings, self);
        owner.open_graphics();
        let generation = owner.generation();
        let mut app = App::new();
        app.insert_non_send(owner).insert_resource(OptionsState {
            page: Page::ActionBars,
            advanced: true,
            generation: Some(generation),
            ..default()
        });
        let world = app.world_mut();
        let source = world
            .spawn(Control::Check("action_bars.three_rows"))
            .observe(toggle)
            .id();
        world.trigger(ValueChange {
            source,
            value: enabled,
            is_final: true,
        });
        let entity = world.spawn(Control::Apply).observe(activate).id();
        world.trigger(Activate { entity });
        std::mem::swap(&mut world.non_send_mut::<HostOwner>().settings, self);
        Ok(())
    }
}
