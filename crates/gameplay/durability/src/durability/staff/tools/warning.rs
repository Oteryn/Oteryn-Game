//! A staff warning remains pending until its target acknowledges the dialog.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub struct StaffWarning {
    pub stream_id: String,
    pub text: String,
}

impl DurabilityRoot {
    pub async fn next_staff_warning(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<StaffWarning>, DurabilityError> {
        self.with_staff_fence(authority, node, fence, false, |tx, fence, _, _| {
            Box::pin(async move {
                let warning: Option<(String, String)> = sqlx::query_as(
                    "SELECT e.sanction_stream_id::text,e.staff_warning_text
                     FROM game_durability_reconnect_sessions s
                     JOIN game_platform_enforcement_streams e
                       ON e.account_id=s.account_id AND (e.character_id IS NULL OR e.character_id=s.character_id)
                     WHERE s.game_session_id=encode($1,'hex')::uuid AND s.session_state=2
                       AND NOT game_security_session_revoked(s.game_session_id)
                       AND e.profile='STAFF_WARNING' AND e.state='PENDING'
                     ORDER BY e.decision_revision LIMIT 1",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .fetch_optional(tx)
                .await?;
                Ok(warning.map(|(stream_id, text)| StaffWarning { stream_id, text }))
            })
        })
        .await
    }

    pub async fn acknowledge_staff_warning(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        stream_id: String,
    ) -> Result<bool, DurabilityError> {
        self.with_staff_fence(authority, node, fence, true, |tx, fence, _, _| {
            Box::pin(async move {
                let acknowledged = sqlx::query_scalar::<_, bool>(
                    "WITH target AS (
                        SELECT e.sanction_stream_id,e.state FROM game_durability_reconnect_sessions s
                        JOIN game_platform_enforcement_streams e
                          ON e.account_id=s.account_id AND (e.character_id IS NULL OR e.character_id=s.character_id)
                        WHERE s.game_session_id=encode($1,'hex')::uuid AND s.session_state=2
                          AND NOT game_security_session_revoked(s.game_session_id)
                          AND e.sanction_stream_id=$2::uuid AND e.profile='STAFF_WARNING'
                     ), committed AS (
                        UPDATE game_platform_enforcement_streams e SET state='ACTIVE'
                        FROM target WHERE e.sanction_stream_id=target.sanction_stream_id
                          AND target.state='PENDING' AND e.state='PENDING' RETURNING 1
                     )
                     SELECT EXISTS(SELECT FROM committed) OR EXISTS(SELECT FROM target WHERE state='ACTIVE')",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(stream_id)
                .fetch_one(tx)
                .await?;
                Ok(acknowledged)
            })
        })
        .await
    }
}
