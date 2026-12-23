// Wire tests: these cases send raw frames, not Session or a panel. The client path of this
// feature is covered by e08 (client path).
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, exchange};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::depot_search as wire;

#[test]
fn wire_depot_search() -> TestResult {
    support::scenario(Case::DepotSearch)
}

#[test]
fn wire_depot_custody_retrieve_rollback_can_resume_and_retry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::DepotSearchRollback)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    rollback: bool,
) -> TestResult {
    seed_slivers(h).await?;
    // PlayLink::depot_search_request -> depot_search::command forwards command 182.
    let search = wire::encode_request(wire::Request::Search { client_id: 37109 }).map_err(debug)?;
    let found = wire::decode_reply(
        &exchange(owner, admitted, 1, wire::COMMAND_TYPE_DEPOT_SEARCH, &search).await?,
    )
    .map_err(debug)?;
    assert_eq!(found.outcome, wire::Outcome::Found);
    assert_eq!(found.results.len(), 1);
    assert_eq!(found.results[0].depot, 3);
    let payload = wire::encode_request(wire::Request::Retrieve {
        client_id: 37109,
        all: true,
    })
    .map_err(debug)?;
    if rollback {
        use super::super::{item_mutation_receipt::resume_replay_command, maintain_ready};
        use crate::foundation::{CommandId, CommandRef};
        use crate::gameplay_transport::{
            connection::ControlLossResult,
            stash::commit_fault::CommitFault,
        };
        let fault = std::sync::Arc::new(CommitFault::default());
        fault.arm_rollback(2);
        let result = fault.scope(super::super::cyclopedia_fixtures::support::exchange(
            owner, admitted, 2, wire::COMMAND_TYPE_DEPOT_SEARCH, &payload,
        )).await;
        fault.reached().await?;
        assert!(result.is_err(), "the original command must disconnect without a result");
        let command = CommandRef::new(admitted.game_session_id, CommandId::new(2)?);
        assert!(owner.states.command_ingress.pending_reconciliation(command));
        maintain_ready(owner.root).await?;
        assert_eq!(
            owner.lose_control_for_cause(*admitted, std::time::Duration::ZERO, None).await,
            ControlLossResult::Recorded,
        );
        let (mut successor, reply) = resume_replay_command(
            owner, *admitted, command, wire::COMMAND_TYPE_DEPOT_SEARCH, &payload,
            admitted.continuity.server_sequence,
        ).await?;
        assert_eq!(wire::decode_reply(&reply).map_err(debug)?.outcome, wire::Outcome::Rejected);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_character_depot_locations").await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_depot_search_retrieve_receipts").await?, 0);
        let reply = exchange(
            owner, &mut successor, 3, wire::COMMAND_TYPE_DEPOT_SEARCH, &payload,
        ).await?;
        let retried = wire::decode_reply(&reply).map_err(debug)?;
        assert_eq!((retried.outcome, retried.retrieved), (wire::Outcome::Retrieved, 3));
        assert_eq!(count(h, "SELECT count(*) FROM game_item_character_depot_locations").await?, 0);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=(SELECT item_instance_id FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i37109')").await?, 1);
        assert!(count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await? > 0);
        assert_eq!(count(h, "SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i37109' AND lifecycle=1").await?, 3);
        return Ok(());
    }
    let first = exchange(
        owner,
        admitted,
        2,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &payload,
    )
    .await?;
    let reply = wire::decode_reply(&first).map_err(debug)?;
    assert_eq!(
        (reply.outcome, reply.retrieved),
        (wire::Outcome::Retrieved, 3)
    );
    assert_eq!(
        count(
            h,
            "SELECT count(*) FROM game_item_character_depot_locations"
        )
        .await?,
        0
    );
    assert_eq!(count(h,"SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=(SELECT item_instance_id FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i37109')").await?,1);
    let receipts = count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?;
    assert!(receipts > 0);
    // Replay the original command id over a new connection; neither custody nor receipt
    // count may change a second time. Keep the current stream continuity while replaying
    // command 2; rewinding next_command_id would refuse the connection at setup.
    let mut replay = *admitted;
    assert_eq!(
        exchange(
            owner,
            &mut replay,
            2,
            wire::COMMAND_TYPE_DEPOT_SEARCH,
            &payload
        )
        .await?,
        first
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_item_loop_move_receipts").await?,
        receipts
    );
    assert_eq!(count(h,"SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i37109' AND lifecycle=1").await?,3);
    Ok(())
}

#[test]
fn depot_search_detail_returns_matching_custody_locations() -> TestResult {
    support::scenario(Case::DepotDetail)
}

pub(super) async fn detail(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[
            (90, "oteryn:item.tibia.i37109", 3, 0),
            (91, "oteryn:item.tibia.i2854", 1, 0),
            (92, "oteryn:item.tibia.i37109", 2, 0),
        ],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(id(90).as_slice()).bind(id(91).as_slice()).bind(id(92).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_character_depot_locations(character_id,world_id,item_instance_id,town_id,box_number,ordinal)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,4,7)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(91).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,9,encode($4,'hex')::uuid)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(id(91).as_slice()).bind(id(93).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_character_inbox_locations(character_id,world_id,item_instance_id,ordinal)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,11)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(92).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let request = wire::encode_request(wire::Request::Detail {
        client_id: 37109,
        tier: 0,
    })
    .map_err(debug)?;
    let legacy = exchange(
        owner,
        admitted,
        1,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &request,
    )
    .await?;
    assert_eq!(
        legacy,
        [
            8, 8, 26, 16, 8, 245, 161, 2, 16, 3, 24, 0, 32, 2, 42, 4, 8, 0, 16, 5
        ]
    );
    let mut supported = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    supported.push(751);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(owner, &supported)
            .await
            .ok_or("depot detail selection")?;
    let extended = exchange(
        owner,
        admitted,
        2,
        wire::COMMAND_TYPE_DEPOT_SEARCH,
        &request,
    )
    .await?;
    let mut expected = legacy;
    expected[3] += 18;
    expected.extend([
        0x32, 10, 8, 0, 16, 4, 24, 7, 24, 9, 32, 3, 0x32, 4, 24, 11, 32, 2,
    ]);
    assert_eq!(
        extended, expected,
        "detail carries exact depot and inbox paths"
    );
    eprintln!("POSTGRES_CASE_COMPLETED depot_search_detail_returns_matching_custody_locations");
    Ok(())
}

pub(super) async fn seed_slivers(h: &Harness) -> TestResult {
    // Put three native slivers in depot custody; retrieval must use the real item loop.
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, "oteryn:item.tibia.i37109", 3, 0)],
    )
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(90).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_character_depot_locations(character_id,world_id,item_instance_id,town_id,box_number,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,0,1,1)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_depot_box_counters(character_id,town_id,box_number,next_ordinal,committed) VALUES(encode($1,'hex')::uuid,0,1,2,1)").bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
