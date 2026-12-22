//! A death query the logout dropped must not keep the player on the death window.
use super::audit_cases::{push_respawn, receipt_id};
use super::*;
use crate::combat_input::PlayCommand;
use oteryn_session::death_protection::{DeathProtection, DeathReport, DeathReportReply, DeathType};
use oteryn_session::LogoutResult;
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::sync::{Arc, Mutex};

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

fn protection_query() -> PlayCommand {
    PlayCommand::Feature(oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 382,
        kind: 664,
        payload: Vec::new(),
    })
}

fn report_query() -> PlayCommand {
    PlayCommand::Feature(oteryn_client_ui::death_and_blessings::request_death_report())
}

fn report(occurrence: [u8; 16]) -> std::result::Result<GatedCommandResult, &'static str> {
    Ok(GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: DeathReportReply(Some(DeathReport {
            protection: DeathProtection {
                occurrence,
                consumed: vec![],
            },
            experience_lost: 20,
            death_type: DeathType::Pve,
        }))
        .encode()
        .ok_or("death report")?,
    })
}

#[test]
fn a_new_death_is_reported_while_an_older_query_has_no_answer() -> Result {
    let (_link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    assert_eq!(outbox.death_command(&mut commands), Ok(protection_query()));
    push_respawn(&outbox, Some(receipt_id(3)));
    assert_eq!(outbox.death_command(&mut commands), Ok(report_query()));
    Ok(())
}

#[test]
fn a_death_after_a_refused_logout_can_be_acknowledged() -> Result {
    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    assert_eq!(outbox.scope_command(&receiver), Ok(protection_query()));
    // The logout takes the place of the reply, and combat keeps the player in the world.
    link.request_logout();
    assert_eq!(outbox.scope_command(&receiver), Ok(PlayCommand::Logout));
    outbox.logout_refused(Some(LogoutResult::InFight {
        retry_after_ms: 3000,
    }));
    assert_eq!(
        outbox.scope_command(&receiver),
        Ok(protection_query()),
        "the dropped query was not asked again"
    );

    link.request_logout();
    assert_eq!(outbox.scope_command(&receiver), Ok(PlayCommand::Logout));
    outbox.logout_refused(Some(LogoutResult::InFight {
        retry_after_ms: 3000,
    }));
    let death = receipt_id(4);
    push_respawn(&outbox, Some(death));
    assert_eq!(outbox.scope_command(&receiver), Ok(report_query()));
    outbox.death_report_result(&report(death)?);
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[])?;
    view.tick(&link).map_err(|end| format!("{end:?}"))?;
    assert!(view.acknowledge_death(&link), "the death window stays open");
    Ok(())
}
