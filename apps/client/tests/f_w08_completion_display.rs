use oteryn_client_ui::animus_mastery::{AnimusPanel, Intent, panel_text, request};
use oteryn_protocol_oteryn::{
    CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
};

#[test]
fn f_w08_recorded_completion_displays_the_new_mastery_and_exact_xp_bonus()
-> Result<(), Box<dyn std::error::Error>> {
    // Exported by f_w08_four_instance_owned_waves_publish_mastery_to_the_survivor.
    let Some(path) = std::env::var_os("W08_COMPLETION_RESPONSE_CAPTURE") else {
        eprintln!("W08_CAPTURE_NOT_RUN W08_COMPLETION_RESPONSE_CAPTURE is unset");
        return Ok(());
    };
    let frame = std::fs::read(path)?;
    let envelope = decode_wire_envelope(&frame)?;
    assert_eq!(envelope.message_type(), MessageType::CommandResult);
    let result = decode_command_result(envelope.payload())?;
    assert_eq!(result.status, CommandStatus::Accepted);

    let mut panel = AnimusPanel {
        selected: true,
        xp_selected: true,
        ..AnimusPanel::default()
    };
    assert_eq!(
        request(&mut panel, Intent::Refresh),
        Some(vec![0, 0, 0, 50])
    );
    assert!(panel.finish(true, result.payload));
    assert_eq!(panel.keys, ["oteryn:creature.rat"]);
    assert_eq!(panel.xp_bonus_basis_points, Some(200));
    let text = panel_text(&panel);
    assert!(text.contains("Completed species: 1"));
    assert!(text.contains("\r\nrat\r\n"));
    assert!(text.contains("+2.00% XP for each mastered species"));
    Ok(())
}
