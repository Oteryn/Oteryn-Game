use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support::{self, Case, count, exchange};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::{
    CommandStatus, item_forge as wire, refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};

#[test]
fn client_e2e_item_forge() -> TestResult {
    support::scenario(Case::ItemForge)
}

#[test]
fn client_e2e_item_forge_replays_after_unknown_commit() -> TestResult {
    support::scenario(Case::ItemForgeUnknownCommit)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    lose_commit_ack: bool,
) -> TestResult {
    // Seed only the resource precondition, using the native Forge fixture's chain shape.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_forge_dust(character_id,balance,dust_limit) VALUES(encode($1,'hex')::uuid,0,100)").bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_forge_dust_entries(entry_id,character_id,kind,cause,cause_occurrence_id,transaction_id,amount,lost_amount,balance_before,balance_after,dust_limit_before,dust_limit_after) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'GAIN','creature_kill',encode($3,'hex')::uuid,encode($4,'hex')::uuid,100,0,0,100,100,100)")
        .bind(id(225).as_slice()).bind(id(41).as_slice()).bind(id(226).as_slice()).bind(id(227).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE game_character_forge_dust SET balance=100,last_entry_id=encode($1,'hex')::uuid",
    )
    .bind(id(225).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    // PlayLink::item_forge_request -> item_forge::command forwards this protocol
    // Request unchanged; item_forge::apply_result retains the returned JSON bytes.
    // Raising the limit leaves enough dust to pay for another upgrade.
    let (operation, balances) = if lose_commit_ack {
        (wire::Operation::DustLimit, (75, 120, 0, 0))
    } else {
        (wire::Operation::DustToSlivers, (40, 100, 3, 0))
    };
    let payload = wire::Request {
        operation,
        occurrence: id(110),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    }
    .encode()
    .ok_or("forge request")?;
    let detailed = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_REFUSAL_DETAIL_V1);
    assert_eq!(detailed, lose_commit_ack);
    let command = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        1,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &payload,
    );
    let first = if lose_commit_ack {
        let (result, lost) =
            crate::durability::DurabilityRoot::with_lost_forge_commit_ack(command).await;
        assert!(
            lost,
            "the live forge charge committed before its acknowledgement was lost"
        );
        result?
    } else {
        command.await?
    };
    assert_eq!(
        super::super::item_forge_fixtures::support::balances(h).await?,
        balances
    );
    if lose_commit_ack {
        h.root.await_ready().await?;
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
    }
    // A new transport command carrying the SAME occurrence reaches durable replay.
    let replay = exchange(owner, admitted, 2, wire::COMMAND_TYPE_ITEM_FORGE, &payload).await?;
    let receipt: serde_json::Value = serde_json::from_slice(&replay)?;
    if lose_commit_ack {
        assert_eq!(receipt["succeeded"], true);
    } else {
        assert_eq!(receipt["applied"], true);
    }
    assert_eq!(
        super::super::item_forge_fixtures::support::balances(h).await?,
        balances
    );
    assert_eq!(
        count(
            h,
            "SELECT count(*) FROM game_forge_operations WHERE applied"
        )
        .await?,
        1
    );
    assert_eq!(
        first,
        (CommandStatus::Accepted, replay),
        "an unknown commit must return its stored receipt"
    );
    let invalid = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        3,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &[],
    )
    .await?;
    assert_eq!(
        invalid,
        (
            CommandStatus::Rejected,
            if detailed {
                wire::RefusalReason::InvalidRequest.encode().to_vec()
            } else {
                Vec::new()
            }
        ),
    );
    if lose_commit_ack {
        eprintln!("POSTGRES_CASE_COMPLETED item_forge_unknown_commit");
    }
    Ok(())
}
