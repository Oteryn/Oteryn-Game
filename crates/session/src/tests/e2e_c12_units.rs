//! C12 capture provenance and envelope-shape unit checks.

use super::*;

#[test]
fn c12_capture_provenance_refuses_stale_or_mismatched_fields() -> Result<(), BoxError> {
    let run = Path::new("/current-run");
    let session = "01a218116e5d7a078802f8f24863df69";
    let prior = "01a218115a6578e2a6913d169380b741";
    let target = "00000000000000000000000000000009";
    let current = format!(
        "/current-run\n{session} {prior} 8 4 5 6 42 {target} 1 27000 120 305 305 70 210 100 0 0 50 45 50 false 3 26013 41 22 20000 2 28000 6 30000 9 1234 32295 32334 8\n"
    );
    let witness = read_witness(run, &current)?;
    assert_eq!(witness.command, 8);
    assert_eq!(witness.delta_sequence, 5);
    assert_eq!(witness.traveled.len(), 4);
    for invalid in [
        current.replace("/current-run", "/previous-run"),
        current.replace(prior, session),
        current.replace(" 8 4 5 6 ", " 8 5 4 6 "),
        current.replace(" 305 305 70 210 ", " 305 305 120 210 "),
        current.replace(" 50 45 50 false ", " 45 45 45 false "),
        current.replace(" 50 45 50 false ", " 48 45 48 false "),
        current.replace(" 50 45 50 false ", " 45 45 50 false "),
        current.replace(" 50 45 50 false ", " 50 45 50 true "),
        current.replace(" 1234 32295 ", " 1934 32295 "),
    ] {
        assert!(read_witness(run, &invalid).is_err());
    }
    Ok(())
}

#[test]
fn c12_capture_requires_exact_envelope_keys() -> Result<(), BoxError> {
    let json = r#"{"command_id":7,"game_session_id":"01a21811-6e5d-7a07-8802-f8f24863df69","payload":[0,255],"server_sequence":9,"status":1}"#;
    let captured: frame_capture::Envelope = serde_json::from_str(json)?;
    assert_eq!(
        serde_json::to_value(&captured)?,
        serde_json::from_str::<serde_json::Value>(json)?
    );
    for invalid in [
        json.replace(r#","status":1"#, ""),
        json.replace(r#""status":1"#, r#""status":1,"status":1"#),
        json.replace(r#""status":1"#, r#""status":1,"extra":0"#),
    ] {
        assert!(serde_json::from_str::<frame_capture::Envelope>(&invalid).is_err());
    }
    Ok(())
}
