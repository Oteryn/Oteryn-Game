use super::super::{TestResult, client_e2e_runtime as support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    item_use::use_with_payload,
    world_interaction::{Target, world_object::UseDisposition},
};
use oteryn_session::{ActorPosition, CommandStatus};

#[path = "combat_wait.rs"]
mod combat_wait;

#[test]
fn client_e2e_c16d_disintegrate_spends_a_rune_only_on_the_reachable_stack() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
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
    support::play_selected(owner, admitted, async move |mut client| {
        let entry =
            |client: &oteryn_session::Session<_>| client.inventory()?.entries.first().copied();
        let rune = entry(&client).ok_or("Disintegrate rune stack")?;
        assert_eq!(rune.count.get(), 3);
        if blocked {
            // A different floor is illegal before the same-floor range check runs.
            let off_floor = ActorPosition { floor: target.floor + 1, ..target };
            let payload = use_with_payload(rune.handle, &Target::Position(off_floor))?;
            let result = client.world_context_use(&payload).await?;
            assert_eq!(result.status, CommandStatus::Accepted);
            assert_eq!(
                client.decode_use_receipt(&result.payload)?.disposition,
                UseDisposition::TargetIllegal
            );
            assert_eq!(entry(&client), Some(rune));
        }
        let payload = use_with_payload(rune.handle, &Target::Position(target))?;
        let result = client.world_context_use(&payload).await?;
        assert_eq!(result.status, CommandStatus::Accepted);
        let receipt = client.decode_use_receipt(&result.payload)?;
        if blocked {
            assert_eq!(receipt.disposition, UseDisposition::TooFar);
            assert_eq!(entry(&client), Some(rune));
        } else {
            assert_eq!(receipt.disposition, UseDisposition::Committed);
            combat_wait::for_client_state(&mut client, "Disintegrate rune debit", |client| {
                entry(client).is_some_and(|item| item.count.get() == 2)
            })
            .await?;
        }
        Ok(())
    })
    .await
}
