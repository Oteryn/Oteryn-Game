use super::{
    audit_cases::{push_respawn, receipt_id},
    *,
};
use crate::combat_input::PlayCommand;
use oteryn_session::{
    CommandStatus, GatedCommandResult,
    death_protection::{COMMAND_TYPE_DEATH_OCCURRENCE, DeathProtection, DeathProtectionReply},
};

fn result(status: CommandStatus, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    }
}

#[test]
fn death_occurrence_feedback_is_visible_after_respawn() -> Result<(), String> {
    for (status, payload, feedback) in [
        (
            CommandStatus::Accepted,
            vec![0],
            "No death occurrence is available.",
        ),
        (
            CommandStatus::Rejected,
            vec![],
            "The server refused the death occurrence query.",
        ),
        (
            CommandStatus::Accepted,
            vec![],
            "The server sent an invalid death occurrence reply.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            vec![],
            "The death occurrence reply has expired.",
        ),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
        outbox.death_protection_initialize(true);
        outbox.death_report_extensions(false, true, false);
        push_respawn(&outbox, Some(receipt_id(1)));
        assert!(outbox.death_command(&mut commands).is_ok());
        let receipt = DeathProtectionReply(Some(DeathProtection {
            occurrence: receipt_id(1),
            consumed: vec![],
        }))
        .encode()
        .ok_or("encode receipt")?;
        outbox.death_protection_result(&result(CommandStatus::Accepted, receipt.clone()));
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_OCCURRENCE
        ));
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        assert!(!view.acknowledge_death(&link), "occurrence is in flight");
        outbox.death_occurrence_result(&result(status, payload));
        assert!(outbox.death_command(&mut commands).is_err());
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("death notice")?;
        assert!(notice.contains(feedback), "{notice}");
        assert!(view.acknowledge_death(&link));
        assert!(view.hud_status().contains(feedback));
        #[cfg(bevy_shell)]
        assert!(
            view.death_hud_notice()
                .is_some_and(|(_, text)| text.contains(feedback))
        );

        outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: ActorVitals {
                health: 149,
                max_health: 150,
                ..Default::default()
            },
        })]);
        assert!(outbox.death_command(&mut commands).is_ok());
        outbox.death_protection_result(&result(CommandStatus::Accepted, receipt));
        assert!(
            outbox.death_command(&mut commands).is_err(),
            "refreshing the same receipt must not requeue the occurrence"
        );
    }
    Ok(())
}

#[test]
fn death_protection_refresh_clears_refusal_and_hides_prior_receipt() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    assert!(outbox.death_command(&mut commands).is_ok());
    let receipt = DeathProtectionReply(Some(DeathProtection {
        occurrence: receipt_id(1),
        consumed: vec!["oteryn:blessing.twist_of_fate".into()],
    }))
    .encode()
    .ok_or("encode receipt")?;
    outbox.death_protection_result(&result(CommandStatus::Accepted, receipt.clone()));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.hud_status().contains("Twist Of Fate"));

    push_respawn(&outbox, Some(receipt_id(2)));
    assert!(outbox.death_command(&mut commands).is_ok());
    outbox.death_protection_result(&result(CommandStatus::Rejected, vec![]));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let feedback = "The server refused the death protection query.";
    let notice = view.death_modal_notice().ok_or("death notice")?;
    assert!(notice.contains(feedback), "{notice}");
    assert!(view.acknowledge_death(&link));
    assert!(view.hud_status().contains(feedback));
    assert!(!view.hud_status().contains("Twist Of Fate"));

    outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: ActorVitals {
            health: 149,
            max_health: 150,
            ..Default::default()
        },
    })]);
    assert!(outbox.death_command(&mut commands).is_ok());
    outbox.death_protection_result(&result(CommandStatus::Accepted, receipt));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(!view.hud_status().contains(feedback));
    assert!(!view.hud_status().contains("Twist Of Fate"));
    Ok(())
}

#[test]
fn death_report_empty_or_refused_keeps_acknowledgement_without_loss_lines() -> Result<(), String> {
    use oteryn_session::death_protection::{COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply};

    for (status, feedback) in [
        (CommandStatus::Accepted, "No death report is available."),
        (
            CommandStatus::Rejected,
            "The server refused the death report query.",
        ),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
        outbox.death_protection_initialize(true);
        outbox.death_report_extensions(true, false, false);
        push_respawn(&outbox, Some(receipt_id(1)));
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
        ));
        outbox.death_report_result(&GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status,
            payload: if status == CommandStatus::Accepted {
                DeathReportReply(None).encode().ok_or("empty reply")?
            } else {
                vec![]
            },
        });
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("notice")?;
        assert!(notice.contains("Press Enter"));
        assert!(notice.contains(feedback), "{notice}");
        let notice = notice.to_ascii_lowercase();
        for field in ["experience", "skill", "item", "consumed", "death type"] {
            assert!(!notice.contains(field), "{notice}");
        }
        assert!(view.acknowledge_death(&link));
        assert!(view.hud_status().contains(feedback));
        #[cfg(bevy_shell)]
        assert!(
            view.death_hud_notice()
                .is_some_and(|(_, text)| text.contains(feedback))
        );
    }
    Ok(())
}

#[test]
fn refused_death_report_does_not_restore_prior_receipt_after_continue() -> Result<(), String> {
    use oteryn_session::death_protection::COMMAND_TYPE_DEATH_REPORT_QUERY;

    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    assert!(outbox.death_command(&mut commands).is_ok());
    let prior_receipt = DeathProtectionReply(Some(DeathProtection {
        occurrence: receipt_id(1),
        consumed: vec!["oteryn:blessing.twist_of_fate".into()],
    }))
    .encode()
    .ok_or("encode prior death receipt")?;
    outbox.death_protection_result(&result(CommandStatus::Accepted, prior_receipt));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.hud_status().contains("Twist Of Fate"));

    push_respawn(&outbox, Some(receipt_id(2)));
    assert!(matches!(
        outbox.death_command(&mut commands),
        Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
    ));
    outbox.death_report_result(&result(CommandStatus::Rejected, vec![]));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let feedback = "The server refused the death report query.";
    let notice = view.death_modal_notice().ok_or("death notice")?;
    assert!(notice.contains(feedback), "{notice}");
    assert!(!notice.contains("Twist Of Fate"), "{notice}");

    // The Continue button invokes this same acknowledgement.
    assert!(view.acknowledge_death(&link));
    assert!(view.death_modal_notice().is_none());
    let hud = view.hud_status();
    assert!(hud.contains(feedback), "{hud}");
    assert!(!hud.contains("Twist Of Fate"), "{hud}");
    Ok(())
}

#[test]
fn death_report_failure_is_visible_and_acknowledgeable() -> Result<(), String> {
    use oteryn_session::death_protection::{COMMAND_TYPE_DEATH_REPORT_QUERY, DeathReportReply};

    for (status, feedback) in [
        (
            CommandStatus::Rejected,
            "The server refused the death report query.",
        ),
        (
            CommandStatus::Accepted,
            "The server sent an invalid death report reply.",
        ),
        (
            CommandStatus::DuplicateOutcomeExpired,
            "The death report reply has expired.",
        ),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
        outbox.death_protection_initialize(true);
        outbox.death_report_extensions(true, false, false);
        push_respawn(&outbox, Some(receipt_id(1)));
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
        ));
        outbox.death_report_result(&result(status, vec![]));
        assert!(outbox.death_command(&mut commands).is_err());
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("death notice")?;
        assert!(notice.contains(feedback), "{notice}");
        assert!(notice.contains("Press Enter"));
        let refresh = |sequence| {
            outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: ActorVitals {
                    health: 149,
                    max_health: 150,
                    ..Default::default()
                },
            })]);
        };
        refresh(2);
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
        ));
        outbox.death_report_result(&result(status, vec![]));
        refresh(3);
        assert!(
            outbox.death_command(&mut commands).is_err(),
            "retry is bounded"
        );
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        assert!(view.acknowledge_death(&link));

        push_respawn(&outbox, Some(receipt_id(2)));
        assert!(matches!(
            outbox.death_command(&mut commands),
            Ok(PlayCommand::Feature(command)) if command.kind == COMMAND_TYPE_DEATH_REPORT_QUERY
        ));
        let payload = DeathReportReply(None)
            .encode()
            .ok_or("encode empty report")?;
        outbox.death_report_result(&result(CommandStatus::Accepted, payload));
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("new death notice")?;
        assert!(!notice.contains(feedback), "{notice}");
        assert!(view.acknowledge_death(&link));
    }
    Ok(())
}

#[path = "authoritative.rs"]
mod authoritative;

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub fn bevy_death_query_fixture(&self, report: bool) {
        self.death_protection_initialize(true);
        self.death_report_extensions(report, !report, false);
    }

    pub fn bevy_next_death_query(
        &self,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    ) -> Result<PlayCommand, tokio::sync::mpsc::error::TryRecvError> {
        self.death_command(commands)
    }

    pub fn bevy_death_query_reply(
        &self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        payload: Vec<u8>,
    ) {
        use oteryn_session::death_protection::{
            COMMAND_TYPE_DEATH_OCCURRENCE, COMMAND_TYPE_DEATH_PROTECTION_QUERY,
            COMMAND_TYPE_DEATH_REPORT_QUERY,
        };
        let result = result(CommandStatus::Accepted, payload);
        match command.kind {
            COMMAND_TYPE_DEATH_REPORT_QUERY => self.death_report_result(&result),
            COMMAND_TYPE_DEATH_OCCURRENCE => self.death_occurrence_result(&result),
            COMMAND_TYPE_DEATH_PROTECTION_QUERY => self.death_protection_result(&result),
            kind => assert_eq!(
                kind, COMMAND_TYPE_DEATH_REPORT_QUERY,
                "expected a death query"
            ),
        }
    }
}
