use super::*;

impl crate::play::PlayLink {
    pub(crate) fn test_proficiency_close_recovery_head(
        self,
        first: &str,
        second: &str,
    ) -> std::result::Result<(), String> {
        let scenario = || -> Result {
            let link = self.bevy_item_details_link();
            let mut app = shell(self)?;
            open(&link)?;
            app.update();
            let visible = |app: &mut App, outcome| {
                texts(app)
                    .iter()
                    .any(|text| text.lines().any(|line| line == outcome))
            };
            assert!(visible(&mut app, first), "first recovered outcome");
            assert!(!visible(&mut app, second), "second outcome is queued");
            click(&mut app, |kind| matches!(kind, Kind::Close))?;
            app.update();
            assert!(!link.weapon_proficiency_is_open());
            open(&link)?;
            app.update();
            assert!(
                !visible(&mut app, first),
                "Close consumes the displayed outcome"
            );
            assert!(
                visible(&mut app, second),
                "Close must keep the queued outcome"
            );
            Ok(())
        };
        scenario().map_err(|error| error.to_string())
    }
}

#[test]
fn proficiency_recovery_logout_honors_confirmation_preference() -> Result {
    for confirm in [false, true] {
        let (link, mut commands, outbox) = play_channel();
        outbox.bevy_proficiency_initialize();
        open(&link)?;
        assert_eq!(command(&mut commands)?.kind, 660);
        publish(&outbox, &catalogue(150))?;
        let mut app = shell(link)?;
        crate::bevy_shell::gameplay_dialogs::install(&mut app);
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .miscellaneous
            .confirm_logout = confirm;
        outbox.test_proficiency_set_recovery_guidance();
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
        tick_play(&mut app)?;
        app.update();
        let dialog = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(text, parent)| {
                (text.0 == "Log out of the game?").then_some(parent.parent())
            });
        assert_eq!(dialog.is_some(), confirm, "recovery logout confirmation");
        if let Some(dialog) = dialog {
            assert!(commands.try_recv().is_err(), "logout before confirmation");
            let world = app.world_mut();
            let button = world
                .query::<(&Text, &ChildOf)>()
                .iter(world)
                .filter(|(text, _)| text.0 == tr!("Ok"))
                .map(|(_, parent)| parent.parent())
                .find(|&button| {
                    world
                        .get::<ChildOf>(button)
                        .is_some_and(|parent| parent.parent() == dialog)
                })
                .ok_or("logout confirmation button")?;
            app.world_mut().trigger(Activate { entity: button });
            assert!(
                !app.world().non_send::<HostOwner>().dialogs.active(),
                "Ok resolves the logout confirmation"
            );
            tick_play(&mut app)?;
        }
        assert!(
            matches!(commands.try_recv(), Ok(PlayCommand::Logout)),
            "logout command with confirmation preference {confirm}"
        );
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

fn tick_play(app: &mut App) -> Result {
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    let play = owner.play.as_mut().ok_or("active play")?;
    play.view
        .tick(&play.link)
        .map_err(|end| format!("unexpected end {end:?}"))?;
    Ok(())
}
