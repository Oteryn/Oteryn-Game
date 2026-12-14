use oteryn_client::play::{Outbox, play_channel};
use oteryn_protocol_oteryn::{
    container_tree::decode_container_views,
    item_view::{EquipmentSlot, decode_character_inventory_with_equip_drop},
};
use oteryn_session::{AppliedDelta, SessionEvent};

type TestResult = Result<(), Box<dyn std::error::Error>>;

// Domain 9 whole-view payloads under equipment capability 12.
const TWO_OCCUPIED_HANDS: &[u8] =
    b"\x0a\x06\x08\x01\x10\x01\x18\x01\x12\x06\x08\x04\x10\x04\x18\x01\x1a\x0a\x08\x04\x12\x06\x08\x02\x10\x02\x18\x01\x1a\x0a\x08\x05\x12\x06\x08\x03\x10\x03\x18\x01";
const TWO_HANDED_EQUIPPED: &[u8] =
    b"\x0a\x06\x08\x01\x10\x01\x18\x01\x12\x06\x08\x02\x10\x02\x18\x01\x12\x06\x08\x03\x10\x03\x18\x01\x1a\x0a\x08\x04\x12\x06\x08\x04\x10\x04\x18\x01";

// Domain 14 whole-view payloads. Quiver handle 5, stack handle 6.
const QUIVER_BEFORE_MERGE: &[u8] = b"\x0a\x0c\x10\x05\x20\x06\x2a\x06\x08\x06\x10\x07\x18\x5a";
const QUIVER_AFTER_MERGE: &[u8] = b"\x0a\x0c\x10\x05\x20\x06\x2a\x06\x08\x06\x10\x07\x18\x64";

fn inventory_delta(outbox: &Outbox, revision: u64, payload: &[u8]) -> TestResult {
    outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
        server_sequence: revision,
        base_revision: revision - 1,
        new_revision: revision,
        value: decode_character_inventory_with_equip_drop(payload, true)
            .map_err(|error| format!("{error:?}"))?,
    })]);
    Ok(())
}

#[test]
fn hotkey_two_hand_wire_delta_clears_displaced_equipment() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    inventory_delta(&outbox, 1, TWO_OCCUPIED_HANDS)?;
    let occupied = link
        .inventory_panel()
        .inventory
        .ok_or("initial equipment")?;
    assert_eq!(occupied.equipment.len(), 2);
    assert_eq!(occupied.equipment[0].slot, EquipmentSlot::RightHand);
    assert_eq!(occupied.equipment[1].slot, EquipmentSlot::LeftHand);

    inventory_delta(&outbox, 2, TWO_HANDED_EQUIPPED)?;
    let equipped = link
        .inventory_panel()
        .inventory
        .ok_or("updated equipment")?;
    assert_eq!(equipped.equipment.len(), 1);
    assert_eq!(equipped.equipment[0].slot, EquipmentSlot::RightHand);
    assert_eq!(equipped.equipment[0].item.handle.get(), 4);
    let displaced: Vec<_> = equipped
        .entries
        .iter()
        .map(|item| item.handle.get())
        .collect();
    assert_eq!(displaced, [2, 3]);

    Ok(())
}

#[test]
fn hotkey_ammunition_wire_delta_updates_visible_quiver_count() -> TestResult {
    let (link, _commands, outbox) = play_channel();
    for (sequence, payload, count) in [(1, QUIVER_BEFORE_MERGE, 90), (2, QUIVER_AFTER_MERGE, 100)] {
        outbox.push(vec![SessionEvent::ContainerViews(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: decode_container_views(payload).map_err(|error| format!("{error:?}"))?,
        })]);
        let panel = link.container_panel();
        assert_eq!(
            panel
                .current()
                .ok_or("visible quiver")?
                .container_handle
                .get(),
            5
        );
        assert_eq!(panel.rows().len(), 1);
        assert_eq!(panel.rows()[0].handle.get(), 6);
        assert_eq!(panel.rows()[0].count.get(), count);
    }
    Ok(())
}
