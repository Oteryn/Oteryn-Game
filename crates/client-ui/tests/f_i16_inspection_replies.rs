use std::num::NonZeroU64;

use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
use oteryn_client_ui::inspection::{Panel, Request, apply_result, panel_text, request};

fn receive(panel: &mut Panel, command_id: u64, payload: &[u8]) {
    apply_result(
        panel,
        &ServerMechanicResponse {
            command_id,
            server_sequence: command_id,
            status: CommandStatus::Accepted,
            payload: payload.to_vec(),
        },
    );
}

#[test]
fn exact_instance_reply_displays_weight_and_imbuements_in_wire_order() -> Result<(), &'static str> {
    // Fixed inspection reply bytes. The test is independent of the reply encoder.
    const DETAILS: &[u8] = b"\x08\x01\x12f\x08\x00\x10*\x18\x01 \x02*\x05Blade\x32\x12\x0a\x06Weight\x12\x08\x33\x35.\x30\x30 oz\x32A\x0a\x10Imbuement Slot \x31\x12-Powerful Strike, lasts \x32\x30:\x30\x30h while fighting.";
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    request(
        &mut panel,
        Request::Item(NonZeroU64::new(9).ok_or("item handle")?),
    )
    .ok_or("item request")?;
    receive(&mut panel, 1, DETAILS);
    assert!(!panel.pending);
    assert_eq!(
        panel_text(&panel),
        concat!(
            "Inspection\r\nInspection received\r\nSlot 0: Blade ×1 (tier 2)",
            "\r\n  Weight: 35.00 oz",
            "\r\n  Imbuement Slot 1: Powerful Strike, lasts 20:00h while fighting.",
            "\r\nPermission requests: 0"
        )
    );
    Ok(())
}

#[test]
fn permission_ack_revoke_removes_the_confirmed_grant() -> Result<(), &'static str> {
    const PERMISSION_UPDATED: &[u8] = b"\x08\x08";
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    let target = Some(oteryn_client_runtime::combat::EntityRef {
        identity: [5; 16],
        generation: 1,
    });
    request(&mut panel, Request::Permission { action: 2, target }).ok_or("grant request")?;
    receive(&mut panel, 1, PERMISSION_UPDATED);
    let target_entity = target.ok_or("grant target")?;
    assert!(panel.confirmed_grants.contains(&target_entity));

    assert!(!panel.wheel_grants.contains(&target_entity));
    for (id, action, shared) in [(2, 7, true), (3, 8, false), (4, 7, true)] {
        request(&mut panel, Request::Permission { action, target }).ok_or("wheel permission")?;
        assert_ne!(panel.wheel_grants.contains(&target_entity), shared);
        receive(&mut panel, id, PERMISSION_UPDATED);
        assert_eq!(panel.wheel_grants.contains(&target_entity), shared);
        assert!(panel.confirmed_grants.contains(&target_entity));
    }
    request(&mut panel, Request::Permission { action: 3, target }).ok_or("revoke request")?;
    receive(&mut panel, 5, PERMISSION_UPDATED);
    assert!(!panel.wheel_grants.contains(&target_entity));
    assert!(!panel.pending);
    assert!(!panel.confirmed_grants.contains(&target_entity));
    assert_eq!(panel.feedback, "Permission updated");
    Ok(())
}
