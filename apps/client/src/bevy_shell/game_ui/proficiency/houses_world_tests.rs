use super::*;

impl crate::window_tests::ProficiencyHousesFixture for crate::play::PlayLink {
    fn test_proficiency_after_houses_world_edit(
        &self,
        world: &str,
        action: &str,
        show_notice: bool,
    ) -> std::result::Result<(), String> {
        use crate::bevy_shell::game_ui::feature_dialogs::houses::{self, HouseWindow};

        let scenario = || -> Result {
            let mut app = shell(self.bevy_item_details_link())?;
            houses::install(&mut app);
            app.init_resource::<ButtonInput<KeyCode>>();
            let generation = app.world().non_send::<HostOwner>().generation();
            app.world_mut()
                .resource_mut::<HouseWindow>()
                .navigate(true, generation);
            app.update();
            // Another World in the Houses fields, however it came there.
            self.house_world(world);
            if action == "Query" {
                let town = app
                    .world_mut()
                    .query::<(Entity, &Name)>()
                    .iter(app.world())
                    .find_map(|(entity, name)| {
                        (name.as_str() == "cyclopedia.houses.town").then_some(entity)
                    })
                    .ok_or("Houses town")?;
                // Thais, after "Own Houses" and fifteen other towns.
                app.world_mut().trigger(bevy::ui_widgets::ValueChange {
                    source: town,
                    value: 16_usize,
                    is_final: true,
                });
            }
            // The entrance map shows the chosen house by itself.
            app.update();
            assert_eq!(
                self.house_panel().fields[0],
                world,
                "{action} kept the World"
            );
            if show_notice {
                let pending = self.weapon_proficiency_recovery_notice_pending();
                app.world_mut()
                    .resource_mut::<HouseWindow>()
                    .navigate(false, generation);
                open(self)?;
                app.update();
                assert!(
                    texts(&mut app)
                        .iter()
                        .any(|text| text.contains("The server refused the proficiency action")),
                    "{action} hid the admitted World's notice"
                );
                assert!(pending, "{action} hid the pending notice");
                assert!(self.weapon_proficiency_recovery_notice_pending());
                click(&mut app, |kind| matches!(kind, Kind::AcknowledgeNotice))?;
                app.update();
                assert!(!self.weapon_proficiency_recovery_notice_pending());
            }
            Ok(())
        };
        scenario().map_err(|error| error.to_string())
    }
}
