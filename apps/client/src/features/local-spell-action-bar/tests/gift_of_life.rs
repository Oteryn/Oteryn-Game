use super::*;
use crate::combat_input::PlayCommand;
use crate::play::{
    BarAction, BarGesture, CustomAction, PassiveAbility, PlayLink, SpellAim, mailbox::lock,
    play_channel,
};
use oteryn_client_runtime::wheel_allocation::WheelResponse;
use oteryn_session::CommandStatus;
use std::time::{Duration, Instant};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

const GIFT: &str = r#"{"kind":"Passive","ability":"GiftOfLife"}"#;
const STATUS: u32 = oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS;

fn install(link: &PlayLink, outbox: &crate::play::Outbox) -> Result {
    use oteryn_session::spell_catalog::{SpellCatalogEntry, encode_catalog};
    let spell = SpellCatalogEntry {
        cast_index: 71,
        name: "Spell".into(),
        words: "spell".into(),
        level: 1,
        mana: 20,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: vec![],
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    };
    outbox.spell_catalog_initialize(
        true,
        Some(encode_catalog(&[spell]).map_err(|error| format!("{error:?}"))?),
    )?;
    assert!(link.assign_spell_slot(0, Some(71)));
    assert!(link.assign_bar_action(0, serde_json::from_str(GIFT)?));
    Ok(())
}

fn read(commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>) -> Result {
    assert!(matches!(commands.try_recv()?, PlayCommand::Wheel(request)
        if request.kind == STATUS && request.payload.is_empty() && !request.mutation));
    assert!(commands.try_recv().is_err());
    Ok(())
}

fn response(kind: u32, status: CommandStatus, payload: Vec<u8>) -> WheelResponse {
    WheelResponse {
        kind,
        status,
        payload,
        wheel: None,
        atelier: None,
        gift_activation: None,
        resources: None,
    }
}

fn payload(stage: u8, millis: u64) -> Vec<u8> {
    [&[stage][..], &millis.to_le_bytes()].concat()
}

#[test]
fn gift_of_life_assignment_owner_and_numeric_selector() -> Result {
    let (link, mut commands, outbox) = play_channel();
    crate::play::feature_local_spell_action_bar::input::edit_slot(
        &mut lock(&link.mailbox),
        &link.commands,
        14,
        &["2".into()],
    );
    assert_eq!(
        lock(&link.mailbox)
            .bar_actions
            .saved
            .0
            .get(&1)
            .map(serde_json::to_value)
            .transpose()?,
        Some(serde_json::from_str(GIFT)?),
    );
    install(&link, &outbox)?;
    let gift: BarAction = serde_json::from_str(GIFT)?;
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: crate::play::BarDock::Bottom,
        enabled: true,
        locked: true,
    }));
    let edit = lock(&link.mailbox).bar_actions.edit;
    assert!(!link.assign_bar_action(oteryn_client_runtime::spell::ACTION_BAR_SLOTS, gift.clone()));
    assert!(!link.assign_bar_action(
        0,
        BarAction::Multi {
            actions: vec![gift.clone()]
        }
    ));
    assert!(!link.bar_gesture(BarGesture::Aim {
        slot: 0,
        aim: SpellAim::Cursor
    }));
    assert!(!link.bar_gesture(BarGesture::Swap { from: 0, to: 2 }));
    assert_eq!(lock(&link.mailbox).bar_actions.edit, edit);
    assert!(link.bar_gesture(BarGesture::Configure {
        bar: 0,
        dock: crate::play::BarDock::Bottom,
        enabled: true,
        locked: false,
    }));
    assert!(link.bar_gesture(BarGesture::Swap { from: 0, to: 2 }));
    assert_eq!(lock(&link.mailbox).bar_actions.saved.0.get(&2), Some(&gift));
    assert!(link.assign_spell_slot(2, None));
    assert!(!lock(&link.mailbox).bar_actions.saved.0.contains_key(&2));
    assert!(link.assign_bar_action(2, gift.clone()));
    assert!(link.archive_clear(2));
    assert!(!lock(&link.mailbox).bar_actions.saved.0.contains_key(&2));
    assert!(link.assign_spell_slot(0, Some(71)));
    assert!(link.assign_bar_action(0, gift));
    assert!(link.spell_bar_bind(&["71".into(), "".into(), "".into(), "".into()]));
    link.cast_spell_slot(NonZeroU32::MIN);
    link.clear_bar_action(0);
    link.clear_bar_action(1);
    assert!(lock(&link.mailbox).bar_actions.saved.0.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_slot_inputs_consume_archived_spell_fallback() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    for entry in [
        "direct",
        "gesture",
        "legacy tick",
        "per-slot chord",
        "custom action",
        "submit",
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
        install(&link, &outbox)?;
        outbox.wheel_initialize(true, false, false);
        for _ in 0..2 {
            match entry {
                "direct" => link.cast_spell_slot(NonZeroU32::MIN),
                "gesture" => assert!(link.bar_gesture(BarGesture::Cast { slot: 0 })),
                "legacy tick" => {
                    view.cast(NonZeroU32::MIN);
                    view.tick(&link).map_err(|error| format!("{error:?}"))?;
                }
                "per-slot chord" => {
                    assert!(link.bind_action_key(0, "SUPER+F12"));
                    assert!(link.custom_hotkeys_input(&[NormalizedInputEvent::Key {
                        code: KeyCode::new(69)?,
                        state: ButtonState::Pressed,
                        modifiers: Modifiers::one(Modifier::Super),
                        repeat: false,
                    }]));
                }
                "custom action" => {
                    assert!(link.custom_hotkey_action(&view, &CustomAction::ActionBar { slot: 1 }))
                }
                _ => crate::play::feature_local_spell_action_bar::input::submit(
                    &mut lock(&link.mailbox),
                    &link.commands,
                    1,
                    &[],
                ),
            }
        }
        read(&mut commands)?;
        assert!(!link.wheel_panel().open);
    }
    Ok(())
}

#[test]
fn gift_of_life_read_admission_preserves_pending_and_rolls_back_failed_send() -> Result {
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    assert!(link.spell_slot_tooltips()[0].contains("Unavailable"));
    outbox.wheel_initialize(true, false, false);
    lock(&link.mailbox).scope_pending = true;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    lock(&link.mailbox).scope_pending = false;
    lock(&link.mailbox).death.dead = true;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    lock(&link.mailbox).death.dead = false;
    #[cfg(bevy_shell)]
    {
        let _modal = link.bevy_server_modal_fixture();
        link.cast_spell_slot(NonZeroU32::MIN);
        assert!(commands.try_recv().is_err());
    }
    let mut id = [1; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let foreign =
        oteryn_client_ui::wheel_allocation::inspect_character(&mut lock(&link.mailbox).wheel, id)
            .ok_or("inspect request")?;
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    assert_eq!(link.wheel_panel().pending.as_ref(), Some(&foreign));
    outbox.wheel_result(&response(foreign.kind, CommandStatus::Rejected, vec![]));
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    drop(receiver);
    let failing_link = PlayLink {
        mailbox: link.mailbox.clone(),
        commands: sender,
        owns_session: false,
    };
    failing_link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    assert!(link.wheel_panel().pending.is_none());
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    link.cast_spell_slot(NonZeroU32::MIN);
    read(&mut commands)?;
    Ok(())
}

#[test]
fn gift_of_life_wheel_reducer_projects_valid_status_only() -> Result {
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(1, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    for (stage, millis, expected) in [
        (0, 0, "Inactive"),
        (1, 0, "Stage 1 · Ready"),
        (2, 0, "Stage 2 · Ready"),
        (3, 0, "Stage 3 · Ready"),
        (3, 90_500, "Stage 3 · Cooldown 91 s"),
    ] {
        link.cast_spell_slot(NonZeroU32::MIN);
        read(&mut commands)?;
        assert!(link.spell_slot_tooltips()[0].contains("Checking status"));
        outbox.wheel_result(&response(
            STATUS,
            CommandStatus::Accepted,
            payload(stage, millis),
        ));
        let tooltip = &link.spell_slot_tooltips()[0];
        assert!(
            tooltip.contains("Gift of Life") && tooltip.contains(expected),
            "{tooltip}"
        );
        let compact = expected
            .split_once(" · ")
            .map_or(expected, |(_, state)| state);
        assert!(link.spell_slot_labels()[0].contains(compact.trim_start_matches("Cooldown ")));
    }
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.action_bar.labels = false;
    settings.preferences.action_bar.cooldown_numbers = false;
    settings.sync_local_preferences(&link);
    assert_eq!(link.spell_slot_labels()[0], "Cooldown");
    assert!(link.spell_slot_tooltips()[0].contains("Stage 3 · Cooldown"));
    settings.preferences.action_bar.cooldowns = false;
    settings.sync_local_preferences(&link);
    assert_eq!(link.spell_slot_labels()[0], "");
    lock(&link.mailbox).wheel.gift_status_refresh_at = Some(Instant::now());
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    lock(&link.mailbox).wheel.gift_status_refresh_at = None;
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    for (kind, status, bytes) in [
        (STATUS, CommandStatus::Rejected, payload(1, 0)),
        (
            STATUS,
            CommandStatus::DuplicateOutcomeExpired,
            payload(1, 0),
        ),
        (STATUS, CommandStatus::Accepted, vec![1; 8]),
        (STATUS, CommandStatus::Accepted, vec![1; 10]),
        (STATUS, CommandStatus::Accepted, payload(4, 0)),
        (
            oteryn_session::wheel_presentation::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER,
            CommandStatus::Accepted,
            payload(1, 0),
        ),
    ] {
        link.cast_spell_slot(NonZeroU32::MIN);
        read(&mut commands)?;
        outbox.wheel_result(&response(kind, status, bytes));
        assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    }
    Ok(())
}

#[test]
fn gift_of_life_unbound_scope_fences_retained_wheel_observation() -> Result {
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    link.cast_spell_slot(NonZeroU32::MIN);
    read(&mut commands)?;
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(0, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Inactive"));
    outbox.reset_unbound_scope();
    assert_eq!(link.wheel_panel().gift_status, Some((0, 0)));
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(1, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    link.cast_spell_slot(NonZeroU32::MIN);
    read(&mut commands)?;
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(2, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Stage 2 · Ready"));
    Ok(())
}
#[cfg(bevy_shell)]
#[test]
fn gift_of_life_wheel_button_and_due_poll_share_projection() -> Result {
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    link.use_shared_frontend();
    lock(&link.mailbox).wheel.open = true;
    let reply = response(STATUS, CommandStatus::Accepted, payload(2, 0));
    assert!(link.wheel_control_bound(
        &link.wheel_panel(),
        crate::play::WheelControl::GiftStatus,
        false
    ));
    read(&mut commands)?;
    outbox.wheel_result(&reply);
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    link.cast_spell_slot(NonZeroU32::MIN);
    read(&mut commands)?;
    outbox.wheel_result(&reply);
    assert!(link.spell_slot_tooltips()[0].contains("Stage 2 · Ready"));
    assert!(link.wheel_control_bound(
        &link.wheel_panel(),
        crate::play::WheelControl::GiftStatus,
        false
    ));
    read(&mut commands)?;
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(3, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Stage 3 · Ready"));
    lock(&link.mailbox).wheel.gift_status_refresh_at = Some(Instant::now());
    link.wheel_poll_preview();
    read(&mut commands)?;
    outbox.wheel_result(&reply);
    assert!(link.spell_slot_tooltips()[0].contains("Stage 2 · Ready"));
    Ok(())
}

#[test]
fn gift_of_life_chat_namespace_and_session_end_fence_status() -> Result {
    use oteryn_platform_client::native_login::PublicClass;
    use oteryn_session::{AppliedDelta, ChatLog, SessionEvent};
    for end in [
        "chat snapshot",
        "logout refusal",
        "logout",
        "outbox end",
        "link drop",
    ] {
        let (link, mut commands, outbox) = play_channel();
        install(&link, &outbox)?;
        outbox.wheel_initialize(true, false, false);
        let mut settings = crate::play::SettingsState::new(None);
        settings.sync_bar_actions(&link);
        link.cast_spell_slot(NonZeroU32::MIN);
        read(&mut commands)?;
        outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(0, 0)));
        assert!(link.spell_slot_tooltips()[0].contains("Inactive"));
        if end == "link drop" {
            drop(link);
            assert!(lock(&outbox.0).bar_actions.saved.0.is_empty());
            assert!(lock(&outbox.0).wheel.pending.is_none());
            continue;
        }
        match end {
            "chat snapshot" => outbox.push(vec![SessionEvent::ChatSnapshot(AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: ChatLog::default(),
            })]),
            "logout refusal" => {
                link.cast_spell_slot(NonZeroU32::MIN);
                read(&mut commands)?;
                link.request_logout();
                assert!(matches!(commands.try_recv()?, PlayCommand::Logout));
                outbox.logout_refused(None);
            }
            "logout" => outbox.logged_out(),
            _ => outbox.end(PublicClass::SessionUnavailable),
        }
        outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(3, 0)));
        let label = &link.spell_slot_tooltips()[0];
        assert!(
            !label.contains("Inactive") && label.contains("Ready") == (end == "logout refusal"),
            "{end}: {label}"
        );
        let (fresh, mut fresh_commands, fresh_outbox) = play_channel();
        settings.sync_bar_actions(&fresh);
        assert!(fresh.spell_slot_tooltips()[0].contains("Gift of Life"));
        assert!(fresh.spell_slot_tooltips()[0].contains("Unavailable"));
        fresh_outbox.wheel_initialize(true, false, false);
        fresh.cast_spell_slot(NonZeroU32::MIN);
        read(&mut fresh_commands)?;
        fresh_outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(3, 0)));
        assert!(fresh.spell_slot_tooltips()[0].contains("Stage 3 · Ready"));
    }
    Ok(())
}

#[test]
fn gift_of_life_tracking_routes_the_imported_chord_and_keeps_selection_exclusive() -> Result {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    let view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    let choice = link
        .custom_hotkey_choices()
        .into_iter()
        .find(|(label, _)| label == "Passive: Gift of Life")
        .ok_or("Gift of Life choice")?
        .1;
    let mut settings = crate::play::SettingsState::new(None);
    let imported = serde_json::from_str(r#"{"kind":"passive_status","ability":"GiftOfLife"}"#)?;
    assert_eq!(choice, imported);
    settings
        .preferences
        .assign_custom_hotkey("SUPER+F9", imported)?;
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(66)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Super),
        repeat: false,
    };
    assert!(settings.input_in_context(&[event], false).0.is_empty());
    let actions = settings.take_custom_actions();
    assert_eq!(actions, [choice]);
    let gift = &actions[0];
    assert!(link.custom_hotkey_action(&view, gift));
    assert!(link.custom_hotkey_status().contains("Unavailable"));
    assert!(commands.try_recv().is_err());
    assert!(lock(&link.mailbox).bar_actions.saved.0.is_empty());
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    lock(&link.mailbox).scope_pending = true;
    assert!(link.custom_hotkey_action(&view, gift));
    assert!(commands.try_recv().is_err());
    lock(&link.mailbox).scope_pending = false;
    assert!(link.custom_hotkey_action(&view, gift));
    read(&mut commands)?;
    let mut reply = response(STATUS, CommandStatus::Accepted, payload(1, 0));
    reply.gift_activation = Some(Ok(oteryn_session::wheel::GiftActivationReply(Some(
        [7; 16],
    ))
    .encode()
    .ok_or("activation encoding")?));
    outbox.wheel_result(&reply);
    assert!(link.wheel_panel().gift_activation.is_some());
    assert_eq!(link.custom_hotkey_status(), link.spell_slot_tooltips()[0]);
    assert!(link.custom_hotkey_status().contains("Stage 1 · Ready"));
    assert!(link.custom_hotkey_action(
        &view,
        &CustomAction::PassiveStatus {
            ability: PassiveAbility::Harmony
        }
    ));
    assert!(link.custom_hotkey_status().contains("Harmony"));
    assert!(link.custom_hotkey_action(&view, &CustomAction::Passive { cast_index: 71 }));
    assert!(link.custom_hotkey_status().contains("Spell"));
    {
        let mailbox = lock(&link.mailbox);
        assert!(mailbox.tracked_custom_passive.is_none());
        assert_eq!(mailbox.tracked_custom_ability, Some(71));
    }
    assert!(commands.try_recv().is_err());
    assert!(link.custom_hotkey_action(&view, gift));
    read(&mut commands)?;
    assert!(lock(&link.mailbox).tracked_custom_ability.is_none());
    outbox.logged_out();
    assert!(link.custom_hotkey_status().is_empty());
    Ok(())
}

#[test]
fn gift_of_life_scope_handoff_drains_the_source_read_and_blocks_instance_input() -> Result {
    use oteryn_session::activity_scope::{
        ActivityScope, ActivityScopeSnapshot, encode_activity_scope,
    };
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};

    struct Destination(ActivityScopeSnapshot);

    impl crate::play::Stepper for Destination {
        async fn step(
            &mut self,
            _: StepDirection,
        ) -> std::result::Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn serve(&mut self, _: Duration) -> std::result::Result<(), SessionError> {
            Ok(())
        }

        fn drain(&mut self) -> Vec<SessionEvent> {
            Vec::new()
        }

        async fn combat(
            &mut self,
            _: crate::combat_input::CombatCommand,
        ) -> std::result::Result<crate::combat_input::CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }

        async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }

        fn game_session_id(&self) -> Option<[u8; 16]> {
            Some(self.0.session)
        }

        fn feature_snapshot(&self, domain: u32) -> Option<Vec<u8>> {
            (domain == 99)
                .then(|| encode_activity_scope(&self.0).ok())
                .flatten()
        }
    }

    let (link, commands, outbox) = play_channel();
    let receiver = std::sync::Arc::new(std::sync::Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    let mut source = [1; 16];
    source[6] = 0x70;
    source[8] = 0x80;
    let mut successor = source;
    successor[15] = 2;
    lock(&link.mailbox).scope_session = Some(source);
    let mut settings = crate::play::SettingsState::new(None);
    settings.sync_bar_actions(&link);
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(link.wheel_panel().pending.is_some());
    let mut destination = Destination(ActivityScopeSnapshot {
        handoff: source,
        source_session: source,
        session: successor,
        scope: ActivityScope::Instance {
            world: source,
            instance: successor,
        },
        scope_generation: 1,
        connection_generation: 1,
        lease_generation: 2,
        selection: vec![oteryn_protocol_oteryn::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1],
        requires_ack: false,
    });
    assert!(outbox.scope_publish(&mut destination));
    assert_eq!(
        lock(&link.mailbox).activity_scope.as_ref(),
        Some(&destination.0)
    );
    assert!(
        receiver
            .lock()
            .map_err(|_| "command receiver lock")?
            .try_recv()
            .is_err()
    );
    outbox.wheel_initialize(true, false, false);
    settings.sync_bar_actions(&link);
    outbox.wheel_result(&response(STATUS, CommandStatus::Accepted, payload(3, 0)));
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    // Settle the destination presentation. The known instance still blocks the read.
    link.scope_presented(successor);
    assert!(!lock(&link.mailbox).scope_pending);
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(
        receiver
            .lock()
            .map_err(|_| "command receiver lock")?
            .try_recv()
            .is_err()
    );
    Ok(())
}

#[test]
fn gift_of_life_rescue_push_never_establishes_tile_status() -> Result {
    use oteryn_session::{
        ActorCooldownUpdate, ActorCooldowns, ActorVitals, AppliedDelta, SessionEvent,
    };
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    outbox.push(vec![SessionEvent::GiftOfLife {
        cooldowns: AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ActorCooldownUpdate {
                value: ActorCooldowns {
                    server_now_ms: 0,
                    rtt_ms: None,
                    entries: vec![],
                },
                received_at: Instant::now(),
                snapshot: false,
            },
        },
        vitals: AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health: 30,
                max_health: 100,
                ..Default::default()
            },
        },
    }]);
    assert_eq!(
        lock(&link.mailbox).vitals.map(|vitals| vitals.health),
        Some(30)
    );
    assert!(link.spell_slot_tooltips()[0].contains("Unknown"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_auto_insert_skips_the_passive_and_archive_assignment_replaces_it() -> Result {
    use oteryn_client_runtime::spell_catalog::spellbook_details::{DetailedSpell, Page};
    use oteryn_session::GatedCommandResult;
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    assert!(link.spell_bar_bind(&["".into(), "".into(), "".into(), "".into()]));
    let mut settings = crate::play::SettingsState::new(None);
    settings.preferences.action_bar.auto_insert = true;
    settings.sync_local_preferences(&link);
    let labels = link.spell_slot_labels();
    assert!(labels[0].contains("Gift"));
    assert!(labels[1].contains("Spell"));
    let spell = lock(&link.mailbox).spell_catalog.catalog.entries()[0].clone();
    outbox.spellbook_details_initialize(true);
    assert!(link.spellbook_open());
    assert!(
        outbox
            .fixture_feature_command(commands.try_recv()?)
            .is_some_and(|command| command.capability == 449)
    );
    let page = Page {
        page: 0,
        total: 1,
        entries: vec![DetailedSpell {
            spell,
            vocations: 1,
            premium: false,
            magic_level: 0,
        }],
    };
    outbox.spellbook_details_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: page.encode().ok_or("spellbook page encoding")?,
    });
    assert!(link.archive_assign(0, 0));
    let labels = link.spell_slot_labels();
    assert!(labels[0].contains("Spell"));
    assert!(!labels[0].contains("Gift"));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn gift_of_life_review_and_retry_leave_paid_wheel_work_intact() -> Result {
    use oteryn_client_runtime::wheel_allocation::{atelier, wheel};
    use oteryn_client_ui::wheel_allocation::Intent;
    let (link, mut commands, outbox) = play_channel();
    install(&link, &outbox)?;
    outbox.wheel_initialize(true, false, false);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.wheel.synchronized = true;
        mailbox.wheel.confirmed_wheel = Some(wheel::WheelAllocationReply {
            refused: false,
            revision: 4,
            points: [0; 36],
            vessels: None,
        });
        mailbox.wheel.confirmed_atelier = Some(atelier::AtelierReply {
            refused: false,
            revision: 4,
            gems: vec![],
            grades: vec![],
            quality_quotes: vec![atelier::QualityQuote {
                quality: 0,
                reveal_gold: 123,
                switch_gold: 456,
                fragment_kind: 0,
                fragment_min: 9,
                fragment_max: 11,
            }],
            grade_quotes: vec![],
        });
    }
    link.wheel_request(Intent::Reveal);
    let panel = link.wheel_panel();
    let paid = &panel.gems.review.as_ref().ok_or("paid review")?.command;
    assert!(paid.mutation);
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    assert_eq!(link.wheel_panel(), panel);
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.wheel.gems.review = None;
        mailbox.wheel.retry = Some(paid.clone());
    }
    let panel = link.wheel_panel();
    link.cast_spell_slot(NonZeroU32::MIN);
    assert!(commands.try_recv().is_err());
    assert_eq!(link.wheel_panel(), panel);
    Ok(())
}
