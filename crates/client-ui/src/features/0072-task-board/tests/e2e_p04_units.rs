//! P04 unit checks of the replay verifiers, rendering and click guards.
use super::*;

#[test]
fn p04_unit_projection_checks_rendering_and_invalid_results() -> Result<(), Error> {
    verify_replay(fixture()?)?;
    let mut panel = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    full_request(&mut panel, FullIntent::StartWeekly(3)).ok_or("start request")?;
    apply_full_result(&mut panel, &fixture()?.refused);
    let refused = panel.weekly.clone().ok_or("weekly state")?;
    assert_invalid_results(&mut panel, &refused)
}

#[test]
fn p04_master_panels_reject_pending_and_corrupted_assignments() -> Result<(), Error> {
    let mut reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    reply.weekly.kills.push(task_board::full::KillTask {
        race: "oteryn:creature.demon".into(),
        required: 300,
        current: 0,
    });
    reply
        .weekly
        .deliveries
        .push(task_board::full::DeliveryTask {
            item: 813,
            required: 100,
            current: 0,
            delivered: false,
        });
    let committed = (
        vec![("oteryn:creature.demon".into(), 300, 0)],
        vec![(813, 100, 0, false)],
    );
    let mut panel = TaskBoardPanel {
        weekly: Some(reply.clone()),
        ..TaskBoardPanel::default()
    };
    verify_master_panel(&panel, &committed)?;
    panel.pending = true;
    assert!(verify_master_panel(&panel, &committed).is_err());
    panel.pending = false;
    for mutate in [
        (|reply: &mut Reply| reply.weekly.kills[0].required += 1) as fn(&mut Reply),
        |reply| reply.weekly.deliveries[0].item += 1,
        |reply| reply.weekly.deliveries[0].required += 1,
    ] {
        let mut corrupted = reply.clone();
        mutate(&mut corrupted);
        panel.weekly = Some(corrupted);
        assert!(verify_master_panel(&panel, &committed).is_err());
    }
    let mut available = committed.clone();
    available.1[0].2 = 1;
    reply.weekly.started = true;
    panel.weekly = Some(reply.clone());
    assert!(verify_master_panel(&panel, &available).is_err());
    assert!(verify_rendered_assignments(&panel_text(&panel), &available).is_err());
    reply.weekly.deliveries[0].current = 1;
    panel.weekly = Some(reply);
    verify_master_panel(&panel, &available)?;
    verify_rendered_assignments(&panel_text(&panel), &available)?;
    Ok(())
}

#[test]
fn p04_master_xp_rejects_identically_wrong_or_missing_rendering() -> Result<(), Error> {
    let expected = "Kill XP: 797603  Delivery XP: 797603  Pending points: 0  Pending soulseals: 0";
    verify_master_experience(expected)?;
    for wrong in [
        "".to_owned(),
        expected.replacen("797603", "797602", 1),
        expected.replace("797603", "797602"),
    ] {
        assert!(verify_master_experience(&wrong).is_err());
    }
    Ok(())
}

#[test]
fn p04_master_text_rejects_consistent_omission_and_misrendering() -> Result<(), Error> {
    let assignments = (
        vec![("oteryn:creature.demon".into(), 300, 0)],
        vec![(813, 100, 0, false)],
    );
    let expected = "Kill 1. demon: 0/300\nDelivery 1. 813: 0/100  delivered: false";
    verify_rendered_assignments(expected, &assignments)?;
    assert!(verify_rendered_assignments("Kill 1. demon: 0/300", &assignments).is_err());
    assert!(verify_rendered_assignments(&expected.replace("0/100", "0/99"), &assignments).is_err());
    Ok(())
}

#[test]
fn p04_mixed_refresh_rejects_the_preceding_stash_only_render() -> Result<(), Error> {
    let assignments = (vec![], vec![(813, 10, 12, false)]);
    let refreshed = "Delivery 1. 813: 12/10  delivered: false";
    verify_rendered_assignments(refreshed, &assignments)?;
    let stale = refreshed.replace("12/10", "2/10");
    assert!(verify_rendered_assignments(&stale, &assignments).is_err());
    Ok(())
}

#[test]
fn task_board_shop_labels_use_global_names() -> Result<(), Error> {
    for (offer, name) in shop_oracle()? {
        assert_eq!(
            shop_offer_choice(&offer, u64::from(offer.price)),
            format!(
                "{}. {name} — {} task points — Available",
                offer.index + 1,
                offer.price
            )
        );
    }
    Ok(())
}

#[test]
fn p04_shop_oracle_rejects_omitted_or_reordered_rendered_offers() -> Result<(), Error> {
    let mut panel = TaskBoardPanel {
        selected: true,
        ..TaskBoardPanel::default()
    };
    full_request(&mut panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(&mut panel, &fixture()?.query);
    let board = panel.weekly.as_ref().ok_or("query board")?;
    let rendered = panel_text(&panel);
    verify_rendered_shop(&rendered, board)?;
    let missing = rendered
        .lines()
        .filter(|line| !line.starts_with("Shop 24 — "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(verify_rendered_shop(&missing, board).is_err());
    assert!(verify_rendered_shop(&rendered.replace("Shop 2 —", "Shop 3 —"), board).is_err());
    Ok(())
}

#[test]
fn p04_envelope_parser_requires_exact_binding_and_shape() -> Result<(), Error> {
    let session = "01890f4c-3b2a-7c01-8d11-9a321b7c0004";
    // protocol-oteryn encode_command_result(1, 12, 7, Rejected, &[0, 255]).
    let wire: [u8; 16] = [8, 8, 16, 1, 24, 12, 34, 8, 8, 7, 16, 2, 42, 2, 0, 255];
    let mut envelope = serde_json::json!({
        "game_session_id": session,
        "wire": wire,
    });
    let bytes = serde_json::to_vec(&envelope)?;
    let parsed = parse_live_result(&bytes, session, 7, 12)?;
    assert_eq!(parsed.status, CommandStatus::Rejected);
    assert_eq!(parsed.payload, [0, 255]);
    assert!(parse_live_result(&bytes, session, 8, 12).is_err());
    assert!(parse_live_result(&bytes, session, 7, 11).is_err());
    assert!(parse_live_result(&bytes, "wrong session", 7, 12).is_err());
    envelope["extra"] = serde_json::Value::Null;
    assert!(parse_live_result(&serde_json::to_vec(&envelope)?, session, 7, 12).is_err());
    Ok(())
}

fn assert_invalid_results(panel: &mut TaskBoardPanel, refused: &Reply) -> Result<(), Error> {
    // Undecodable and rejected replies leave the confirmed board untouched.
    full_request(panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(panel, &result(CommandStatus::Accepted, &[0xff, 0x00]));
    assert_eq!(
        panel.feedback(),
        Some("The server returned an invalid Task Board reply")
    );
    assert_eq!(panel.weekly.as_ref(), Some(refused));
    full_request(panel, FullIntent::Refresh).ok_or("query request")?;
    apply_full_result(panel, &result(CommandStatus::Rejected, &[]));
    assert_eq!(
        panel.feedback(),
        Some("The server refused the Task Board action")
    );
    assert_eq!(panel.weekly.as_ref(), Some(refused));
    Ok(())
}

#[test]
fn p04_delivery_click_requires_confirmation_and_rejects_a_changed_assignment() -> Result<(), Error>
{
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let mut reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    reply.weekly.started = true;
    reply
        .weekly
        .deliveries
        .push(task_board::full::DeliveryTask {
            item: 813,
            required: 72,
            current: 102,
            delivered: false,
        });
    super::super::apply_weekly(&mut panel, reply);
    let display = WeeklyDeliveryConfirmation::open(&panel, 0).ok_or("confirmation must open")?;
    assert_eq!(
        display.prompt(None),
        "Do you really want to deliver 72x item 813?"
    );
    assert!(!panel.pending);
    assert_eq!(display.confirm(&panel), Some(FullIntent::Deliver(0)));
    let board = panel.weekly.as_mut().ok_or("board")?;
    board.weekly.deliveries[0].required = 73;
    assert!(display.confirm(&panel).is_none());
    Ok(())
}
#[test]
fn p04_master_start_click_requires_level_four_hundred() -> Result<(), Error> {
    let mut panel = TaskBoardPanel {
        open: true,
        selected: true,
        ..TaskBoardPanel::default()
    };
    let reply = task_board::full::decode_reply(&fixture()?.query.payload)
        .map_err(|error| format!("{error:?}"))?;
    super::super::apply_weekly(&mut panel, reply);
    assert!(weekly_start_click(&panel, Some(399), 3).is_none());
    assert!(weekly_start_click(&panel, None, 3).is_none());
    assert_eq!(
        weekly_start_click(&panel, Some(400), 3),
        Some(FullIntent::StartWeekly(3))
    );
    assert_eq!(
        weekly_start_click(&panel, Some(8), 0),
        Some(FullIntent::StartWeekly(0))
    );
    assert!(weekly_start_click(&panel, Some(400), 4).is_none());
    Ok(())
}
