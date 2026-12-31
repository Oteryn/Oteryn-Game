#[test]
fn death_preserves_queued_public_chat_pending_state() {
    let (link, mut commands, outbox) = play_channel();
    crate::play::mailbox::lock(&link.mailbox)
        .chat_public
        .selected = true;
    link.chat_public_request(oteryn_client_ui::chat_public_channels::Intent::Open(
        oteryn_session::ChatRoom::World,
    ));
    outbox.vitals(Some(ActorVitals {
        health: 0,
        max_health: 150,
        ..Default::default()
    }));
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(crate::combat_input::PlayCommand::ChatPublic(_))
    ));
    assert!(
        crate::play::mailbox::lock(&link.mailbox)
            .chat_public
            .pending
    );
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
                death_occurrence_id: (health == 0).then_some(audit_cases::receipt_id(id)),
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
                    occurrence: audit_cases::receipt_id(id),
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
            death_occurrence_id: (health == 0).then_some(audit_cases::receipt_id(1)),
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
            occurrence: audit_cases::receipt_id(1),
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

#[path = "audit_cases.rs"]
mod audit_cases;

#[path = "reply_feedback.rs"]
mod reply_feedback;

#[path = "refused_logout.rs"]
mod refused_logout;

#[cfg(bevy_shell)]
#[test]
fn death_discards_a_queued_stow_of_a_whole_container() -> Result<(), String> {
    use crate::play::mailbox::lock;
    use oteryn_client_ui::stash::ContainerStow;
    let (link, mut commands, outbox) = play_channel();
    let preview = std::num::NonZeroU64::MIN;
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.stash.open = true;
        mailbox.stash.selected = true;
        mailbox.stash.container_selected = true;
        mailbox.stash.container_stow = ContainerStow::Quoted {
            id: preview,
            quantity: 5,
        };
    }
    link.stash_container_request(
        &link.stash_panel(),
        oteryn_session::container_batch::Request::Confirm { preview },
    );
    assert!(link.stash_panel().pending);
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    while let Ok(command) = outbox.death_command(&mut commands) {
        if let crate::combat_input::PlayCommand::Feature(command) = command
            && command.capability == oteryn_session::container_batch::CAPABILITY_STASH_CONTAINER_V1
        {
            return Err("the stow of the life before was sent".into());
        }
    }
    assert!(!link.stash_panel().pending);
    assert_eq!(link.stash_panel().container_stow, ContainerStow::Idle);
    Ok(())
}

#[test]
fn death_closes_the_question_how_many_to_move() -> Result<(), String> {
    use crate::play::mailbox::lock;
    use oteryn_client_ui::inventory::movement::DragItem;
    let (link, _commands, outbox) = play_channel();
    let item = DragItem {
        equipped: false,
        handle: 7_u64.try_into().map_err(|_| "handle")?,
        count: 20,
    };
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.item_movement.prompt =
            Some((item, oteryn_session::ItemMoveDestination::MainBackpack));
    }
    for health in [150, 0] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
    let movement = &lock(&link.mailbox).item_movement;
    assert!(movement.prompt.is_none() && movement.dragged.is_none());
    Ok(())
}
