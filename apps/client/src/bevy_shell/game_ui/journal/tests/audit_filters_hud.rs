use super::*;
use crate::{
    bevy_shell::game_ui::{art::ArtSlot, inventory},
    combat_input::{CombatCommand, CombatReport},
    play::Stepper,
};
use oteryn_client_runtime::{
    cyclopedia_character::{GeneralStats, TabExtension, TabView},
    raw_feature::FeatureCommand,
};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::time::Duration;
use tokio::sync::oneshot;

#[test]
fn spell_list_my_vocation_explains_pending_blessings_without_writing_feedback() -> Result {
    let (mut app, mut commands, outbox) = blessings_fixture()?;

    open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
    assert!(
        matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.capability == 449)
    );
    app.update();
    activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
    app.update();
    assert!(matches!(
        commands.try_recv(),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty)
    ));
    let retry_message = "Vocation lookup queued behind another character request.";
    let retry_is_visible = |app: &mut App| {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == retry_message)
    };
    assert_eq!(
        (
            retry_is_visible(&mut app),
            journal_play_link(&app)?
                .cyclopedia_character_panel()
                .feedback
        ),
        (true, None),
        "A queued vocation lookup should show the live blocker without writing shared feedback"
    );

    blessings_reply(&outbox)?;
    app.update();
    assert!(
        !retry_is_visible(&mut app),
        "the retry message should clear with the blocker"
    );
    let PlayCommand::Feature(request) = commands.try_recv()? else {
        return Err("expected queued vocation request".into());
    };
    assert_eq!(
        (request.capability, request.kind, request.payload.as_slice()),
        (199, 388, &[1, 0, 0, 20][..])
    );
    Ok(())
}

type BlessingsFixture = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    crate::play::Outbox,
);
fn blessings_fixture() -> std::result::Result<BlessingsFixture, Box<dyn std::error::Error>> {
    let (mut app, mut commands, outbox) =
        crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
    outbox.bevy_cyclopedia_initialize(true, true, false);
    outbox.bevy_journal_spellbook_select();
    inventory::install(&mut app);
    app.init_resource::<InputFocus>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .add_message::<bevy::input::keyboard::KeyboardInput>();
    install(&mut app);
    app.update();

    let blessings = app
        .world_mut()
        .query::<(Entity, &ArtSlot)>()
        .iter(app.world())
        .find_map(|(entity, art)| (art.key == "inventory-blessings").then_some(entity))
        .ok_or("inventory Blessings button")?;
    app.world_mut().trigger(Activate { entity: blessings });
    app.update();
    let PlayCommand::Feature(request) = commands.try_recv()? else {
        return Err("expected Blessings request".into());
    };
    assert_eq!((request.capability, request.kind), (199, 388));
    assert_eq!(request.payload, [6, 0, 0, 20]);
    assert!(journal_play_link(&app)?.blessings_panel().pending);
    let preferences = &mut app
        .world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences;
    preferences.tooltips_enabled = true;
    preferences.tooltip_delay_ms = 0;
    let mut window = Window::default();
    window.set_cursor_position(Some(Vec2::new(200., 100.)));
    app.world_mut().spawn((window, bevy::window::PrimaryWindow));
    let panel = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "Blessings status").then_some(entity))
        .ok_or("Blessings status")?;
    app.world_mut()
        .entity_mut(panel)
        .insert(bevy::picking::hover::Hovered(true));
    app.update();
    assert!(
        app.world_mut()
            .query::<(&Name, &Node)>()
            .iter(app.world())
            .any(|(name, node)| {
                name.as_str() == "Blessings tooltip" && node.display == Display::Flex
            })
    );

    Ok((app, commands, outbox))
}
fn blessings_reply(outbox: &crate::play::Outbox) -> Result {
    use oteryn_client_runtime::cyclopedia_character::StoreSummary;
    outbox.bevy_cyclopedia_result(&result(
        TabView::StoreSummary(StoreSummary {
            blessings: vec![],
            permanent_prey_slots: 0,
            prey_wildcards: 0,
            hirelings: 0,
        })
        .encode()
        .map_err(|_| "Blessings reply")?,
    ));
    Ok(())
}

#[test]
fn my_vocation_click_survives_blessings_completing_before_render() -> Result {
    let (mut app, mut commands, outbox) = blessings_fixture()?;
    open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
    assert!(
        matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.capability == 449)
    );
    app.update();
    activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
    blessings_reply(&outbox)?;
    let PlayCommand::Feature(request) = commands
        .try_recv()
        .map_err(|_| "reply handler did not send the queued vocation lookup before render")?
    else {
        return Err("expected vocation lookup".into());
    };
    assert_eq!(
        (request.capability, request.kind, request.payload.as_slice()),
        (199, 388, &[1, 0, 0, 20][..])
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn holdings_search_during_blessings_refresh_is_sent_and_not_overwritten() -> Result {
    check_blocked_holdings(false)
}

#[test]
fn latest_holdings_intent_wins_while_blessings_is_pending() -> Result {
    check_blocked_holdings(true)
}

fn check_blocked_holdings(replace: bool) -> Result {
    use crate::bevy_shell::game_ui::cyclopedia::{
        self, Control, HoldingsSearch, Kind as CharacterControl, Tab as CharacterTab,
    };
    use oteryn_client_runtime::cyclopedia_character::items::{Location, Page, filtered};

    let (mut app, mut commands, outbox) = blessings_fixture()?;
    outbox.bevy_holdings_initialize();
    blessings_reply(&outbox)?;
    cyclopedia::install(&mut app);
    // Cyclopedia's modal opens after Blessings has sent the initial request.
    let event = oteryn_input_actions::NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(24)?,
        state: oteryn_input_actions::ButtonState::Pressed,
        modifiers: oteryn_input_actions::Modifiers::one(oteryn_input_actions::Modifier::Control),
        repeat: false,
    };
    assert!(journal_play_link(&app)?.window_toggle("0199-cyclopedia-character-open", &[event]));
    app.update();
    assert!(
        matches!(outbox.poll_cyclopedia_command(&mut commands)?, PlayCommand::Feature(command) if command.payload == [1, 0, 0, 20])
    );
    outbox.bevy_cyclopedia_result(&result(
        TabView::GeneralStats(GeneralStats::default())
            .encode()
            .map_err(|_| "general stats")?,
    ));
    app.update();
    let click = |app: &mut App, kind| -> Result {
        let control = app
            .world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| (control.kind == kind).then_some(entity))
            .ok_or("Cyclopedia control")?;
        app.world_mut().trigger(Activate { entity: control });
        Ok(())
    };
    click(&mut app, CharacterControl::Tab(CharacterTab::Items))?;
    assert!(
        matches!(outbox.poll_cyclopedia_command(&mut commands)?, PlayCommand::Feature(command) if filtered::Query::decode(&command.payload).is_ok())
    );
    let empty_page = || -> std::result::Result<Vec<u8>, &'static str> {
        filtered::Page {
            holdings: Page {
                offset: 0,
                total: 0,
                rows: vec![],
            },
            names: vec![],
        }
        .encode()
        .map_err(|_| "holdings page")
    };
    outbox.bevy_cyclopedia_result(&result(empty_page()?));
    app.update();

    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::from_secs(6),
    ));
    app.update();
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        Duration::ZERO,
    ));
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(command) if command.payload == [6, 0, 0, 20])
    );
    assert!(journal_play_link(&app)?.blessings_panel().pending);

    let set_search = |app: &mut App, value| -> Result {
        let world = app.world_mut();
        world
            .query_filtered::<&mut EditableText, With<HoldingsSearch>>()
            .single_mut(world)?
            .editor_mut()
            .set_text(value);
        Ok(())
    };
    // The search is sent as it is typed.
    set_search(&mut app, "first search")?;
    app.world_mut().run_schedule(PostUpdate);
    let expected = if replace {
        set_search(&mut app, "latest search")?;
        let stash = app
            .world_mut()
            .query::<(Entity, &Control)>()
            .iter(app.world())
            .find_map(|(entity, control)| {
                (control.kind == CharacterControl::HoldingsLocation(Location::Stash))
                    .then_some(entity)
            })
            .ok_or("stash check box")?;
        app.world_mut().trigger(bevy::ui_widgets::ValueChange {
            source: stash,
            value: true,
            is_final: true,
        });
        app.world_mut().run_schedule(PostUpdate);
        // The inventory and the stash together have no single place to ask for.
        ("latest search", None)
    } else {
        ("first search", Some(Location::Inventory))
    };
    assert!(commands.try_recv().is_err());
    blessings_reply(&outbox)?;
    let sent = commands.try_recv();
    app.update();
    let search = app
        .world_mut()
        .query_filtered::<&EditableText, With<HoldingsSearch>>()
        .single(app.world())?
        .value()
        .to_string();
    let actual = sent.ok().and_then(|command| match command {
        PlayCommand::Feature(command) => filtered::Query::decode(&command.payload).ok(),
        _ => None,
    });
    assert_eq!(
        (
            actual
                .as_ref()
                .map(|query| (query.search.as_str(), query.location)),
            search.as_str()
        ),
        (Some(expected), expected.0),
        "the Blessings reply must send the latest holdings intent and the rebuilt field must retain it"
    );
    outbox.bevy_cyclopedia_result(&result(empty_page()?));
    assert!(
        commands.try_recv().is_err(),
        "a superseded filter must never send"
    );
    Ok(())
}

struct HudPeer {
    vocation: Option<(oneshot::Sender<()>, oneshot::Receiver<GatedCommandResult>)>,
    refuse_general: bool,
    ready: Option<oneshot::Sender<()>>,
    response: Option<oneshot::Receiver<GatedCommandResult>>,
}

impl Stepper for HudPeer {
    fn feature_selected(&self, capability: u32) -> bool {
        matches!(capability, 199 | 487)
    }

    async fn feature(
        &mut self,
        command: &FeatureCommand,
    ) -> std::result::Result<GatedCommandResult, SessionError> {
        assert_eq!((command.capability, command.kind), (199, 388));
        if command.payload == [1, 0, 0, 20]
            && let Some((started, vocation)) = self.vocation.take()
        {
            let _ = started.send(());
            return vocation.await.map_err(|_| SessionError::SessionUnusable);
        }
        if self.refuse_general && command.payload == [1, 0, 0, 20] {
            return Ok(GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::Rejected,
                payload: vec![],
            });
        }
        assert_eq!(command.payload, [1, 0, 0, 1]);
        self.response
            .take()
            .ok_or(SessionError::SessionUnusable)?
            .await
            .map_err(|_| SessionError::SessionUnusable)
    }

    async fn serve(&mut self, _duration: Duration) -> std::result::Result<(), SessionError> {
        if let Some(ready) = self.ready.take() {
            let _ = ready.send(());
        }
        tokio::task::yield_now().await;
        Ok(())
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }

    async fn step(&mut self, _: StepDirection) -> std::result::Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn combat(
        &mut self,
        _: CombatCommand,
    ) -> std::result::Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }

    async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
}

#[test]
fn spell_list_reopened_after_newer_hud_stats_success_has_no_stale_refusal() -> Result {
    run_hud_test(|| {
        check_hud_refresh(JournalReply::BeforeHover)?;
        check_hud_refresh(JournalReply::AfterHover)
    })
}

#[test]
fn spell_list_reopened_my_vocation_waiting_clears_after_hud_success() -> Result {
    run_hud_test(|| check_hud_refresh(JournalReply::AfterReclick))
}

fn run_hud_test(check: fn() -> Result) -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || check().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "HUD statistics test panicked")??;
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JournalReply {
    BeforeHover,
    AfterHover,
    AfterReclick,
}

fn check_hud_refresh(timing: JournalReply) -> Result {
    let (app, commands, outbox) =
        crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
    let (mut app, commands, outbox, original_id) = start_vocation_lookup_in(app, commands, outbox)?;
    activate_spell_control(&mut app, |kind| matches!(kind, Kind::Close))?;
    app.update();
    if timing == JournalReply::BeforeHover {
        refuse_statistics(&outbox, original_id);
    }
    let (ready, started) = oneshot::channel();
    let (send, response) = oneshot::channel();
    let peer = HudPeer {
        vocation: None,
        refuse_general: false,
        ready: Some(ready),
        response: Some(response),
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?
        .block_on(async {
            let task = tokio::spawn(crate::play::run_session(peer, commands, outbox.clone()));
            tokio::time::timeout(Duration::from_secs(5), started).await??;
            hover_skills_summary(&mut app)?;
            assert!(journal_play_link(&app)?.own_hud_vocation().1);
            if timing == JournalReply::AfterHover {
                refuse_statistics(&outbox, original_id);
                assert!(
                    !journal_play_link(&app)?
                        .cyclopedia_character_panel()
                        .pending
                );
            }
            open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
            app.update();
            app.update();
            if timing == JournalReply::AfterReclick {
                activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
                app.update();
                assert!(
                    journal_status_is(&mut app, "Waiting for the server")
                        || journal_status_is(&mut app, WAITING_FOR_VOCATION)
                );
                refuse_statistics(&outbox, original_id);
            }
            let refusal_while_pending = journal_status_is(&mut app, STATS_REFUSAL);
            send.send(GatedCommandResult {
                command_id: 3,
                server_sequence: 3,
                ..result(
                    TabView::GeneralStats(GeneralStats::default())
                        .encode_extended(&TabExtension {
                            vocation_id: Some(7),
                            deaths: None,
                        })
                        .map_err(|_| "general stats")?,
                )
            })
            .map_err(|_| "HUD query ended before the reply")?;
            tokio::time::timeout(Duration::from_secs(5), async {
                while journal_play_link(&app)?.own_hud_vocation() != (Some(7), false) {
                    tokio::task::yield_now().await;
                }
                Ok::<(), &'static str>(())
            })
            .await??;
            task.abort();
            assert!(task.await.is_err_and(|error| error.is_cancelled()));
            app.update();
            assert!(
                app.world_mut()
                    .query_filtered::<&Text, With<Status>>()
                    .iter(app.world())
                    .next()
                    .is_some()
            );
            assert!(
                !journal_status_is(&mut app, STATS_REFUSAL),
                "The newer HUD statistics success must clear the old Journal refusal"
            );
            assert!(
                !journal_status_is(&mut app, "Waiting for the server")
                    && !journal_status_is(&mut app, WAITING_FOR_VOCATION),
                "The HUD confirmed the vocation but the Journal still displays a waiting message"
            );
            assert_eq!(
                journal_play_link(&app)?
                    .cyclopedia_character_panel()
                    .own_vocation_id,
                Some(7)
            );
            assert!(
                !refusal_while_pending,
                "The newer HUD request must clear the refusal when queued"
            );
            Ok(())
        })
}

fn hover_skills_summary(app: &mut App) -> Result {
    let world = app.world_mut();
    world
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .tooltips_enabled = true;
    let summary = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, name)| (name.as_str() == "Skills base").then_some(entity))
        .ok_or("Skills summary")?;
    world
        .entity_mut(summary)
        .insert(bevy::picking::hover::Hovered(true));
    app.update();
    Ok(())
}

#[test]
fn queued_cyclopedia_my_vocation_survives_refused_hud_statistics() -> Result {
    run_hud_test(|| {
        let (mut app, mut commands, outbox) =
            crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
        outbox.bevy_cyclopedia_initialize(true, true, false);
        outbox.bevy_journal_spellbook_select();
        app.init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>();
        install(&mut app);
        app.update();
        open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
        assert!(
            matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.capability == 449)
        );
        app.update();
        activate_spell_control(&mut app, |kind| matches!(kind, Kind::Close))?;
        app.update();

        let (ready, started) = oneshot::channel();
        let (send, response) = oneshot::channel();
        let peer = HudPeer {
            vocation: None,
            refuse_general: false,
            ready: Some(ready),
            response: Some(response),
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(async {
                let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                tokio::time::timeout(Duration::from_secs(5), started).await??;
                hover_skills_summary(&mut app)?;
                assert!(journal_play_link(&app)?.own_hud_vocation().1);
                open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
                app.update();
                app.update();
                activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
                send.send(GatedCommandResult {
                    status: CommandStatus::Rejected,
                    ..result(vec![])
                })
                .map_err(|_| "HUD query ended before the reply")?;
                tokio::time::timeout(Duration::from_secs(5), async {
                    while journal_play_link(&app)?.own_hud_vocation().1 {
                        tokio::task::yield_now().await;
                    }
                    Ok::<(), &'static str>(())
                })
                .await??;
                app.update();
                assert!(
                    journal_status_is(&mut app, STATS_REFUSAL)
                        || journal_status_is(&mut app, VOCATION_QUEUED)
                        || journal_status_is(&mut app, WAITING_FOR_VOCATION),
                    "HUD refusal must keep the lookup or surface its refusal"
                );
                task.abort();
                Ok(())
            })
    })
}

#[test]
fn reply_bound_joined_my_vocation_survives_newer_general_stats_refusal() -> Result {
    run_hud_test(|| {
        let (mut app, mut commands, outbox) =
            crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
        outbox.bevy_cyclopedia_initialize(true, true, false);
        outbox.bevy_journal_spellbook_select();
        app.init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>();
        install(&mut app);
        crate::bevy_shell::game_ui::cyclopedia::install(&mut app);
        app.update();
        open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
        assert!(
            matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.capability == 449)
        );
        app.update();
        activate_spell_control(&mut app, |kind| matches!(kind, Kind::Close))?;
        app.update();

        let (ready, started) = oneshot::channel();
        let (send, response) = oneshot::channel();
        let peer = HudPeer {
            vocation: None,
            refuse_general: true,
            ready: Some(ready),
            response: Some(response),
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(async {
                let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                tokio::time::timeout(Duration::from_secs(5), started).await??;
                hover_skills_summary(&mut app)?;
                assert!(journal_play_link(&app)?.own_hud_vocation().1);
                open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
                app.update();
                app.update();
                activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
                activate_spell_control(&mut app, |kind| matches!(kind, Kind::Close))?;
                app.update();
                let event = oteryn_input_actions::NormalizedInputEvent::Key {
                    code: oteryn_input_actions::KeyCode::new(24)?,
                    state: oteryn_input_actions::ButtonState::Pressed,
                    modifiers: oteryn_input_actions::Modifiers::one(
                        oteryn_input_actions::Modifier::Control,
                    ),
                    repeat: false,
                };
                assert!(
                    journal_play_link(&app)?
                        .window_toggle("0199-cyclopedia-character-open", &[event])
                );
                app.update();
                send.send(GatedCommandResult {
                    status: CommandStatus::Rejected,
                    ..result(vec![])
                })
                .map_err(|_| "HUD query ended before the reply")?;
                tokio::time::timeout(Duration::from_secs(5), async {
                    let link = journal_play_link(&app)?;
                    loop {
                        let panel = link.cyclopedia_character_panel();
                        if !link.own_hud_vocation().1 && !panel.pending && panel.feedback.is_some()
                        {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                    Ok::<(), &'static str>(())
                })
                .await??;
                assert!(
                    journal_play_link(&app)?.window_toggle("0199-cyclopedia-character-open", &[])
                );
                open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
                app.update();
                app.update();
                assert!(
                    journal_status_is(&mut app, STATS_REFUSAL)
                        || journal_status_is(&mut app, VOCATION_QUEUED)
                        || journal_status_is(&mut app, WAITING_FOR_VOCATION),
                    "HUD refusal must keep the lookup or surface its refusal"
                );
                task.abort();
                Ok(())
            })
    })
}

#[test]
fn my_vocation_reply_is_applied_after_a_newer_hud_request() -> Result {
    run_hud_test(|| {
        let (mut app, mut commands, outbox) =
            crate::bevy_shell::game_ui::hud::tests::unstarted_app(false, None)?;
        outbox.bevy_cyclopedia_initialize(true, true, false);
        outbox.bevy_journal_spellbook_select();
        app.init_resource::<InputFocus>()
            .add_message::<bevy::input::keyboard::KeyboardInput>();
        install(&mut app);
        app.update();
        open_spells(&mut app.world_mut().non_send_mut::<HostOwner>());
        assert!(
            matches!(outbox.fixture_feature_command(commands.try_recv()?), Some(command) if command.capability == 449)
        );
        outbox.bevy_journal_spellbook_result(&result(
            Page {
                page: 0,
                total: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("spellbook page")?,
        ));
        app.update();

        activate_spell_control(&mut app, |kind| matches!(kind, Kind::MyVocation))?;
        app.update();
        assert!(
            journal_play_link(&app)?
                .cyclopedia_character_panel()
                .pending
        );
        let (started, dispatched) = oneshot::channel();
        let (send_vocation, vocation) = oneshot::channel();
        let (send_hud, response) = oneshot::channel();
        let peer = HudPeer {
            vocation: Some((started, vocation)),
            refuse_general: false,
            ready: None,
            response: Some(response),
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(async {
                let task = tokio::spawn(crate::play::run_session(peer, commands, outbox));
                tokio::time::timeout(Duration::from_secs(5), dispatched).await??;
                hover_skills_summary(&mut app)?;
                assert!(journal_play_link(&app)?.own_hud_vocation().1);
                send_vocation
                    .send(result(
                        TabView::GeneralStats(GeneralStats::default())
                            .encode_extended(&TabExtension {
                                vocation_id: Some(7),
                                deaths: None,
                            })
                            .map_err(|_| "general stats")?,
                    ))
                    .map_err(|_| "Vocation query ended before the reply")?;
                send_hud
                    .send(GatedCommandResult {
                        command_id: 2,
                        server_sequence: 2,
                        status: CommandStatus::Rejected,
                        payload: vec![],
                    })
                    .map_err(|_| "HUD query ended before the reply")?;
                tokio::time::timeout(Duration::from_secs(5), async {
                    let link = journal_play_link(&app)?;
                    while link.cyclopedia_character_panel().pending || link.own_hud_vocation().1 {
                        tokio::task::yield_now().await;
                    }
                    Ok::<(), &'static str>(())
                })
                .await??;
                app.update();
                assert_eq!(
                    journal_play_link(&app)?
                        .cyclopedia_character_panel()
                        .own_vocation_id,
                    Some(7)
                );
                task.abort();
                Ok(())
            })
    })
}
