use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::inventory;
use std::num::NonZeroU32;

#[test]
fn client_e2e_c19a_first_join_shows_one_backpack_and_failed_grant_blocks_entry() -> TestResult {
    super::check_inventory(Some(super::ClientStarter::Backpack))?;
    super::check_admission_with_client(
        super::AdmissionCase::RejectedGrant,
        stringify!(client_e2e_c19a_first_join_shows_one_backpack_and_failed_grant_blocks_entry),
        true,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    backpack: NonZeroU32,
) -> TestResult {
    support::play(owner, admitted, async move |client| {
        let view = inventory::initial(&client).ok_or("initial inventory")?;
        let slot = view.main_backpack.ok_or("main backpack slot")?;
        assert_eq!(slot.item_definition_ref, backpack);
        assert_eq!(slot.count.get(), 1);
        assert_eq!(
            inventory::rows(&view)
                .iter()
                .filter(|item| item.item_definition_ref == backpack)
                .count(),
            1
        );
        Ok(())
    })
    .await
}
