//! A death query the logout dropped must not keep the player on the death window.
use super::audit_cases::{push_respawn, receipt_id};
use super::*;
use crate::combat_input::PlayCommand;
use crate::play::tests::tests_audit::logout::refused_requests::driver::{
    Fixture, Window, with_driver,
};
use oteryn_session::death_protection::{
    DeathProtection, DeathProtectionReply, DeathReport, DeathReportReply, DeathType,
};
use oteryn_session::{CommandStatus, GatedCommandResult};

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

/// Play goes on; a query that repeats itself would hold every command behind its next wait.
#[test]
fn a_death_query_the_server_left_unanswered_is_not_repeated() -> Result {
    use crate::play::mailbox::{lock, logout::unsent::Fate};
    let (link, mut commands, outbox) = play_channel();
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    let query = outbox.death_command(&mut commands)?;
    assert_eq!(query, protection_query());
    lock(&link.mailbox).settle_unsent(query, Fate::Unknown);
    assert!(outbox.death_command(&mut commands).is_err());
    push_respawn(&outbox, Some(receipt_id(3)));
    let query = outbox.death_command(&mut commands)?;
    assert_eq!(query, report_query());
    lock(&link.mailbox).settle_unsent(query, Fate::Unknown);
    assert!(outbox.death_command(&mut commands).is_err());
    Ok(())
}

/// The worker took the query, and the logout fence stopped its first write.
fn stopped_query(prepare: impl FnOnce(&Fixture) -> Result) -> std::result::Result<Fixture, String> {
    let fixture = Fixture::new();
    fixture.outbox.death_protection_initialize(true);
    fixture.outbox.death_report_extensions(true, false, false);
    prepare(&fixture).map_err(|error| error.to_string())?;
    fixture.refuse_around(Window::NotWritten, |_| {})?;
    Ok(fixture)
}

#[test]
fn a_death_query_the_logout_stopped_is_asked_again() -> std::result::Result<(), String> {
    with_driver(|| {
        let fixture = stopped_query(|_| Ok(()))?;
        assert_eq!(fixture.next(), Ok(protection_query()));

        let fixture = stopped_query(|fixture| {
            let payload = DeathProtectionReply(Some(DeathProtection {
                occurrence: receipt_id(5),
                consumed: vec![],
            }))
            .encode()
            .ok_or("death protection")?;
            fixture.outbox.death_protection_result(&GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            });
            Ok(())
        })?;
        assert_eq!(
            fixture.next(),
            Ok(report_query()),
            "the report of the retained death"
        );
        Ok(())
    })
}

#[test]
fn a_death_after_a_refused_logout_can_be_acknowledged() -> std::result::Result<(), String> {
    with_driver(|| {
        let fixture = stopped_query(|_| Ok(()))?;
        let death = receipt_id(4);
        push_respawn(&fixture.outbox, Some(death));
        assert_eq!(fixture.next(), Ok(report_query()));
        fixture.outbox.death_report_result(&report(death)?);
        let mut view =
            PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|error| format!("{error:?}"))?;
        view.tick(&fixture.link)
            .map_err(|end| format!("{end:?}"))?;
        assert!(
            view.acknowledge_death(&fixture.link),
            "the death window stays open"
        );
        Ok(())
    })
}
