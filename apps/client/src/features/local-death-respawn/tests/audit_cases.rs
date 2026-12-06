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
