use super::*;
use sqlx::PgConnection;

/// The agents that serve one of `worlds`. An agent is connected while its last
/// accepted heartbeat is younger than 30 s (ADM-01).
pub(super) async fn agent_page(
    conn: &mut PgConnection,
    worlds: &[String],
    params: Page,
) -> Result<AgentPage, E> {
    let rows = sqlx::query_scalar::<_, Json<Agent>>(
        "SELECT jsonb_build_object('agent_id',agent_id,'build',build_revision,
                  'catalog_digest',catalog_digest,
                  'last_heartbeat',to_char(last_heartbeat,'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'),
                  'connected',last_heartbeat > statement_timestamp() - interval '30 seconds')
         FROM admin_read.agent_presence
         WHERE worlds && $1::text[]
           AND ($2::text IS NULL OR agent_id COLLATE \"C\" > $2)
         ORDER BY agent_id COLLATE \"C\" LIMIT $3",
    )
    .bind(worlds)
    .bind(params.cursor)
    .bind(i64::from(params.limit) + 1)
    .fetch_all(conn)
    .await
    .map_err(db_error)?;
    let (agents, next_cursor) = page(json_rows(rows), params.limit, |row| row.agent_id.clone());
    Ok(AgentPage {
        agents,
        next_cursor,
    })
}
