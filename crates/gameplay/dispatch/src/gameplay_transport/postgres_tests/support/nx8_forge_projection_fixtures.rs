use super::{TestResult, fixture::Harness, item_forge_fixtures::support};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{
        AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
};

use oteryn_protocol_oteryn::{CommandStatus, item_forge::COMMAND_TYPE_FORGE_DUST_QUERY};

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let started = std::time::Instant::now();
    let query =
        async |session: &mut AdmittedSession| -> TestResult<(CommandStatus, serde_json::Value)> {
            let (status, bytes) =
                support::exchange_typed(owner, session, COMMAND_TYPE_FORGE_DUST_QUERY, &[]).await?;
            Ok((
                status,
                if bytes.is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::from_slice(&bytes)?
                },
            ))
        };
    let (status, value) = query(admitted).await?;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(value["current_dust"], 100);
    assert_eq!(value["dust_limit"], 100);
    let history: i64 = sqlx::query_scalar("SELECT count(*) FROM game_forge_history")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(history, 0, "balance exists without a forge history receipt");
    // The existing dust owner changes the balance, but creates no forge operation receipt.
    support::exchange(
        owner,
        admitted,
        support::request(
            oteryn_protocol_oteryn::item_forge::Operation::DustToSlivers,
            231,
        ),
    )
    .await?;
    support::gain_dust(h, *admitted, 60).await?;
    let (_, current) = query(admitted).await?;
    assert_eq!(
        current["current_dust"], 100,
        "current balance differs from the conversion receipt balance of 40"
    );
    let mut stale = *admitted;
    stale
        .item_fence
        .as_mut()
        .ok_or("fence")?
        .connection_generation =
        crate::foundation::ConnectionGeneration::new(admitted.continuity.connection_generation + 1)
            .map_err(super::fixture::debug)?;
    assert_eq!(
        owner
            .item_forge_balance(stale, stale.continuity.next_command_id)
            .await,
        Some(Vec::new()),
        "the projection body refuses a stale connection fence without exposing a balance"
    );
    let balance = || {
        sqlx::query_scalar::<_, i64>("SELECT balance FROM game_character_forge_dust")
            .fetch_one(&h.pool)
    };
    let held = balance().await?;
    let (end, reply) =
        support::exchange_typed_with_end(owner, stale, COMMAND_TYPE_FORGE_DUST_QUERY, &[]).await?;
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("a wrong fence must be refused at join: {end:?}").into());
    };
    assert_eq!(
        ended.continuity.connection_generation,
        stale.continuity.connection_generation
    );
    assert_eq!(
        ended.continuity.next_command_id,
        stale.continuity.next_command_id
    );
    assert!(
        reply.is_err(),
        "a wrong fence must close at join before a reply"
    );
    assert_eq!(balance().await?, held);

    // The fence goes stale while the connection is live: durability records a newer
    // connection generation after the join, so the same command is now refused.
    let current = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, current, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let live = async {
        let generation = current.continuity.connection_generation;
        let command = current.continuity.next_command_id;
        let (status, _) = support::send_command(
            &mut client,
            generation,
            command,
            COMMAND_TYPE_FORGE_DUST_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        let raised = sqlx::query(
            "UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(current.game_session_id.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        assert_eq!(raised.rows_affected(), 1);
        let (status, bytes) = support::send_command(
            &mut client,
            generation,
            command + 1,
            COMMAND_TYPE_FORGE_DUST_QUERY,
            &[],
        )
        .await?;
        assert_eq!(status, CommandStatus::Rejected);
        assert!(
            !String::from_utf8_lossy(&bytes).contains("current_dust"),
            "a stale fence exposes no balance"
        );
        client.shutdown().await?;
        client.read_to_end(&mut Vec::new()).await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (_, live) = tokio::time::timeout(
        std::time::Duration::from_secs(45),
        support::together(serving, live),
    )
    .await?;
    live?;
    assert_eq!(balance().await?, held);
    eprintln!(
        "POSTGRES_EXECUTED NX-8 P19 elapsed={:.3}s initial=100 current_after_conversion_and_gain=100 stale_body=refused stale_join=refused stale_live=refused",
        started.elapsed().as_secs_f64()
    );
    Ok(())
}
