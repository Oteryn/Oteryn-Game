use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::weapon_proficiency::{Intent, WeaponProficiencyPanel, apply_result, request};

#[test]
fn stale_revision_preserves_the_shaping_draft_and_no_offer_clears_it()
-> Result<(), Box<dyn std::error::Error>> {
    let mut observed = Vec::new();
    // Recorded StaleRevision and NoOffer modification payloads.
    for refusal in [5, 15] {
        let mut panel = WeaponProficiencyPanel {
            selected: true,
            state_selected: true,
            weapon: 258,
            slot: 1,
            revision: 9,
            shaping_choice: 2,
            ..Default::default()
        };
        let command =
            request(&mut panel, Intent::ReshapeChoose).ok_or("missing reshape request")?;
        assert_eq!((command.kind, command.payload[5]), (394, 2));
        assert!(apply_result(
            &mut panel,
            &GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: vec![refusal],
            },
        ));
        assert!(!panel.pending);
        assert!(panel.state_refresh_needed);
        assert_eq!(panel.revision, 0);
        observed.push(panel.shaping_choice);
    }
    assert_eq!(observed, [2, 0]);
    Ok(())
}
