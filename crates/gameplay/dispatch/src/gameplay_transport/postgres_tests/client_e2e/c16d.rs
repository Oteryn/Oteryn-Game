use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    item_use::use_with_payload,
    world_interaction::{Target, world_object::UseDisposition},
};
use oteryn_session::{ActorPosition, CommandStatus};

#[test]
fn client_e2e_c16d_disintegrate_spends_a_rune_only_on_the_reachable_stack() -> TestResult {
    let name = stringify!(client_e2e_c16d_disintegrate_spends_a_rune_only_on_the_reachable_stack);
    super::run_case_with_client(3197, super::Delivery::Acknowledged, name, true)?;
    super::run_case_with_client(3197, super::Delivery::Obstructed, name, true)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    target: ActorPosition,
    blocked: bool,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let entry =
            |client: &oteryn_session::Session<_>| client.inventory()?.entries.first().copied();
        let rune = entry(&client).ok_or("Disintegrate rune stack")?;
        assert_eq!(rune.count.get(), 3);
        let payload = use_with_payload(rune.handle, &Target::Position(target))?;
        let result = client.world_context_use(&payload).await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        let receipt = client.decode_use_receipt(&result.payload)?;
        if blocked {
            assert_eq!(receipt.disposition, UseDisposition::TargetIllegal);
            assert_eq!(entry(&client), Some(rune));
        } else {
            assert_eq!(receipt.disposition, UseDisposition::Committed);
            support::wait_for(&mut client, |client| {
                entry(client).is_some_and(|item| item.count.get() == 2)
            })
            .await?;
        }
        Ok(())
    })
    .await
}
