use super::super::fixture::{Harness, debug};
use super::TestResult;
use super::support::{
    self, Case, Client, carried_handle, count, count_for_item, item_ref, play_selected, runtime,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use runtime::raw_feature::{CommandStatus, FeatureCommand, send};
use runtime::timed_item::{
    CAPABILITY_TIMED_ITEM_V1, COMMAND_TYPE_TIMED_ITEM_INTENT, TimedAction, TimedDisposition,
    TimedItemIntent, TimedItemResult, decode_timed_item_result_with_refusal_revision,
    encode_timed_item_intent,
};

#[test]
fn client_e2e_i05_timed_use_spends_charge_and_refuses_stale_revision() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::I05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let amulet = "oteryn:item.tibia.i3081";
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, amulet, 1, 0)]).await?;
    let definition = item_ref(owner, amulet)?;
    play_selected(owner, admitted, async |mut client| {
        let handle = carried_handle(&client, definition)?;
        let inspect = TimedItemIntent { action: TimedAction::Inspect, target: handle, expected_revision: 0, npc: None };
        let initial = timed(&mut client, inspect, CommandStatus::Accepted).await?;
        assert_eq!((initial.disposition, initial.charges, initial.retired), (TimedDisposition::Ok, Some(5), false));

        let spend = TimedItemIntent { action: TimedAction::Use, expected_revision: initial.revision, ..inspect };
        let result = timed(&mut client, spend, CommandStatus::Accepted).await?;
        assert_eq!((result.disposition, result.charges, result.retired), (TimedDisposition::Ok, Some(4), false));
        assert!(result.revision > initial.revision);
        assert_eq!(timed(&mut client, spend, CommandStatus::Rejected).await?.disposition, TimedDisposition::Stale);
        let current = timed(&mut client, inspect, CommandStatus::Accepted).await?;
        assert_eq!((current.revision, current.charges, current.retired), (result.revision, Some(4), false));
        assert_eq!(carried_handle(&client, definition)?, handle);
        assert_eq!(count_for_item(h, "SELECT charges::bigint FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 4);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_timed_state_writes").await?, 1);
        Ok(())
    }).await
}

async fn timed(
    client: &mut Client,
    intent: TimedItemIntent,
    status: CommandStatus,
) -> TestResult<TimedItemResult> {
    let command = FeatureCommand {
        capability: CAPABILITY_TIMED_ITEM_V1,
        kind: COMMAND_TYPE_TIMED_ITEM_INTENT,
        payload: encode_timed_item_intent(intent).map_err(debug)?,
    };
    let reply = send(client, &command).await?;
    assert_eq!(reply.status, status, "{:?}", intent.action);
    decode_timed_item_result_with_refusal_revision(&reply.payload).map_err(debug)
}
