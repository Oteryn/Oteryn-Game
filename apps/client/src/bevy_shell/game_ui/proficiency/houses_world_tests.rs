use super::*;

impl crate::play::PlayLink {
    pub(crate) fn test_proficiency_after_houses_world_edit(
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
            let admitted_world = &self.house_panel().fields[0];
            let mut editor = app
                .world_mut()
                .query::<&mut bevy::text::EditableText>()
                .iter_mut(app.world_mut())
                .find(|editor| editor.value() == admitted_world.as_str())
                .ok_or("Houses World editor")?;
            editor.editor_mut().set_text(world);
            let button = app
                .world_mut()
                .query::<(&Text, &ChildOf)>()
                .iter(app.world())
                .find_map(|(text, parent)| (text.0 == action).then_some(parent.parent()))
                .ok_or("Houses action button")?;
            app.world_mut().trigger(Activate { entity: button });
            app.update();
            assert_eq!(
                self.house_panel().fields[0],
                world,
                "{action} persisted the edit"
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
