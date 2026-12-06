use super::*;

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
    let latest = receipt_id(2);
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

#[test]
fn native_death_replies_reject_the_transient_drome_namespace() {
    use crate::play::mailbox::lock;
    use oteryn_session::{CommandStatus, GatedCommandResult};
    let reply = |payload| GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    };
    let committed = receipt_id(0x21);
    let mut drome = committed;
    drome[6] = 0x80;
    let protection = |id: [u8; 16]| [vec![1], id.to_vec(), vec![0]].concat();
    let blow = |id: [u8; 16]| [vec![2], id.to_vec(), vec![3]].concat();
    let (link, _, outbox) = play_channel();
    let mut accepted = Vec::new();
    outbox.death_protection_result(&reply(protection(drome)));
    if lock(&link.mailbox).death.protection.is_some() {
        accepted.push("664");
    }
    for (outcome, name) in [(false, "6331"), (true, "6331/692")] {
        let (link, _, outbox) = play_channel();
        outbox.death_report_extensions(true, true, outcome);
        let mut payload = protection(drome);
        payload.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0]);
        if outcome {
            payload.extend_from_slice(&[0, 0, 0]);
        }
        outbox.death_report_result(&reply(payload));
        if lock(&link.mailbox).death.protection.is_some() {
            accepted.push(name);
        }
    }

    let (link, _, outbox) = play_channel();
    outbox.death_protection_result(&reply(protection(committed)));
    outbox.death_occurrence_result(&reply(blow(committed)));
    let notice = || {
        let mailbox = lock(&link.mailbox);
        mailbox
            .death
            .protection
            .as_ref()
            .map(|value| mailbox.death.receipt_notice(value))
    };
    let confirmed = notice();
    assert!(
        confirmed
            .as_ref()
            .is_some_and(|text| text.contains("Player"))
    );
    outbox.death_occurrence_result(&reply(blow(drome)));
    if notice() != confirmed {
        accepted.push("595");
    }
    assert!(
        accepted.is_empty(),
        "native replies accepted UUIDv8: {accepted:?}"
    );
}

pub(super) fn receipt_id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}
