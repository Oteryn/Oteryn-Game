use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::inventory;
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::num::NonZeroU32;

type ItemRow = (NonZeroU32, u32, i16);

#[test]
fn client_e2e_c19b_first_join_projects_the_paladin_kit_and_refuses_a_failed_grant() -> TestResult {
    super::check_inventory(Some(super::ClientStarter::VocationKit))?;
    super::check_admission_with_client(
        super::AdmissionCase::RejectedGrant,
        stringify!(client_e2e_c19b_first_join_projects_the_paladin_kit_and_refuses_a_failed_grant),
        true,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    backpack: Vec<ItemRow>,
    equipment: Vec<ItemRow>,
) -> TestResult {
    support::play(owner, admitted, async move |client| {
        let view = inventory::initial(&client).ok_or("starter inventory")?;
        let actual_backpack: Vec<_> = inventory::rows(&view)
            .into_iter()
            .map(|item| (item.item_definition_ref, item.count.get(), 0))
            .collect();
        assert_eq!(actual_backpack, backpack);
        let mut actual_equipment = Vec::new();
        for item in view.equipment {
            let slot = match item.slot {
                EquipmentSlot::Head => 1,
                EquipmentSlot::Armor => 2,
                EquipmentSlot::Legs => 3,
                EquipmentSlot::Feet => 4,
                EquipmentSlot::RightHand => 5,
                EquipmentSlot::LeftHand => 6,
                EquipmentSlot::Necklace => 7,
                _ => return Err("unexpected starter slot".into()),
            };
            actual_equipment.push((item.item.item_definition_ref, item.item.count.get(), slot));
        }
        actual_equipment.sort_by_key(|row| row.2);
        assert_eq!(actual_equipment, equipment);
        Ok(())
    })
    .await
}
