use super::*;
use oteryn_client_runtime::cui3::item_forge::Request;
fn conversion(operation: Operation, seed: u8) -> Request {
    let mut occurrence = [seed; 16];
    occurrence[6] = 0x70;
    occurrence[8] = 0x80;
    Request {
        operation,
        occurrence,
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    }
}
fn send(p: &mut ItemForgePanel, request: Request) -> Result<bool, &'static str> {
    let bytes = request.encode().ok_or("wire")?.to_vec();
    Ok(crate::item_forge::request(p, crate::item_forge::command(bytes)).is_some())
}
mod conversion_tests {
    use super::*;
    #[test]
    fn a_conversion_is_sent_once_and_a_new_scope_starts_no_second_one() -> Result<(), &'static str>
    {
        let mut p = ItemForgePanel {
            selected: true,
            ..Default::default()
        };
        let first = conversion(Operation::DustToSlivers, 1);
        assert!(send(&mut p, first)?);
        assert!(!send(&mut p, first)?);
        assert!(!send(&mut p, conversion(Operation::DustLimit, 2))?);
        p.scope_changed();
        assert_eq!(p.retry, Some(first));
        assert!(!p.editing());
        assert!(!send(&mut p, conversion(Operation::DustLimit, 2))?);
        assert!(p.resource_dialog.content.is_none());
        Ok(())
    }
}
mod publication_tests {
    use super::*;
    #[test]
    fn forge_resource_receipt_survives_inventory_refresh_but_not_scope_end()
    -> Result<(), &'static str> {
        let mut p = ItemForgePanel {
            selected: true,
            ..Default::default()
        };
        let receipt = reply::Reply::CurrentDust {
            dust: 40,
            limit: 100,
        };
        p.resource_dialog.result(receipt.clone());
        let serial = p.resource_dialog.serial;
        p.observe(vec![oteryn_client_runtime::depot::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::MIN,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        }]);
        assert_eq!(p.resource_dialog.serial, serial);
        assert_eq!(p.resource_dialog.content, Some(Content::Result(receipt)));
        p.scope_changed();
        assert!(p.resource_dialog.content.is_none());
        Ok(())
    }
    #[test]
    fn only_an_applied_attempt_counts_as_forged_and_closes_by_its_own_serial() {
        let mut p = ItemForgePanel {
            selected: true,
            ..Default::default()
        };
        for applied in [false, true] {
            crate::item_forge::exaltation::show_result(
                &mut p,
                conversion(Operation::Fusion, 1),
                reply::Receipt {
                    operation: Operation::Fusion,
                    succeeded: false,
                    applied,
                    reason: None,
                    bonus: 0,
                    resources: None,
                },
            );
            assert_eq!(p.forged(), applied);
            let serial = p.resource_dialog.serial;
            p.resource_dialog.dismiss(serial - 1);
            assert!(p.resource_dialog.content.is_some());
            p.resource_dialog.dismiss(serial);
            assert!(!p.forged() && p.resource_dialog.content.is_none());
        }
    }
    #[test]
    fn forge_resource_unknown_reply_retains_original_attempt_without_new_charge()
    -> Result<(), &'static str> {
        let mut p = ItemForgePanel {
            selected: true,
            ..Default::default()
        };
        let attempt = conversion(Operation::DustToSlivers, 1);
        assert!(send(&mut p, attempt)?);
        crate::item_forge::apply_result(
            &mut p,
            &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_client_runtime::server_mechanic::CommandStatus::Accepted,
                payload: vec![0],
            },
        );
        assert_eq!(p.retry, Some(attempt));
        assert!(!p.pending && !p.editing());
        assert!(matches!(
            p.resource_dialog.content,
            Some(Content::Message(_))
        ));
        assert!(!send(&mut p, conversion(Operation::DustToSlivers, 2))?);
        Ok(())
    }
}
