use super::*;

impl crate::window_tests::ProficiencyCloseFixture for crate::play::PlayLink {
    fn test_proficiency_close_recovery_head(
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
        let character = format!("recovery-confirmation-{confirm}");
        let (link, mut commands, outbox) = recovery_channel(&character);
        outbox.bevy_proficiency_initialize();
        open(&link)?;
        assert_eq!(command(&outbox, &mut commands)?.kind, 660);
        publish(&outbox, &catalogue(150))?;
        let mut app = shell(link)?;
        crate::bevy_shell::gameplay_dialogs::install(&mut app);
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .miscellaneous
            .confirm_logout = confirm;
        outbox
            .test_proficiency_set_recovery_guidance(&character)
            .map_err(|error| error.to_string())?;
        app.update();
        click(&mut app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
        tick_play(&mut app)?;
        app.update();
        let dialog = logout_dialog(&mut app);
        assert_eq!(dialog.is_some(), confirm, "recovery logout confirmation");
        if let Some(dialog) = dialog {
            assert!(commands.try_recv().is_err(), "logout before confirmation");
            confirm_logout(&mut app, dialog)?;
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

fn logout_dialog(app: &mut App) -> Option<Entity> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == "Log out of the game?").then_some(parent.parent()))
}

fn confirm_logout(app: &mut App, dialog: Entity) -> Result {
    let world = app.world_mut();
    let button = world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(text, _)| text.0 == tr!("Ok"))
        .map(|(_, parent)| parent.parent())
        .find(|&button| {
            // The button stands in the row under the text.
            world
                .get::<ChildOf>(button)
                .and_then(|row| world.get::<ChildOf>(row.parent()))
                .is_some_and(|parent| parent.parent() == dialog)
        })
        .ok_or("logout confirmation button")?;
    world.trigger(Activate { entity: button });
    assert!(
        !world.non_send::<HostOwner>().dialogs.active(),
        "Ok resolves the logout confirmation"
    );
    Ok(())
}

#[test]
fn proficiency_recovery_logout_cancels_target_walk_without_confirmation() -> Result {
    recovery_logout_cancels_target_walk(false)
}

#[test]
fn proficiency_recovery_logout_cancels_target_walk_after_confirmation() -> Result {
    recovery_logout_cancels_target_walk(true)
}

fn recovery_logout_cancels_target_walk(confirm: bool) -> Result {
    let character = format!("recovery-target-walk-{confirm}");
    let (link, mut commands, outbox) = recovery_channel(&character);
    outbox.bevy_proficiency_initialize();
    outbox.bevy_target_walk_selected();
    let mut app = shell(link)?;
    crate::bevy_shell::gameplay_dialogs::install(&mut app);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.settings.preferences.miscellaneous.confirm_logout = confirm;
        let play = owner.play.as_mut().ok_or("active play")?;
        play.view.click(oteryn_renderer::TileCoord::new(104, 100))?;
    }
    tick_play(&mut app)?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::TargetWalk(oteryn_session::ActorPosition {
            x: 104,
            y: 100,
            floor: 7,
        })
    );
    open_toolbar_proficiency(&mut app)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(150))?;
    outbox
        .test_proficiency_set_recovery_guidance(&character)
        .map_err(|error| error.to_string())?;
    app.update();
    outbox.bevy_accepted_target_walk_hits_no_way();
    click(&mut app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
    if confirm {
        app.update();
        let dialog = logout_dialog(&mut app).ok_or("logout confirmation dialog")?;
        assert!(commands.try_recv().is_err(), "logout before confirmation");
        confirm_logout(&mut app, dialog)?;
    }
    let goal_at_activation = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("active play")?
        .link
        .target_walk_state()
        .goal;
    tick_play(&mut app)?;
    let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
    assert_eq!(sent, [PlayCommand::Logout]);
    assert_eq!(goal_at_activation, None, "walk goal cleared before tick");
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

#[test]
fn proficiency_recovery_logout_accepts_activation_during_reads() -> Result {
    for confirm in [false, true] {
        for (intent, kind) in [
            (Intent::Catalogue, 660),
            (Intent::Browse, 641),
            (Intent::State, 732),
        ] {
            let character = format!("recovery-reads-{confirm}-{kind}");
            let (link, mut commands, outbox) = recovery_channel(&character);
            outbox.bevy_proficiency_initialize();
            outbox.bevy_proficiency_state_initialize();
            open(&link)?;
            assert_eq!(command(&outbox, &mut commands)?.kind, 660);
            publish(&outbox, &catalogue(150))?;
            outbox
                .test_proficiency_set_recovery_guidance(&character)
                .map_err(|error| error.to_string())?;
            let mut app = shell(link)?;
            crate::bevy_shell::gameplay_dialogs::install(&mut app);
            {
                let mut owner = app.world_mut().non_send_mut::<HostOwner>();
                owner.settings.preferences.miscellaneous.confirm_logout = confirm;
                let link = &owner.play.as_ref().ok_or("active play")?.link;
                if kind == 732 {
                    link.weapon_proficiency_select_weapon(0);
                } else {
                    link.weapon_proficiency_request(intent);
                }
                assert!(link.weapon_proficiency_panel().pending);
            }
            assert_eq!(command(&outbox, &mut commands)?.kind, kind);
            app.update();
            click(&mut app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
            tick_play(&mut app)?;
            assert_eq!(
                app.world().non_send::<HostOwner>().dialogs.active(),
                confirm,
                "confirmation during command {kind}"
            );
            assert_eq!(
                matches!(commands.try_recv(), Ok(PlayCommand::Logout)),
                !confirm,
                "logout during command {kind}"
            );
            assert!(commands.try_recv().is_err());
        }
    }
    Ok(())
}

#[test]
fn proficiency_recovery_logout_cancels_paced_arrow() -> Result {
    use crate::input::StepDir;
    let character = "recovery-paced-arrow";
    let (link, mut commands, outbox) = recovery_channel(character);
    outbox.bevy_proficiency_initialize();
    outbox.test_proficiency_publish_paced_actor();
    let mut app = shell(link)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .miscellaneous
        .confirm_logout = false;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .arrow(StepDir::North);
    tick_play(&mut app)?;
    assert_eq!(
        outbox.fixture_step_command(commands.try_recv()?),
        Some(StepDir::North)
    );
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.test_proficiency_apply_north_glide()?;
        play.view.arrow(StepDir::East);
        assert_eq!(play.view.next_step(), None, "East is paced behind North");
    }
    open_toolbar_proficiency(&mut app)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(150))?;
    outbox
        .test_proficiency_set_recovery_guidance(character)
        .map_err(|error| error.to_string())?;
    app.update();
    click(&mut app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
    tick_play(&mut app)?;
    assert!(matches!(commands.try_recv()?, PlayCommand::Logout));
    outbox.test_proficiency_logout_refused();
    tick_play(&mut app)?;
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .test_proficiency_finish_glide();
    tick_play(&mut app)?;
    assert!(
        commands.try_recv().is_err(),
        "East must be cancelled after refusal"
    );
    Ok(())
}

#[test]
fn proficiency_deferred_close_acknowledges_requested_head() -> Result {
    crate::window_tests::install();
    for control in ["Close", "Escape", "Save draft and close"] {
        crate::play::PlayLink::test_proficiency_recovered_pair(control)?;
    }
    Ok(())
}

impl crate::window_tests::ProficiencyDeferredCloseFixture for crate::play::PlayLink {
    fn test_proficiency_deferred_close(
        self,
        mut commands: tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
        outbox: &crate::play::Outbox,
        control: &str,
        first: &str,
        second: &str,
    ) -> std::result::Result<(), String> {
        use oteryn_client_runtime::weapon_proficiency::{SelectPerkReply, SelectPerkResult};
        let scenario = || -> Result {
            outbox.bevy_proficiency_initialize();
            let link = self.bevy_item_details_link();
            let mut app = shell(self)?;
            open(&link)?;
            assert_eq!(command(outbox, &mut commands)?.kind, 660);
            publish(outbox, &catalogue(150))?;
            app.update();
            let visible = |app: &mut App, expected| {
                texts(app)
                    .iter()
                    .any(|text| text.lines().any(|line| line == expected))
            };
            assert!(visible(&mut app, first));
            click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
            app.update();
            click(&mut app, |kind| matches!(kind, Kind::Perk(0, 1)))?;
            app.update();
            if control == "Save draft and close" {
                click(&mut app, |kind| matches!(kind, Kind::Close))?;
                app.update();
                click(&mut app, |kind| matches!(kind, Kind::SaveClose))?;
                // The answered question takes the input until the frame ends.
                app.update();
            } else {
                click(&mut app, |kind| matches!(kind, Kind::Apply))?;
                app.update();
                if control == "Escape" {
                    use bevy::input::{
                        ButtonState,
                        keyboard::{Key, KeyboardInput},
                    };
                    app.world_mut().write_message(KeyboardInput {
                        key_code: KeyCode::Escape,
                        logical_key: Key::Escape,
                        state: ButtonState::Pressed,
                        text: None,
                        repeat: false,
                        window: Entity::PLACEHOLDER,
                    });
                    app.update();
                } else {
                    click(&mut app, |kind| matches!(kind, Kind::Close))?;
                }
            }
            let submitted = command(outbox, &mut commands)?;
            assert_eq!(submitted.capability, 195);
            assert!(
                oteryn_client_runtime::raw_feature::GatedCommandResult::is_proficiency_mutation(
                    submitted.kind
                )
            );
            assert!(link.weapon_proficiency_panel().pending);
            click(&mut app, |kind| matches!(kind, Kind::AcknowledgeNotice))?;
            app.update();
            assert!(
                visible(&mut app, second),
                "{control} while Select is pending"
            );
            outbox.bevy_proficiency_result(&GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::Accepted,
                payload: SelectPerkReply {
                    result: SelectPerkResult::Accepted,
                    selections: vec![Some(1), None],
                }
                .encode()
                .ok_or("Select reply")?,
            });
            app.update();
            assert!(!link.weapon_proficiency_is_open(), "{control}");
            open(&link)?;
            app.update();
            assert!(
                visible(&mut app, second),
                "{control} consumed the later outcome"
            );
            Ok(())
        };
        scenario().map_err(|error| error.to_string())
    }
}

fn recovery_channel(
    character: &str,
) -> (
    crate::play::PlayLink,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
) {
    crate::play::PlayLink::admitted_play_channel("01890a5d-ac96-774b-bcce-b302099a8058", character)
}

fn open_toolbar_proficiency(app: &mut App) -> Result {
    use crate::bevy_shell::ui::{Control as ToolbarControl, toolbar::open_toolbar};
    assert!(open_toolbar(
        &mut app.world_mut().non_send_mut::<HostOwner>(),
        ToolbarControl::Shortcut("proficiency"),
    ));
    Ok(())
}

fn apply_device_opt_out(
    app: &mut App,
    folder: &std::path::Path,
    remember: bool,
    marker_failure: bool,
    submit: impl FnOnce(&mut dyn FnMut(&mut App), &mut App),
) -> Result {
    use bevy::{ui::Checked, ui_widgets::ValueChange};

    let named = |app: &mut App, expected| {
        app.world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == expected).then_some(entity))
            .ok_or_else(|| format!("Options widget {expected}"))
    };
    if marker_failure {
        std::fs::create_dir(folder.join("preferences.session-options.json.opt-out"))?;
    }
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.test_configure_proficiency_forget(folder)?;
        let options = &mut owner.settings.preferences.miscellaneous;
        options.remember_device = remember;
        options.stay_logged_in = true;
        owner.open_graphics();
    }
    app.update();
    let source = named(app, "options.advanced")?;
    app.world_mut().trigger(ValueChange {
        source,
        value: true,
        is_final: true,
    });
    app.update();
    let misc = named(app, "options.page.Misc")?;
    app.world_mut().trigger(Activate { entity: misc });
    app.update();
    let row = if remember {
        "misc.remember_device"
    } else {
        "misc.stay_logged_in"
    };
    let source = named(app, row)?;
    assert!(app.world().get::<Checked>(source).is_some());
    app.world_mut().trigger(ValueChange {
        source,
        value: false,
        is_final: true,
    });
    app.update();
    assert!(app.world().get::<Checked>(source).is_none());
    let apply = named(app, "options.apply")?;
    submit(
        &mut |app| app.world_mut().trigger(Activate { entity: apply }),
        app,
    );
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    owner.test_finish_proficiency_forget();
    assert!(folder.join("revoke.pending").is_file());
    assert_eq!(
        owner
            .settings
            .feedback
            .contains("Could not record device sign-out"),
        marker_failure
    );
    owner.cancel();
    Ok(())
}

async fn wait_for_proficiency(app: &mut App, link: &crate::play::PlayLink) {
    while link.weapon_proficiency_panel().pending {
        tokio::task::yield_now().await;
    }
    app.update();
}

#[test]
fn proficiency_recovery_dismiss_r60_german_and_other_locales() -> Result {
    use oteryn_client_ui::localization::{Language, with_language};

    let (link, _commands, outbox) =
        crate::play::PlayLink::proficiency_notice_test_channel("recovery-dismiss-locales", false)
            .map_err(|error| -> Box<dyn std::error::Error> { error })?;
    outbox.bevy_proficiency_initialize();
    let mut app = shell(link)?;
    app.update();
    open_toolbar_proficiency(&mut app)?;
    let mut incorrect = Vec::new();
    for (language, expected) in [
        (Language::En, "Dismiss"),
        (Language::Es, "Descartar"),
        (Language::Pl, "Ukryj"),
        (Language::Pt, "Dispensar"),
        (Language::Sv, "Avfärda"),
        (Language::De, "Ausblenden"),
    ] {
        app.world_mut().resource_mut::<State>().dirty = true;
        with_language(language, || app.update());
        let world = app.world_mut();
        let actual = world
            .query::<(&Text, &ChildOf)>()
            .iter(world)
            .find_map(|(text, parent)| {
                world
                    .get::<Control>(parent.parent())
                    .filter(|control| matches!(control.kind, Kind::AcknowledgeNotice))
                    .map(|_| text.0.as_str())
            });
        if actual != Some(expected) {
            incorrect.push((language, actual.map(str::to_owned), expected));
        }
    }
    click(&mut app, |kind| matches!(kind, Kind::AcknowledgeNotice))?;
    app.update();
    assert!(app.world().resource::<State>().recovery_notice.is_none());
    assert!(
        incorrect.is_empty(),
        "Dismiss captions (locale, actual, expected): {incorrect:?}"
    );
    Ok(())
}

impl crate::window_tests::ProficiencyReconnectFixture for crate::play::PlayLink {
    async fn test_proficiency_render_reconnect_instruction(
        self,
    ) -> std::result::Result<(), String> {
        let scenario = async move {
            let link = self.bevy_item_details_link();
            let mut app = shell(self)?;
            tick_play(&mut app)?;
            open_toolbar_proficiency(&mut app)?;
            wait_for_proficiency(&mut app, &link).await;
            click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
            wait_for_proficiency(&mut app, &link).await;
            click(&mut app, |kind| matches!(kind, Kind::Modify(0)))?;
            wait_for_proficiency(&mut app, &link).await;

            let text = texts(&mut app);
            assert!(text.iter().any(|label| label == "Abmelden"), "{text:?}");
            assert!(text.iter().flat_map(|label| label.lines()).any(|line|
                line == "Eine frühere Waffenfertigkeitsaktion ist noch ungeklärt. Melde dich ab und erneut an, um das Ergebnis zu prüfen."
            ), "{text:?}");
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        scenario.await.map_err(|error| error.to_string())
    }
}

impl crate::window_tests::ProficiencyGuidanceFixture for crate::play::PlayLink {
    async fn test_proficiency_forget_guidance(
        self,
        remember: bool,
        marker_failure: bool,
        submit: impl FnOnce(&mut dyn FnMut(&mut App), &mut App),
    ) -> std::result::Result<(), String> {
        let scenario = async move || -> Result {
            let folder = tempfile::tempdir()?;
            let link = self.bevy_item_details_link();
            let mut app =
                shell_with_preferences(self, Some(folder.path().join("preferences.json")))?;
            super::super::super::options::install(&mut app);
            // Present any room-return reset before queueing inputs for the surviving admission.
            tick_play(&mut app)?;
            open_toolbar_proficiency(&mut app)?;
            wait_for_proficiency(&mut app, &link).await;
            click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
            wait_for_proficiency(&mut app, &link).await;
            click(&mut app, |kind| matches!(kind, Kind::Modify(0)))?;
            wait_for_proficiency(&mut app, &link).await;
            let has_logout = |app: &mut App| {
                app.world_mut()
                    .query::<&Control>()
                    .iter(app.world())
                    .any(|control| matches!(control.kind, Kind::LogoutToReconnect))
            };
            assert!(has_logout(&mut app));
            click(&mut app, |kind| matches!(kind, Kind::Close))?;
            app.update();
            apply_device_opt_out(&mut app, folder.path(), remember, marker_failure, submit)?;
            if !marker_failure {
                tick_play(&mut app)?;
                loop {
                    if let Some(crate::play::PlayEvent::LogoutRefused(result)) = link.poll() {
                        assert!(matches!(
                            result,
                            Some(oteryn_session::LogoutResult::InFight { .. })
                        ));
                        break;
                    }
                    tokio::task::yield_now().await;
                }
            }
            open_toolbar_proficiency(&mut app)?;
            wait_for_proficiency(&mut app, &link).await;
            assert!(!has_logout(&mut app));
            assert!(
                !texts(&mut app)
                    .iter()
                    .any(|text| text.contains("Log out and reconnect"))
            );
            Ok(())
        };
        scenario().await.map_err(|error| error.to_string())
    }
}

impl crate::window_tests::ProficiencyWriteFixture for crate::play::PlayLink {
    async fn test_proficiency_forget_while_writing(
        self,
        operation: oteryn_client_runtime::weapon_proficiency::ModificationOperation,
        started: tokio::sync::oneshot::Receiver<()>,
        resume: tokio::sync::oneshot::Sender<()>,
        submit: impl FnOnce(&mut dyn FnMut(&mut App), &mut App),
    ) -> std::result::Result<(), String> {
        use oteryn_client_runtime::weapon_proficiency::ModificationOperation;

        let scenario = async move || -> Result {
            let folder = tempfile::tempdir()?;
            let link = self.bevy_item_details_link();
            let mut app =
                shell_with_preferences(self, Some(folder.path().join("preferences.json")))?;
            super::super::super::options::install(&mut app);
            open_toolbar_proficiency(&mut app)?;
            wait_for_proficiency(&mut app, &link).await;
            click(&mut app, |kind| matches!(kind, Kind::Weapon(0)))?;
            wait_for_proficiency(&mut app, &link).await;
            let intent = match operation {
                ModificationOperation::Modify { .. } => Intent::Modify,
                ModificationOperation::RankUp => Intent::RankUp,
                ModificationOperation::OrbRank => Intent::OrbRank,
                ModificationOperation::ReshapeOffer => Intent::ReshapeOffer,
                ModificationOperation::ReshapeChoose { choice: Some(2) } => {
                    click(&mut app, |kind| matches!(kind, Kind::Offer(2)))?;
                    app.update();
                    Intent::ReshapeChoose
                }
                ModificationOperation::ReshapeChoose { choice: None } => Intent::DeclineOffer,
                ModificationOperation::Clear => {
                    click(&mut app, |kind| matches!(kind, Kind::Shape(Intent::Clear)))?;
                    app.update();
                    Intent::ConfirmClear
                }
                _ => return Err("unexpected fixture operation".into()),
            };
            click(&mut app, |kind| match kind {
                Kind::Modify(0) => intent == Intent::Modify,
                Kind::Shape(current) => current == intent,
                _ => false,
            })?;
            started.await?;
            let panel = link.weapon_proficiency_panel();
            assert!(panel.pending);
            assert_eq!(panel.command_kind, operation.command_type());
            app.update();
            click(&mut app, |kind| matches!(kind, Kind::Close))?;
            app.update();
            assert!(!link.weapon_proficiency_is_open());
            apply_device_opt_out(&mut app, folder.path(), true, true, submit)?;
            resume.send(()).map_err(|_| "release mutation write")?;
            wait_for_proficiency(&mut app, &link).await;
            open_toolbar_proficiency(&mut app)?;
            wait_for_proficiency(&mut app, &link).await;
            Ok(())
        };
        scenario().await.map_err(|error| error.to_string())
    }
}

fn open_recovery_logout(app: &mut App, outbox: &crate::play::Outbox, character: &str) -> Result {
    outbox.bevy_proficiency_initialize();
    outbox
        .test_proficiency_set_recovery_guidance(character)
        .map_err(|error| error.to_string())?;
    open_toolbar_proficiency(app)?;
    app.update();
    Ok(())
}

fn activate_recovery_logout(app: &mut App, confirm: bool) -> Result {
    click(app, |kind| matches!(kind, Kind::LogoutToReconnect))?;
    if confirm {
        app.update();
        let dialog = logout_dialog(app).ok_or("logout confirmation dialog")?;
        confirm_logout(app, dialog)?;
    }
    Ok(())
}

fn recovery_shell(
    character: &str,
    confirm: bool,
) -> std::result::Result<Fixture, Box<dyn std::error::Error>> {
    let (link, commands, outbox) = recovery_channel(character);
    let mut app = shell(link)?;
    app.add_systems(
        Startup,
        super::super::super::setup.after(crate::bevy_shell::ui::setup),
    )
    .add_systems(Update, super::super::super::project);
    crate::bevy_shell::gameplay_dialogs::install(&mut app);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .miscellaneous
        .confirm_logout = confirm;
    Ok((app, commands, outbox))
}

#[test]
fn proficiency_recovery_logout_discards_direct_cooldown_activation() -> Result {
    recovery_logout_discards_cooldown_activation(None)
}

#[test]
fn proficiency_recovery_logout_discards_promoted_cooldown_preview() -> Result {
    recovery_logout_discards_cooldown_activation(Some(0))
}

#[test]
fn proficiency_recovery_logout_discards_activation_deferred_behind_preview() -> Result {
    recovery_logout_discards_cooldown_activation(Some(1))
}

fn recovery_logout_discards_cooldown_activation(preview_slot: Option<usize>) -> Result {
    use crate::play::{BarAction, ItemUseMode};
    use std::num::NonZeroU32;

    for confirm in [false, true] {
        for reply_before_tick in [false, true] {
            let character = format!("recovery-bar-{preview_slot:?}-{confirm}-{reply_before_tick}");
            let (mut app, mut commands, outbox) = recovery_shell(&character, confirm)?;
            super::super::super::actions::install(&mut app);
            outbox.bevy_logout_cooldown_fixture();
            let definition = NonZeroU32::new(256).ok_or("item definition")?;
            let action = BarAction::Multi {
                actions: vec![BarAction::Use {
                    definition,
                    sub_type: None,
                    mode: ItemUseMode::Use,
                }],
            };
            {
                let owner = app.world().non_send::<HostOwner>();
                let link = &owner.play.as_ref().ok_or("play")?.link;
                assert!(link.assign_bar_action(0, action.clone()));
                assert!(link.assign_bar_action(1, action));
            }
            app.update();
            if preview_slot.is_some() {
                tick_play(&mut app)?;
                assert_eq!(command(&outbox, &mut commands)?.kind, 6147);
            }
            let slot = super::super::super::actions::tests::slot(
                &mut app,
                preview_slot.unwrap_or_default(),
            )?;
            app.world_mut().trigger(Activate { entity: slot });
            if preview_slot.is_none() {
                assert_eq!(command(&outbox, &mut commands)?.kind, 6147);
            }
            open_recovery_logout(&mut app, &outbox, &character)?;
            assert_eq!(command(&outbox, &mut commands)?.kind, 660);
            publish(&outbox, &catalogue(150))?;
            activate_recovery_logout(&mut app, confirm)?;
            if reply_before_tick {
                outbox.bevy_logout_cooldown_reply()?;
            }
            tick_play(&mut app)?;
            let sent: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
            assert_eq!(sent, [PlayCommand::Logout]);
            if !reply_before_tick {
                outbox.bevy_logout_cooldown_reply()?;
            }
            outbox.test_proficiency_logout_refused();
            tick_play(&mut app)?;
            assert!(commands.try_recv().is_err(), "cooldown activation replayed");
        }
    }
    Ok(())
}

#[test]
fn proficiency_recovery_logout_refusal_discards_pending_world_input() -> Result {
    recovery_logout_discards_world_input(WorldInput::Arrow)
}

#[test]
fn proficiency_recovery_logout_refusal_discards_empty_tile_click() -> Result {
    recovery_logout_discards_world_input(WorldInput::Walk)
}

#[test]
fn proficiency_recovery_logout_refusal_discards_creature_click() -> Result {
    recovery_logout_discards_world_input(WorldInput::Attack)
}

#[test]
fn proficiency_recovery_logout_blocks_ctrl_f_follow() -> Result {
    recovery_logout_discards_world_input(WorldInput::Follow)
}

#[derive(Clone, Copy, Debug)]
enum WorldInput {
    Arrow,
    Walk,
    Attack,
    Follow,
}

fn recovery_logout_discards_world_input(input: WorldInput) -> Result {
    use crate::input::StepDir;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    use oteryn_renderer::TileCoord;
    use oteryn_session::{ActorPosition, EntityDetail, EntityKind, EntityRef, WorldSpatialEntity};

    let character = format!("recovery-pending-{input:?}");
    let (mut app, mut commands, outbox) = recovery_shell(&character, false)?;
    outbox.bevy_target_walk_selected();
    let tile = TileCoord::new(104, 100);
    if matches!(input, WorldInput::Attack | WorldInput::Follow) {
        let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?.with_entities(vec![
            WorldSpatialEntity {
                motion: None,
                display_name: None,
                entity: EntityRef {
                    identity: [3; 16],
                    generation: 1,
                },
                kind: if matches!(input, WorldInput::Attack) {
                    EntityKind::Creature
                } else {
                    EntityKind::Player
                },
                position: ActorPosition {
                    x: tile.x,
                    y: tile.y,
                    floor: 7,
                },
                detail: EntityDetail::Actor {
                    direction: oteryn_session::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            },
        ])?;
        view.use_shared_frontend();
        if matches!(input, WorldInput::Follow) {
            view.bevy_select_actor(tile)?;
        }
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view = view;
    }
    app.update();
    open_recovery_logout(&mut app, &outbox, &character)?;
    assert_eq!(command(&outbox, &mut commands)?.kind, 660);
    publish(&outbox, &catalogue(150))?;
    activate_recovery_logout(&mut app, false)?;
    tick_play(&mut app)?;
    assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    click(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        match input {
            WorldInput::Arrow | WorldInput::Follow => {
                let (code, modifiers) = match input {
                    WorldInput::Follow => (KeyCode::KEY_F, Modifiers::one(Modifier::Control)),
                    _ => (KeyCode::ARROW_RIGHT, Modifiers::NONE),
                };
                owner.route_input(
                    &[NormalizedInputEvent::Key {
                        code,
                        state: ButtonState::Pressed,
                        modifiers,
                        repeat: false,
                    }],
                    false,
                );
            }
            WorldInput::Walk => {
                owner.play.as_mut().ok_or("play")?.view.click(tile)?;
            }
            WorldInput::Attack => {
                let play = owner.play.as_ref().ok_or("play")?;
                assert!(!play.view.attack_toggle_click(tile, &play.link));
            }
        }
    }
    assert!(
        commands.try_recv().is_err(),
        "{input:?} queued during logout"
    );
    outbox.test_proficiency_logout_refused();
    tick_play(&mut app)?;
    assert!(
        commands.try_recv().is_err(),
        "{input:?} replayed on refusal"
    );
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .view
        .arrow(StepDir::West);
    tick_play(&mut app)?;
    assert_eq!(
        outbox.fixture_step_command(commands.try_recv()?),
        Some(StepDir::West)
    );
    Ok(())
}

#[test]
fn proficiency_recovery_logout_refusal_is_visible_with_cursor_spell_armed() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

    for confirm in [false, true] {
        let character = format!("recovery-cursor-spell-{confirm}");
        let (mut app, mut commands, outbox) = recovery_shell(&character, confirm)?;
        app.insert_resource(super::super::super::hud::DevOverlay(true));
        super::super::super::hud::install(&mut app);
        app.update();
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("play")?
            .view
            .cursor_spell_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(30)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Shift),
                repeat: false,
            }]);
        app.update();
        assert!(
            texts(&mut app)
                .iter()
                .any(|text| text.contains("Spell 1: Click a tile"))
        );
        open_recovery_logout(&mut app, &outbox, &character)?;
        assert_eq!(command(&outbox, &mut commands)?.kind, 660);
        publish(&outbox, &catalogue(150))?;
        activate_recovery_logout(&mut app, confirm)?;
        tick_play(&mut app)?;
        assert_eq!(commands.try_recv()?, PlayCommand::Logout);
        outbox.test_proficiency_logout_refused();
        tick_play(&mut app)?;
        app.update();
        assert!(
            texts(&mut app)
                .iter()
                .any(|text| text.contains("You may not logout during a fight (3 s)"))
        );
    }
    Ok(())
}
