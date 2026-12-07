use super::*;

impl crate::play::PlayLink {
    pub(crate) async fn test_proficiency_notice_after_room_return(
        self,
        handoff: impl AsyncFnOnce(&Self) -> std::result::Result<(), String>,
    ) -> std::result::Result<(), String> {
        fn notice_visible(app: &mut App) -> bool {
            texts(app).iter().any(|text| {
                text.lines()
                    .any(|line| line == "The server refused the proficiency action")
            })
        }

        let link = self.bevy_item_details_link();
        let mut app = shell(self).map_err(|error| error.to_string())?;
        open(&link).map_err(|error| error.to_string())?;
        app.update();
        assert!(
            notice_visible(&mut app),
            "notice before the automatic return"
        );
        assert!(link.weapon_proficiency_recovery_notice_pending());

        handoff(&link).await?;
        app.update();
        assert!(!notice_visible(&mut app), "the handoff closes the panel");
        open(&link).map_err(|error| error.to_string())?;
        app.update();
        assert!(
            notice_visible(&mut app),
            "notice after the automatic return"
        );

        click(&mut app, |kind| matches!(kind, Kind::Close)).map_err(|error| error.to_string())?;
        app.update();
        assert!(!link.weapon_proficiency_recovery_notice_pending());
        open(&link).map_err(|error| error.to_string())?;
        app.update();
        assert!(
            !notice_visible(&mut app),
            "a deliberate close dismisses the notice"
        );
        Ok(())
    }
}
