use crate::input::StepDir;
use crate::play::{PlayView, play_channel};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorVitals, AppliedDelta, SessionEvent};

#[test]
fn native_enter_acknowledges_respawn_through_normal_input_route()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[])?;
    outbox.vitals(Some(ActorVitals { health: 0, max_health: 150, ..Default::default() }));
    view.tick(&link).map_err(|_| "tick")?;
    let _ = outbox.death_command(&mut commands);
    outbox.vitals(Some(ActorVitals { health: 150, max_health: 150, ..Default::default() }));
    view.tick(&link).map_err(|_| "tick")?;
    let enter = [NormalizedInputEvent::Key {
        code: KeyCode::new(40)?, state: ButtonState::Pressed,
        modifiers: Modifiers::NONE, repeat: false,
    }];
    assert!(view.world_pointer_input(&link, &enter)?);
    assert!(!view.gameplay_input_blocked(&link));
    view.arrow(StepDir::South);
    view.tick(&link).map_err(|_| "tick")?;
    assert!(commands.try_recv().is_ok());
    Ok(())
}

#[test]
fn death_blocks_input_and_respawn_does_not_replay_pending_actions() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    let event = |health| {
        SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            },
        })
    };
    view.arrow(StepDir::North);
    outbox.push(vec![event(0)]);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(view.hud_status().contains("You are dead"));
    link.request_combat(crate::combat_input::CombatCommand::Attack(
        oteryn_session::EntityRef {
            identity: [7; 16],
            generation: 1,
        },
    ));
    link.request(StepDir::West);
    view.arrow(StepDir::East);
    view.cast(std::num::NonZeroU32::new(1).ok_or("spell")?);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(commands.try_recv().is_err());
    assert!(outbox.death_command(&mut commands).is_err());
    outbox.push(vec![event(150)]);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(view.acknowledge_death(&link));
    assert!(!view.hud_status().contains("You are dead"));
    assert!(commands.try_recv().is_err());
    view.arrow(StepDir::South);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(commands.try_recv().is_ok());
    Ok(())
}

#[test]
fn coalesced_death_resets_targets_and_both_input_queues() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    link.request(StepDir::North);
    view.arrow(StepDir::West);
    view.in_flight = true;
    let target = crate::input::Targetable {
        tile: TileCoord::new(2, 1),
        kind: crate::input::TargetKind::Entity,
        glyph: true,
        entity: Some(oteryn_session::EntityRef {
            identity: [7; 16],
            generation: 1,
        }),
        item: None,
    };
    view.scene = crate::scene::Scene::centered_with(
        std::sync::Arc::new(crate::map::World::builtin().map_err(|e| e.to_string())?),
        None,
        TileCoord::new(1, 1),
        StepDir::South,
        &[],
        &[target],
    )
    .map_err(|e| e.to_string())?;
    view.scene
        .select_tile(target.tile)
        .map_err(|e| e.to_string())?;
    assert!(view.scene.target().is_some());
    for health in [0, 150] {
        outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            },
        })]);
    }
    assert!(outbox.death_command(&mut commands).is_err());
    assert_eq!(view.tick(&link), Ok(()));
    assert!(view.acknowledge_death(&link));
    assert!(!view.death.dead);
    assert!(!view.in_flight);
    assert!(view.scene.target().is_none());
    assert!(view.inputs.is_empty());
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn default_vitals_are_not_death_and_death_clears_target_walk() {
    let (_, _, outbox) = play_channel();
    let mut mailbox = crate::play::mailbox::lock(&outbox.0);
    mailbox.apply_death_vitals(ActorVitals::default());
    assert!(!mailbox.death.dead);
    mailbox.target_walk.pending = true;
    mailbox.target_walk.feedback = Some("old target");
    mailbox.apply_death_vitals(ActorVitals {
        health: 0,
        max_health: 150,
        ..Default::default()
    });
    assert!(mailbox.death.dead);
    assert!(!mailbox.target_walk.pending);
    assert!(mailbox.target_walk.feedback.is_none());
}

#[test]
fn queued_world_actions_are_discarded_while_logout_remains_available() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    link.request_combat(crate::combat_input::CombatCommand::Cast(
        std::num::NonZeroU32::new(1).ok_or("spell")?,
    ));
    crate::play::mailbox::lock(&outbox.0).daily_reward.selected = true;
    link.daily_reward_request(oteryn_client_ui::daily_reward::Intent::Refresh);
    assert!(crate::play::mailbox::lock(&outbox.0).daily_reward.pending);
    link.request_logout();
    link.request(StepDir::North);
    outbox.vitals(Some(ActorVitals {
        health: 0,
        max_health: 150,
        ..Default::default()
    }));
    assert!(!crate::play::mailbox::lock(&outbox.0).daily_reward.pending);
    link.daily_reward_request(oteryn_client_ui::daily_reward::Intent::Refresh);
    assert!(!crate::play::mailbox::lock(&outbox.0).daily_reward.pending);
    assert_eq!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Logout)
    );
    assert!(outbox.death_command(&mut commands).is_err());
    Ok(())
}

#[test]
fn coalesced_respawn_before_reset_drain_cannot_leave_movement_pending() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.target_walk_initialize(true);
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    assert_eq!(view.tick(&link), Ok(()));
    view.arrow(StepDir::East);
    assert_eq!(view.tick(&link), Ok(()));
    // The view runs before the session loop drains its reset barrier.
    assert!(!view.in_flight);
    assert!(commands.try_recv().is_err());
    assert!(link.request_target_walk(oteryn_session::ActorPosition {
        x: 2,
        y: 1,
        floor: 0
    }));
    assert!(!crate::play::mailbox::lock(&outbox.0).target_walk.pending);
    assert!(outbox.death_command(&mut commands).is_err());
    assert!(view.acknowledge_death(&link));
    assert_eq!(view.tick(&link), Ok(()));
    view.arrow(StepDir::East);
    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Step(StepDir::East))
    );
    outbox.stepped(crate::play::tests::moved_to(2, 1, 0));
    assert_eq!(view.tick(&link), Ok(()));
    assert!(!view.in_flight);
    assert!(link.request_target_walk(oteryn_session::ActorPosition {
        x: 3,
        y: 1,
        floor: 0
    }));
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::TargetWalk(_))
    ));
    Ok(())
}

#[test]
fn arrow_waits_for_death_reset_after_respawn_acknowledgement() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
        assert_eq!(view.tick(&link), Ok(()));
    }
    assert!(view.acknowledge_death(&link));

    // Input can arrive after acknowledgement but before the next view tick.
    view.arrow(StepDir::South);
    assert_eq!(view.tick(&link), Ok(()));
    assert!(!view.in_flight);
    assert!(commands.try_recv().is_err());
    assert!(outbox.death_command(&mut commands).is_err());

    assert_eq!(view.tick(&link), Ok(()));
    assert_eq!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Step(StepDir::South))
    );
    Ok(())
}

#[test]
fn death_notice_preserves_logout_feedback_and_server_warning() -> Result<(), String> {
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    view.logout_line = Some("Logout refused".into());
    outbox.vitals(Some(ActorVitals {
        health: 0,
        max_health: 150,
        ..Default::default()
    }));
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: oteryn_session::ServerMessage::Warning("Server warning".into()),
    })]);
    assert_eq!(view.tick(&link), Ok(()));
    let status = view.hud_status();
    assert!(status.contains("You are dead"));
    assert!(status.contains("Logout refused"));
    assert!(status.contains("Server warning"));
    Ok(())
}

#[test]
fn death_protection_is_requested_at_login_and_after_respawn_and_shown_in_hud() -> Result<(), String>
{
    use oteryn_session::death_protection::{DeathProtection, DeathProtectionReply};
    let (link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    let command = outbox
        .death_command(&mut commands)
        .map_err(|e| e.to_string())?;
    assert!(
        matches!(command, crate::combat_input::PlayCommand::Feature(ref value) if value.capability == 382 && value.kind == 664)
    );
    let value = DeathProtectionReply(Some(DeathProtection {
        occurrence: [7; 16],
        consumed: vec!["oteryn:blessing.twist_of_fate".into()],
    }));
    outbox.death_protection_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: value.encode().ok_or("encode")?,
    });
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.hud_status().contains("Twist Of Fate"));
    assert_eq!(
        crate::play::mailbox::lock(&outbox.0)
            .death
            .protection
            .as_ref()
            .ok_or("death receipt")?
            .occurrence,
        [7; 16]
    );
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Feature(_))
    ));
    outbox.death_protection_result(&oteryn_session::GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![0, 1],
    });
    assert!(outbox.death_command(&mut commands).is_err());
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.acknowledge_death(&link));
    assert!(
        view.hud_status().contains("Twist Of Fate"),
        "malformed reply must not invent consumption"
    );
    Ok(())
}

#[test]
fn coalesced_alive_vitals_refreshes_death_receipt_without_query_feedback() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    assert!(outbox.death_command(&mut commands).is_ok());
    let result = |payload| oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload,
    };
    outbox.death_protection_result(&result(vec![0]));
    let alive = ActorVitals {
        health: 150,
        max_health: 150,
        ..Default::default()
    };
    // Publishing the cached current vitals after a command never causes feedback.
    outbox.vitals(Some(alive));
    assert!(outbox.death_command(&mut commands).is_err());
    // The wire may coalesce dead and respawn revisions into one alive delta.
    outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 3,
        value: alive,
    })]);
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Feature(_))
    ));
    assert!(
        outbox.death_command(&mut commands).is_err(),
        "single query in flight"
    );
    let value = oteryn_session::death_protection::DeathProtectionReply(Some(
        oteryn_session::death_protection::DeathProtection {
            occurrence: [8; 16],
            consumed: vec!["oteryn:blessing.spiritual_shielding".into()],
        },
    ));
    outbox.death_protection_result(&result(value.encode().ok_or("encode")?));
    outbox.vitals(Some(alive));
    assert!(outbox.death_command(&mut commands).is_err());
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.hud_status().contains("Spiritual Shielding"));
    assert_eq!(
        crate::play::mailbox::lock(&outbox.0)
            .death
            .protection
            .as_ref()
            .ok_or("death receipt")?
            .occurrence,
        [8; 16]
    );
    Ok(())
}

#[test]
fn paired_rescue_vitals_schedule_a_death_protection_refresh() {
    let (_, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    assert!(outbox.death_command(&mut commands).is_ok());
    outbox.death_protection_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![0],
    });
    assert!(outbox.death_command(&mut commands).is_err());

    outbox.push(vec![SessionEvent::GiftOfLife {
        cooldowns: AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: oteryn_session::ActorCooldownUpdate {
                value: oteryn_protocol_oteryn::presentation::ActorCooldowns {
                    server_now_ms: 1,
                    rtt_ms: None,
                    entries: Vec::new(),
                },
                received_at: std::time::Instant::now(),
                snapshot: false,
            },
        },
        vitals: AppliedDelta {
            server_sequence: 3,
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health: 30,
                max_health: 1_000,
                ..Default::default()
            },
        },
    }]);
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Feature(_))
    ));
    assert!(outbox.death_command(&mut commands).is_err());
}

#[test]
fn paired_gift_of_life_vitals_refresh_death_protection() {
    use oteryn_session::{ActorCooldownUpdate, ActorCooldowns};
    let (_link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    assert!(outbox.death_command(&mut commands).is_ok());
    outbox.death_protection_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![0],
    });
    assert!(outbox.death_command(&mut commands).is_err());
    outbox.push(vec![SessionEvent::GiftOfLife {
        cooldowns: AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: ActorCooldownUpdate {
                value: ActorCooldowns {
                    server_now_ms: 0,
                    rtt_ms: None,
                    entries: vec![],
                },
                received_at: std::time::Instant::now(),
                snapshot: false,
            },
        },
        vitals: AppliedDelta {
            server_sequence: 3,
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health: 20,
                max_health: 100,
                ..Default::default()
            },
        },
    }]);
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::Feature(command)) if command.capability == 382 && command.kind == 664
    ));
    assert!(outbox.death_command(&mut commands).is_err());
}

#[test]
fn coalesced_death_keeps_acknowledgement_notice_after_server_respawn() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    assert!(outbox.death_command(&mut commands).is_err());
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    link.request(StepDir::North);
    assert!(
        commands.try_recv().is_err(),
        "movement waits for acknowledgement"
    );
    let notice = view
        .death_modal_notice()
        .ok_or("death must survive respawn until acknowledgement")?;
    assert!(notice.contains("Press Enter"));
    assert!(notice.contains("temple"));
    Ok(())
}

#[test]
fn death_details_use_only_a_fresh_post_death_protection_receipt() -> Result<(), String> {
    use oteryn_session::death_protection::{DeathProtection, DeathProtectionReply};
    let (link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    assert!(outbox.death_command(&mut commands).is_ok());
    let receipt = |occurrence, consumed| -> Result<_, String> {
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: DeathProtectionReply(Some(DeathProtection {
                occurrence,
                consumed,
            }))
            .encode()
            .ok_or("receipt")?,
        })
    };
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    // A login query can finish after death. It must not become this death's details.
    outbox.death_protection_result(&receipt(
        [1; 16],
        vec!["oteryn:blessing.twist_of_fate".into()],
    )?);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(
        !view
            .death_modal_notice()
            .ok_or("notice")?
            .contains("Twist Of Fate")
    );
    assert!(outbox.death_command(&mut commands).is_ok());
    outbox.death_protection_result(&receipt([2; 16], vec![])?);
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("notice")?;
    assert!(notice.contains("No blessings or Twist of Fate"));
    assert!(!notice.contains("Experience lost:"));
    Ok(())
}

#[test]
fn death_report_renders_server_values_once_per_death() -> Result<(), String> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::{
        CommandStatus, GatedCommandResult,
        death_protection::{
            CAPABILITY_DEATH_AND_BLESSINGS_V1, COMMAND_TYPE_DEATH_REPORT_QUERY, DeathProtection,
            DeathProtectionReply, DeathReport, DeathReportReply, DeathType,
        },
    };

    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(PlayCommand::Feature(command)) if command.capability == 382 && command.kind == 664
    ));
    outbox.death_protection_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: DeathProtectionReply(None).encode().ok_or("empty receipt")?,
    });

    for (id, death_type, label) in [(2, DeathType::Pvp, "PvP"), (3, DeathType::Pve, "PvE")] {
        for health in [0, 150] {
            outbox.vitals(Some(ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            }));
        }
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.capability == CAPABILITY_DEATH_AND_BLESSINGS_V1
                && command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
        ));
        outbox.death_report_result(&GatedCommandResult {
            command_id: u64::from(id),
            server_sequence: u64::from(id),
            status: CommandStatus::Accepted,
            payload: DeathReportReply(Some(DeathReport {
                protection: DeathProtection {
                    occurrence: [id; 16],
                    consumed: vec!["oteryn:blessing.spiritual_shielding".into()],
                },
                death_type,
                experience_lost: 12_345,
            }))
            .encode()
            .ok_or("report")?,
        });
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("notice")?;
        assert!(notice.contains("Experience lost: 12345"));
        assert!(notice.contains("Spiritual Shielding"));
        assert!(notice.contains(&format!("Death type: {label}")));

        outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: u64::from(id),
            base_revision: 0,
            new_revision: 1,
            value: ActorVitals {
                health: 149,
                max_health: 150,
                ..Default::default()
            },
        })]);
        assert!(
            outbox.death_command(&mut commands).is_err(),
            "living vitals must not repeat the query for this death"
        );
        assert!(view.acknowledge_death(&link));
    }
    Ok(())
}

#[test]
fn death_report_empty_or_refused_keeps_acknowledgement_without_loss_lines() -> Result<(), String> {
    use oteryn_session::{CommandStatus, GatedCommandResult, death_protection::DeathReportReply};

    for status in [CommandStatus::Accepted, CommandStatus::Rejected] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
        outbox.death_protection_initialize(true);
        outbox.death_report_extensions(true, false, false);
        for health in [0, 150] {
            outbox.vitals(Some(ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            }));
        }
        assert!(outbox.death_command(&mut commands).is_ok());
        outbox.death_report_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: DeathReportReply(None).encode().ok_or("empty reply")?,
        });
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("notice")?;
        assert!(notice.contains("Press Enter"));
        let notice = notice.to_ascii_lowercase();
        for field in ["experience", "skill", "item", "consumed", "death type"] {
            assert!(!notice.contains(field), "{notice}");
        }
        assert!(view.acknowledge_death(&link));
    }
    Ok(())
}

#[test]
fn death_acknowledgement_refuses_a_newer_unseen_death_and_discards_queued_actions()
-> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    for _ in 0..2 {
        link.request(StepDir::North);
        for health in [0, 150] {
            outbox.vitals(Some(ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            }));
        }
        assert!(
            !view.acknowledge_death(&link),
            "unseen deaths cannot be acknowledged"
        );
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
    }
    assert!(outbox.death_command(&mut commands).is_err());
    assert!(view.acknowledge_death(&link));
    assert!(
        !view.acknowledge_death(&link),
        "acknowledgement is idempotent"
    );
    assert!(view.death_modal_notice().is_none());
    link.request(StepDir::East);
    assert!(matches!(
        commands.try_recv(),
        Ok(crate::combat_input::PlayCommand::Step(StepDir::East))
    ));
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn death_discards_queued_battle_and_bulk_moves_and_releases_controls() -> Result<(), String> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::raw_feature::FeatureCommand;
    use oteryn_protocol_oteryn::world_object::UseTarget;
    use oteryn_session::{container_batch, item_rotate, quick_loot};
    let (link, mut commands, outbox) = play_channel();
    let movement = oteryn_client_runtime::inventory::MoveRequest {
        source: std::num::NonZeroU64::MIN,
        destination: oteryn_session::ItemMoveDestination::MainBackpack,
        count: None,
    };
    for command in [
        PlayCommand::MoveItem(movement),
        PlayCommand::MovementSpeech(oteryn_session::ChatIntent::Say {
            mode: oteryn_session::ChatSpeechMode::Say,
            text: "exani hur up".into(),
        }),
        PlayCommand::BrowseFieldMove(oteryn_session::ItemMoveIntent {
            source: movement.source,
            destination: movement.destination,
        }),
        PlayCommand::WorldContext(oteryn_client_runtime::world_interaction::Command {
            target: oteryn_client_runtime::world_interaction::Target::Item(movement.source),
            action: oteryn_client_runtime::world_interaction::Action::Use,
            selection: None,
        }),
        PlayCommand::MoveContents(vec![movement]),
        PlayCommand::MoveContainerContents(vec![movement]),
        PlayCommand::Feature(FeatureCommand {
            capability: item_rotate::CAPABILITY_ITEM_ROTATE_V1,
            kind: item_rotate::COMMAND_TYPE_ITEM_ROTATE,
            payload: item_rotate::encode(&UseTarget::Item(movement.source)).map_err(|error| format!("{error:?}"))?,
        }),
        PlayCommand::Feature(FeatureCommand {
            capability: container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
            kind: container_batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
            payload: container_batch::Request::Confirm { preview: movement.source }.encode(),
        }),
        PlayCommand::Feature(FeatureCommand {
            capability: quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
            kind: quick_loot::COMMAND_TYPE_QUICK_LOOT_DISTRIBUTE,
            payload: quick_loot::encode_quick_loot_view_request(&quick_loot::QuickLootRequest {
                action: quick_loot::QuickLootAction::Distribute,
                category: None,
                recipient: None,
                corpse: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: None,
                filter_definition_ref: None,
            }, movement.source).map_err(|error| format!("{error:?}"))?,
        }),
    ] {
        link.commands.send(command).map_err(|e| e.to_string())?;
    }
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.battle.combat = Some(oteryn_session::ActorCombatState {
            target: None,
            modes: oteryn_session::FightModes::DEFAULT,
            in_fight: false,
        });
        mailbox.item_movement.pending = true;
        mailbox.containers.bulk.pending = true;
        mailbox.browse_field.pending = true;
        mailbox.world_context.pending = true;
        mailbox.chat_public.pending = true;
        #[cfg(bevy_shell)]
        {
            use crate::play::feature_0602_managed_container_move::protocol::Status;
            mailbox.item_rotate.pending = true;
            mailbox.managed_move.active = Some((1, Status::Confirming));
        }
        mailbox.discovery.loot.pending = Some(oteryn_client_ui::quick_loot::Action::Managed(
            oteryn_client_ui::quick_loot::DestinationEdit::Distribute(movement.source),
        ));
    }
    link.battle_request(oteryn_client_ui::battle::Action::Stop);
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals { health, max_health: 150, ..Default::default() }));
    }
    assert!(outbox.death_command(&mut commands).is_err());
    let mailbox = crate::play::mailbox::lock(&link.mailbox);
    assert!(!mailbox.battle.pending);
    assert!(mailbox.battle.pending_command.is_none());
    assert!(!mailbox.item_movement.pending);
    assert!(!mailbox.world_context.pending);
    assert!(!mailbox.containers.bulk.pending);
    assert!(!mailbox.browse_field.pending);
    assert!(!mailbox.chat_public.pending);
    assert!(mailbox.discovery.loot.pending.is_none());
    #[cfg(bevy_shell)]
    {
        assert!(!mailbox.item_rotate.pending);
        assert!(mailbox.managed_move.active.is_none());
    }
    Ok(())
}

#[test]
fn death_preserves_queued_public_chat_pending_state() {
    let (link, mut commands, outbox) = play_channel();
    crate::play::mailbox::lock(&link.mailbox).chat_public.selected = true;
    link.chat_public_request(oteryn_client_ui::chat_public_channels::Intent::Open(oteryn_session::ChatRoom::World));
    outbox.vitals(Some(ActorVitals { health: 0, max_health: 150, ..Default::default() }));
    assert!(matches!(outbox.death_command(&mut commands), Ok(crate::combat_input::PlayCommand::ChatPublic(_))));
    assert!(crate::play::mailbox::lock(&link.mailbox).chat_public.pending);
}

#[test]
fn death_outcome_renders_only_the_current_respawn_receipt() -> Result<(), String> {
    use crate::{combat_input::PlayCommand, play::mailbox::lock};
    use oteryn_session::{
        CLIENT_SUPPORTED_CAPABILITIES, CommandStatus, GatedCommandResult,
        death_protection::{
            CAPABILITY_DEATH_AND_BLESSINGS_V1, CAPABILITY_DEATH_OUTCOME_V1,
            COMMAND_TYPE_DEATH_REPORT_QUERY, DeathItemLoss, DeathOutcome, DeathProtection,
            DeathReport, DeathReportReply, DeathSkillLoss, DeathType,
        },
    };

    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_DEATH_AND_BLESSINGS_V1));
    assert!(CLIENT_SUPPORTED_CAPABILITIES.contains(&CAPABILITY_DEATH_OUTCOME_V1));
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, true);
    let key = "oteryn:item.tibia.i2854";
    lock(&link.mailbox)
        .cyclopedia_character
        .items
        .names
        .insert(key.into(), "Backpack".into());

    let losses = DeathOutcome {
        skills: vec![
            DeathSkillLoss {
                family: 0,
                levels_lost: 1,
                progress_bps_lost: Some(-125),
            },
            DeathSkillLoss {
                family: 7,
                levels_lost: 2,
                progress_bps_lost: None,
            },
        ],
        items: vec![
            DeathItemLoss {
                instance: [1; 16],
                item_type: key.into(),
                count: 1,
                backpack: true,
            },
            DeathItemLoss {
                instance: [2; 16],
                item_type: "oteryn:item.tibia.i3031".into(),
                count: 4,
                backpack: false,
            },
        ],
    };
    for (id, outcome) in [(1, losses), (2, DeathOutcome::default())] {
        for health in [0, 150] {
            outbox.vitals(Some(ActorVitals {
                health,
                max_health: 150,
                ..Default::default()
            }));
        }
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let pending = view.death_modal_notice().ok_or("pending notice")?;
        assert!(!pending.contains("from main backpack"));
        assert!(!pending.contains("equipped backpack"));
        assert!(!pending.contains("No items lost"));

        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command))
                if command.capability == CAPABILITY_DEATH_AND_BLESSINGS_V1
                    && command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
                    && command.payload.is_empty()
        ));
        outbox.death_report_result(&GatedCommandResult {
            command_id: u64::from(id),
            server_sequence: u64::from(id),
            status: CommandStatus::Accepted,
            payload: DeathReportReply(Some(DeathReport {
                protection: DeathProtection {
                    occurrence: [id; 16],
                    consumed: vec![],
                },
                experience_lost: 100,
                death_type: DeathType::Pve,
            }))
            .encode_with_outcome(&outcome)
            .ok_or("extended report")?,
        });
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("death outcome notice")?;
        assert!(notice.contains("Experience lost: 100"));
        if id == 1 {
            assert!(notice.contains("1 × Backpack (equipped backpack)"));
            assert!(notice.contains("4 × oteryn:item.tibia.i3031"));
            assert!(notice.contains("Magic · Levels lost 1 · Progress lost -1.25%"));
            assert!(notice.contains("Fishing · Levels lost 2 · Progress lost unknown"));
            assert!(!notice.contains("No items lost"));
        } else {
            assert!(notice.contains("No items lost"));
            assert!(!notice.contains("Skills lost"));
            assert!(!notice.contains("from main backpack"));
            assert!(!notice.contains("equipped backpack"));
        }
        assert!(view.acknowledge_death(&link));
    }
    Ok(())
}

#[test]
fn respawn_acknowledgement_waits_for_projected_death_losses() -> Result<(), String> {
    use oteryn_session::{
        CommandStatus, GatedCommandResult,
        death_protection::{
            DeathItemLoss, DeathOutcome, DeathProtection, DeathReport, DeathReportReply,
            DeathSkillLoss, DeathType,
        },
    };

    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, true);
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(
        !view.acknowledge_death(&link),
        "report has yet to be requested"
    );
    assert!(outbox.death_command(&mut commands).is_ok());
    assert!(!view.acknowledge_death(&link), "report is in flight");

    let payload = DeathReportReply(Some(DeathReport {
        protection: DeathProtection {
            occurrence: [1; 16],
            consumed: vec![],
        },
        experience_lost: 100,
        death_type: DeathType::Pve,
    }))
    .encode_with_outcome(&DeathOutcome {
        skills: vec![DeathSkillLoss {
            family: 0,
            levels_lost: 1,
            progress_bps_lost: Some(125),
        }],
        items: vec![DeathItemLoss {
            instance: [2; 16],
            item_type: "oteryn:item.tibia.i3031".into(),
            count: 4,
            backpack: false,
        }],
    })
    .ok_or("death report")?;
    outbox.death_report_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
    assert!(
        !view.acknowledge_death(&link),
        "report has yet to be projected"
    );
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("death report notice")?;
    assert!(notice.contains("Magic · Levels lost 1 · Progress lost 1.25%"));
    assert!(notice.contains("4 × oteryn:item.tibia.i3031"));
    assert!(view.acknowledge_death(&link));
    assert!(view.death_modal_notice().is_none());
    Ok(())
}

#[test]
fn recovered_death_overlay_keeps_latest_occurrence_and_does_not_merge_dropped_prior_receipt()
-> Result<(), String> {
    // audit row L12-200
    use oteryn_session::{CommandStatus, GatedCommandResult, death_protection::{DeathProtection, DeathReport, DeathReportReply, DeathType}};
    let (link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, true, false);
    outbox.vitals(Some(ActorVitals { health: 0, max_health: 100, ..Default::default() }));
    outbox.vitals(Some(ActorVitals { health: 100, max_health: 100, ..Default::default() }));
    let _report_query = outbox.death_command(&mut commands).map_err(|e| format!("{e:?}"))?;
    let latest = [2; 16];
    outbox.death_report_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: DeathReportReply(Some(DeathReport {
            protection: DeathProtection { occurrence: latest, consumed: vec![] },
            experience_lost: 20,
            death_type: DeathType::Pve,
        })).encode().ok_or("death report")?,
    });
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("death overlay")?;
    assert!(notice.contains("Experience lost: 20"));
    assert!(!notice.contains("pending"));
    Ok(())
}
