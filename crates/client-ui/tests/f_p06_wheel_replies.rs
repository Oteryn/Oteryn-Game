use oteryn_client_ui::wheel_allocation::{
    CommandStatus, Intent, WheelPanel, WheelResponse, apply_result, atelier, panel_text, request,
    wheel,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const QUERY: [u8; 76] = [
    8, 0, 16, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24,
    0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0,
    24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0,
];
// Save reply payloads captured in the P06 dispatch PostgreSQL scenarios.
const REFUSAL: [u8; 76] = [
    8, 1, 16, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24,
    0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0,
    24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0,
];
const ALLOCATION: [u8; 76] = [
    8, 0, 16, 1, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24,
    0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 25, 24, 0, 24, 0, 24, 0, 24, 0,
    24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0, 24, 0,
];

fn replay(panel: &mut WheelPanel, receipt: &[u8], current: &[u8]) -> TestResult {
    let atelier = atelier::encode_reply(&atelier::AtelierReply {
        refused: false,
        revision: 4,
        gems: Vec::new(),
        grades: Vec::new(),
        quality_quotes: Vec::new(),
        grade_quotes: Vec::new(),
    })
    .map_err(|error| format!("Atelier fixture: {error:?}"))?;
    assert!(apply_result(
        panel,
        &WheelResponse {
            kind: wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            status: CommandStatus::Accepted,
            payload: receipt.to_vec(),
            wheel: Some(current.to_vec()),
            atelier: Some(Ok(atelier)),
            gift_activation: None,
            resources: None,
        }
    ));
    Ok(())
}

fn occurrence(byte: u8) -> [u8; 16] {
    let mut id = [byte; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

#[test]
fn wheel_refusal_and_allocation_replies_retain_preset_and_show_committed_revision() -> TestResult {
    let mut panel = WheelPanel {
        selected: true,
        ..WheelPanel::default()
    };
    request(&mut panel, Intent::Refresh, occurrence(1)).ok_or("refresh command")?;
    replay(&mut panel, &QUERY, &QUERY)?;
    assert!(panel.set_points(20, 25));
    let hunting = panel.named_build_code();
    panel.preset_book.insert("Hunting", &hunting)?;

    request(&mut panel, Intent::Save, occurrence(2)).ok_or("first save command")?;
    replay(&mut panel, &REFUSAL, &QUERY)?;
    assert_eq!(
        panel.confirmed_wheel.as_ref().map(|wheel| wheel.revision),
        Some(0)
    );
    assert_eq!(panel.points, [0; 36]);
    assert_eq!(
        panel.preset_book.named_code("Hunting").as_deref(),
        Some(hunting.as_str())
    );
    assert!(panel_text(&panel).contains("The server refused the change"));

    let saved = panel
        .preset_book
        .named_code("Hunting")
        .ok_or("retained Hunting preset")?;
    panel.load_named_build(&saved)?;
    let save = request(&mut panel, Intent::Save, occurrence(3)).ok_or("second save command")?;
    let attempted = wheel::decode_wheel_request(&save.payload)
        .map_err(|error| format!("Save command: {error:?}"))?;
    assert_eq!((attempted.expected_revision, attempted.points[20]), (0, 25));
    replay(&mut panel, &ALLOCATION, &ALLOCATION)?;
    let committed = panel
        .confirmed_wheel
        .as_ref()
        .ok_or("confirmed allocation")?;
    assert_eq!(committed.revision, 1);
    assert_eq!(committed.points, attempted.points);
    assert_eq!(panel.points, attempted.points);
    assert_eq!(
        panel.preset_book.named_code("Hunting").as_deref(),
        Some(hunting.as_str())
    );
    assert!(panel_text(&panel).contains("Allocated points: 25. Edited points: 25."));
    Ok(())
}
