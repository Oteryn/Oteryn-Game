use super::*;
use oteryn_session::death_protection::{
    COMMAND_TYPE_DEATH_PROTECTION_QUERY, COMMAND_TYPE_DEATH_REPORT_QUERY, DeathItemLoss,
    DeathOutcome, DeathReport, DeathReportReply, DeathSkillLoss, DeathType,
};

const BLESSING: &str = "Twist Of Fate";
const REFUSAL: &str = "The server refused the death protection query.";

fn refresh(outbox: &crate::play::Outbox) {
    outbox.push(vec![SessionEvent::ActorVitals(AppliedDelta {
        server_sequence: 3,
        base_revision: 2,
        new_revision: 3,
        value: ActorVitals {
            health: 149,
            max_health: 150,
            ..Default::default()
        },
    })]);
}

fn protection(id: u8) -> DeathProtection {
    DeathProtection {
        occurrence: receipt_id(id),
        consumed: vec!["oteryn:blessing.twist_of_fate".into()],
    }
}

fn report(id: u8) -> DeathReportReply {
    DeathReportReply(Some(DeathReport {
        protection: protection(id),
        death_type: DeathType::Pve,
        experience_lost: 42,
    }))
}

fn assert_query(command: Result<PlayCommand, tokio::sync::mpsc::error::TryRecvError>, kind: u32) {
    assert!(matches!(command, Ok(PlayCommand::Feature(command)) if command.kind == kind));
}

#[test]
fn admission_664_refusal_cannot_make_an_old_receipt_current() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_PROTECTION_QUERY,
    );
    outbox.death_protection_result(&result(CommandStatus::Rejected, vec![]));

    push_respawn(&outbox, Some(receipt_id(2)));
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_REPORT_QUERY,
    );
    outbox.death_report_result(&result(
        CommandStatus::Accepted,
        report(1).encode().ok_or("report A")?,
    ));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.acknowledge_death(&link));
    let hud = view.hud_status();
    assert!(
        !hud.contains(BLESSING) && !hud.contains("Experience lost"),
        "{hud}"
    );
    Ok(())
}

#[test]
fn tibiadrome_defeat_has_no_receipt_or_report_wait() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, true, true);
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_PROTECTION_QUERY,
    );
    outbox.death_protection_result(&result(CommandStatus::Rejected, vec![]));

    let mut drome = receipt_id(2);
    drome[6] = 0x80;
    push_respawn(&outbox, Some(drome));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("defeat notice")?;
    assert!(
        notice.contains("Tibiadrome") && !notice.contains("Waiting for the server"),
        "{notice}"
    );
    assert!(outbox.death_command(&mut commands).is_err());
    assert!(view.acknowledge_death(&link));
    let hud = view.hud_status();
    assert!(
        !hud.contains(BLESSING) && !hud.contains("Experience lost"),
        "{hud}"
    );
    Ok(())
}

#[test]
fn accepted_retry_after_continue_shows_item_and_skill_losses_in_hud() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, true);
    push_respawn(&outbox, Some(receipt_id(2)));
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_REPORT_QUERY,
    );
    outbox.death_report_result(&result(CommandStatus::Rejected, vec![]));
    refresh(&outbox);
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_REPORT_QUERY,
    );
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.acknowledge_death(&link));

    let outcome = DeathOutcome {
        skills: vec![DeathSkillLoss {
            family: 0,
            levels_lost: 1,
            progress_bps_lost: Some(125),
        }],
        items: vec![DeathItemLoss {
            instance: [3; 16],
            item_type: "oteryn:item.tibia.i3031".into(),
            count: 4,
            backpack: false,
        }],
    };
    let mut reply = vec![2, 1, 50];
    reply.extend(report(2).encode_with_outcome(&outcome).ok_or("report B")?);
    outbox.death_report_result(&result(CommandStatus::Accepted, reply));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.death_modal_notice().is_none());
    let hud = view.hud_status();
    assert!(hud.contains("Experience lost: 42"), "{hud}");
    assert!(hud.contains("4 × oteryn:item.tibia.i3031"), "{hud}");
    assert!(hud.contains("Blessings held at death."), "{hud}");
    assert!(hud.contains("Unfair fight reduction: 50%"), "{hud}");
    assert!(
        hud.contains("Magic · Levels lost 1 · Progress lost 1.25%"),
        "{hud}"
    );
    Ok(())
}

#[test]
fn background_664_refusal_and_accepted_report_both_render() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    push_respawn(&outbox, Some(receipt_id(2)));
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_REPORT_QUERY,
    );
    outbox.death_report_result(&result(
        CommandStatus::Accepted,
        report(2).encode().ok_or("report B")?,
    ));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    assert!(view.acknowledge_death(&link));

    refresh(&outbox);
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_PROTECTION_QUERY,
    );
    outbox.death_protection_result(&result(CommandStatus::Rejected, vec![]));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let hud = view.hud_status();
    assert!(
        hud.contains(BLESSING) && hud.contains("Experience lost: 42"),
        "{hud}"
    );
    assert!(hud.contains(REFUSAL), "{hud}");
    Ok(())
}

#[test]
fn mismatched_occurrence_is_hidden_in_modal_and_hud() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_PROTECTION_QUERY,
    );
    outbox.death_protection_result(&result(CommandStatus::Accepted, vec![0]));

    push_respawn(&outbox, Some(receipt_id(2)));
    assert_query(
        outbox.death_command(&mut commands),
        COMMAND_TYPE_DEATH_PROTECTION_QUERY,
    );
    let reply = DeathProtectionReply(Some(protection(3)))
        .encode()
        .ok_or("receipt C")?;
    outbox.death_protection_result(&result(CommandStatus::Accepted, reply));
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("death notice")?;
    assert!(!notice.contains(BLESSING), "{notice}");
    assert!(view.acknowledge_death(&link));
    assert!(!view.hud_status().contains(BLESSING));
    Ok(())
}

#[test]
fn legacy_death_without_742_shows_neutral_outcome() -> Result<(), String> {
    let (link, mut commands, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(1, 1), 0, &[]).map_err(|e| e.to_string())?;
    outbox.death_protection_initialize(true);
    outbox.death_report_extensions(true, false, false);
    push_respawn(&outbox, None);
    if let Ok(command) = outbox.death_command(&mut commands) {
        assert_query(Ok(command), COMMAND_TYPE_DEATH_REPORT_QUERY);
        outbox.death_report_result(&result(
            CommandStatus::Accepted,
            report(1).encode().ok_or("unproven report")?,
        ));
    }
    view.tick(&link).map_err(|e| format!("{e:?}"))?;
    let notice = view.death_modal_notice().ok_or("death notice")?;
    assert!(notice.contains("Press Enter"), "{notice}");
    assert!(
        !notice.contains(BLESSING) && !notice.contains("Experience lost"),
        "{notice}"
    );
    assert!(view.acknowledge_death(&link));
    assert!(!view.hud_status().contains(BLESSING));
    Ok(())
}
