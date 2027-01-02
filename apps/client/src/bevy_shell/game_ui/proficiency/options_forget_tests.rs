use super::*;

impl crate::window_tests::ProficiencyOptionsFixture for crate::play::PlayLink {
    async fn test_proficiency_projected_options_forget(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut()),
        refusal: impl Future<Output = std::result::Result<(), String>>,
    ) -> std::result::Result<(), String> {
        fn visible(app: &mut App) -> bool {
            texts(app).iter().any(|text| {
                text.lines()
                    .any(|line| line == "The server refused the proficiency action")
            })
        }

        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        if marker_failure {
            std::fs::create_dir(
                folder
                    .path()
                    .join("preferences.session-options.json.opt-out"),
            )
            .map_err(|error| error.to_string())?;
        }
        let link = self.bevy_item_details_link();
        let mut app = shell_with_preferences(self, Some(folder.path().join("preferences.json")))
            .map_err(|error| error.to_string())?;
        open(&link).map_err(|error| error.to_string())?;
        app.update();
        assert!(visible(&mut app));
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            owner.test_configure_proficiency_forget(folder.path())?;
            let options = &mut owner.settings.preferences.miscellaneous;
            options.remember_device = remember;
            options.stay_logged_in = true;
            owner.open_graphics();
            owner.edit_preferences(|draft| {
                if remember {
                    draft.miscellaneous.remember_device = false;
                } else {
                    draft.miscellaneous.stay_logged_in = false;
                }
            });
            submit(&mut || owner.apply(true));
            owner.test_finish_proficiency_forget();
            if marker_failure {
                assert!(folder.path().join("revoke.pending").is_file());
                assert!(
                    owner
                        .settings
                        .feedback
                        .contains("Could not record device sign-out")
                );
                owner.cancel();
            } else {
                let play = owner.play.as_mut().ok_or("surviving play")?;
                play.view
                    .tick(&play.link)
                    .map_err(|error| format!("{error:?}"))?;
            }
        }
        app.update();
        let visible_after_fence = visible(&mut app);
        if !marker_failure {
            refusal.await?;
        }
        assert!(!visible_after_fence, "the first frame after device forget");
        let panel = link.weapon_proficiency_panel();
        assert!(link.weapon_proficiency_action_bound(&panel, ModelAction::Close));
        app.update();
        open(&link).map_err(|error| error.to_string())?;
        app.update();
        assert!(app.world().resource::<State>().snapshot.is_some());
        assert!(
            !visible(&mut app),
            "after reopening in the surviving admission"
        );
        Ok(())
    }
}
