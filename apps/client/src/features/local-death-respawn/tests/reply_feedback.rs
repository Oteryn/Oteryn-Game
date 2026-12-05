use super::*;
use crate::combat_input::PlayCommand;
use oteryn_session::{
    CommandStatus, GatedCommandResult,
    death_protection::{
        COMMAND_TYPE_DEATH_OCCURRENCE, DeathProtection, DeathProtectionReply,
    },
};

fn respawn(outbox: &crate::play::Outbox) {
    for health in [0, 150] {
        outbox.vitals(Some(ActorVitals {
            health,
            max_health: 150,
            ..Default::default()
        }));
    }
}

fn result(status: CommandStatus, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    }
}

#[test]
fn death_occurrence_failure_is_visible_after_respawn() -> Result<(), String> {
    for (status, feedback) in [
        (CommandStatus::Rejected, "The server refused the death occurrence query."),
        (CommandStatus::Accepted, "The server sent an invalid death occurrence reply."),
        (CommandStatus::DuplicateOutcomeExpired, "The death occurrence reply has expired."),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
        outbox.death_protection_initialize(true);
        outbox.death_report_extensions(false, true, false);
        respawn(&outbox);
        assert!(outbox.death_command(&mut commands).is_ok());
        let receipt = DeathProtectionReply(Some(DeathProtection {
            occurrence: [1; 16],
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
        outbox.death_occurrence_result(&result(status, vec![]));
        assert!(outbox.death_command(&mut commands).is_err());
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let notice = view.death_modal_notice().ok_or("death notice")?;
        assert!(notice.contains(feedback), "{notice}");
        assert!(view.acknowledge_death(&link));
        assert!(view.hud_status().contains(feedback));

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
