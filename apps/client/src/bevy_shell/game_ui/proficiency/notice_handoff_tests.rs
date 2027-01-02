use super::*;
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Submission;

impl crate::window_tests::ProficiencyNoticeFixtures for crate::play::PlayLink {
    async fn test_proficiency_submit_from_panel(
        &self,
        submission: Submission,
        perk: u8,
    ) -> std::result::Result<(), String> {
        let mut app = shell(self.bevy_item_details_link()).map_err(|error| error.to_string())?;
        open(self).map_err(|error| error.to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while self.weapon_proficiency_panel().catalogue.is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "waiting for catalogue reply")?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))
            .map_err(|error| error.to_string())?;
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while self.weapon_proficiency_panel().shaping.is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .map_err(|_| "waiting for shaping state reply")?;
        app.update();
        let is_submit: fn(Kind) -> bool = match submission {
            Submission::Select => {
                click(
                    &mut app,
                    |kind| matches!(kind, Kind::Perk(0, index) if index == usize::from(perk)),
                )
                .map_err(|error| error.to_string())?;
                app.update();
                |kind| matches!(kind, Kind::Apply)
            }
            Submission::Modify => {
                click(&mut app, |kind| matches!(kind, Kind::Slot(1)))
                    .map_err(|error| error.to_string())?;
                app.update();
                |kind| matches!(kind, Kind::Modify(0))
            }
        };
        click(&mut app, is_submit).map_err(|error| error.to_string())
    }

    fn test_proficiency_rendered_notice_key(
        &self,
    ) -> std::result::Result<Option<[u8; 41]>, String> {
        let mut app = shell(self.bevy_item_details_link()).map_err(|error| error.to_string())?;
        open(self).map_err(|error| error.to_string())?;
        app.update();
        Ok(app
            .world()
            .resource::<State>()
            .recovery_notice
            .as_ref()
            .map(RecoveryPresentation::receipt_key))
    }

    async fn test_proficiency_notice_after_room_return(
        self,
        handoff: impl Future<Output = std::result::Result<(), String>>,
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

        handoff.await?;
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
