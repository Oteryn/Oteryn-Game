use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::weapon_proficiency::{
    Intent, WeaponProficiencyPanel, apply_result, panel_text, request, tick,
};

#[test]
fn orb_rank_reply_refreshes_and_displays_the_servers_rank() -> Result<(), Box<dyn std::error::Error>>
{
    let mut panel = WeaponProficiencyPanel {
        selected: true,
        state_selected: true,
        weapon: 258,
        slot: 1,
        revision: 9,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::OrbRank).ok_or("missing OrbRank command")?;
    assert_eq!((command.capability, command.kind), (195, 392));
    assert_eq!(command.payload, [0, 0, 1, 2, 1, 0, 0, 0, 0, 0, 0, 0, 9]);

    // Wire reply for level 0, pool entry 2, and rank 10 without a pending offer.
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![0, 0, 2, 10, 255, 255, 255],
        },
    ));
    assert!(
        panel
            .result
            .as_deref()
            .is_some_and(|text| text.contains("rank: 10"))
    );
    assert_eq!(panel.revision, 0);

    let refresh = tick(&mut panel, std::time::Instant::now()).ok_or("missing shaping refresh")?;
    assert_eq!((refresh.capability, refresh.kind), (448, 732));
    assert_eq!(refresh.payload, [0, 0, 1, 2]);

    // Shaping observation at revision 10 with a single rank-10 slot and zero orbs.
    let mut payload = vec![0, 0, 1, 2, 0, 0, 0, 0, 0, 0, 0, 10, 1, 0, 10, 0];
    payload.extend_from_slice(b"\0\x09Attack +5\0\x09Attack +5\0\x09Attack +5");
    payload.push(0); // Empty second slot.
    payload.extend([0; 60]); // Fifteen four-byte amounts.
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 2,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload,
        },
    ));
    let state = panel
        .shaping
        .as_ref()
        .ok_or("missing shaping observation")?;
    assert_eq!((panel.revision, state.orbs), (10, 0));
    assert_eq!(state.slots[0].as_ref().map(|slot| slot.rank), Some(10));
    assert!(panel_text(&panel).contains("Slot 1: rank 10"));
    assert!(!panel.pending);
    Ok(())
}
