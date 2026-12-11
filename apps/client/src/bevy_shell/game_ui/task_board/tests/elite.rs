use super::*;

#[test]
fn taskboard_elite_control_sends_negotiated_commands_only_before_selection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;

    let mut offered = panel();
    offered.weekly_results_selected = true;
    offered.weekly.as_mut().ok_or("board")?.bounty.selected = 0;
    let has_toggle = |panel: &TaskBoardPanel| {
        entries(panel, Tab::Bounty, false)
            .iter()
            .any(|row| matches!(row.action, Some(Kind::Elite(_))))
    };
    let mut unopened = offered.clone();
    let bounty = &mut unopened.weekly.as_mut().ok_or("board")?.bounty;
    bounty.state = 0;
    bounty.offers.clear();
    assert!(has_toggle(&unopened));

    let mut blocked = offered.clone();
    blocked.pending = true;
    assert!(!has_toggle(&blocked));
    blocked.pending = false;
    blocked.weekly_results_selected = false;
    assert!(!has_toggle(&blocked));
    blocked.weekly_results_selected = true;
    for (state, selection) in [(1, 1), (2, 0), (3, 0)] {
        let bounty = &mut blocked.weekly.as_mut().ok_or("board")?.bounty;
        bounty.state = state;
        bounty.selected = selection;
        assert!(!has_toggle(&blocked));
    }

    let (mut app, mut commands, outbox) = extra_fixture(offered.clone())?;
    for enabled in [true, false] {
        let bounty = &mut offered.weekly.as_mut().ok_or("board")?.bounty;
        // Pre-Winter boards could save a preference different from the rolled offers.
        bounty.elite = enabled;
        for offer in &mut bounty.offers {
            offer.elite = !enabled;
        }
        outbox.bevy_task_board_fixture(offered.clone());
        app.update();
        extra_click(
            &mut app,
            |kind| matches!(kind, Kind::Elite(value) if *value == enabled),
        )?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("Elite bounty command".into());
        };
        assert_eq!(command.capability, CAPABILITY_WEEKLY_RESULTS_V1);
        assert_eq!(command.kind, COMMAND_ELITE_BOUNTY);
        let request = decode_request(&command.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            (request.action, request.selection),
            (19, u16::from(enabled))
        );
        assert!(request.race.is_empty());
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn taskboard_elite_rows_identify_mixed_offers_and_the_selected_flag() -> Result<(), &'static str> {
    let mut value = panel();
    value.weekly_results_selected = true;
    let bounty = &mut value.weekly.as_mut().ok_or("board")?.bounty;
    bounty.selected = 0;
    bounty.offers[0].elite = true;
    let rows = entries(&value, Tab::Bounty, false);
    assert!(
        rows.iter()
            .any(|row| matches!(row.action, Some(Kind::Elite(true)))
                && row.text == "Mixed offers — enable Elite for all")
    );
    assert!(
        rows.iter()
            .any(|row| row.text.starts_with("monster0:") && row.text.ends_with(" | Elite"))
    );
    assert!(
        !rows
            .iter()
            .any(|row| row.text.starts_with("monster1:") && row.text.ends_with(" | Elite"))
    );

    let bounty = &mut value.weekly.as_mut().ok_or("board")?.bounty;
    bounty.state = 2;
    bounty.selected = 2;
    bounty.elite = true;
    bounty.active = Some(bounty.offers[1].clone());
    let rows = entries(&value, Tab::Bounty, false);
    assert!(
        rows.iter()
            .any(|row| row.text == "Elite: Off" && row.action.is_none())
    );
    Ok(())
}
