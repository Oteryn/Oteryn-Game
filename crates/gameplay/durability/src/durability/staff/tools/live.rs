//! Current staff enforcement and authority reads.
use super::*;
use crate::domain::{AccountId, CharacterId};
use crate::durability::db::commit_semantic_read;

impl DurabilityRoot {
    /// A rule exemption inside an already fenced gameplay transaction. The caller
    /// has independently proven the participant's current source session. Staff
    /// authority comes only from this root's configured trust and current roster,
    /// never a caller-supplied group or a historical staff operation.
    pub(crate) async fn staff_group_in_transaction(
        &self,
        tx: &mut PgConnection,
        character: crate::domain::CharacterId,
    ) -> Result<u8, DurabilityError> {
        let Some(trust) = self.staff_trust() else {
            return Ok(0);
        };
        // Signed roster rows are immutable (0170); matching the trusted roster
        // hash needs SELECT only. Lock the mutable group/head, not the roster:
        // runtime intentionally has no UPDATE privilege on roster snapshots.
        let group: Option<i16> = sqlx::query_scalar(
            "SELECT g.group_id FROM game_staff_character_groups g \
             JOIN game_staff_control_heads h ON h.environment=g.environment AND h.activation_sha256=g.activation_sha256 \
             JOIN game_staff_rosters r ON r.environment=g.environment AND r.activation_sha256=g.activation_sha256 AND r.principal=g.principal \
             WHERE g.environment=$1 AND g.character_id=encode($2,'hex')::uuid \
               AND g.activation_sha256=$3 AND r.roster_sha256=$4 \
               AND g.group_id=CASE r.role WHEN 'GM' THEN 4 WHEN 'SENIOR_GM' THEN 5 WHEN 'ADMIN' THEN 6 END \
               AND game_adm_g10_native_principal_allowed(g.environment,g.principal,g.character_id,$3,$4) \
             ORDER BY g.group_id DESC LIMIT 1 FOR SHARE OF g,h",
        )
        .bind(trust.environment())
        .bind(character.as_bytes().as_slice())
        .bind(trust.activation())
        .bind(trust.current_roster())
        .fetch_optional(tx)
        .await?;
        u8::try_from(group.unwrap_or(0)).map_err(|_| DurabilityError::InvalidStoredState)
    }

    /// An acknowledged session flag can conceal a recipient across nodes. Local
    /// staff trust is still required when granting the sender a visibility exemption.
    pub(crate) async fn staff_ghost_in_transaction(
        tx: &mut PgConnection,
        character: crate::domain::CharacterId,
        session: &[u8],
    ) -> Result<bool, DurabilityError> {
        let ghost = sqlx::query_scalar(
            "SELECT EXISTS(
                SELECT 1 FROM game_staff_actor_flags f
                JOIN game_staff_character_groups g
                  ON g.environment=f.environment AND g.character_id=f.character_id
                JOIN game_staff_control_heads h
                  ON h.environment=g.environment AND h.activation_sha256=g.activation_sha256
                JOIN game_staff_rosters r
                  ON r.environment=g.environment AND r.activation_sha256=g.activation_sha256
                 AND r.principal=g.principal
                WHERE f.character_id=encode($1,'hex')::uuid
                  AND f.game_session_id=encode($2,'hex')::uuid AND f.ghost
                  AND g.group_id=CASE r.role WHEN 'GM' THEN 4 WHEN 'SENIOR_GM' THEN 5 WHEN 'ADMIN' THEN 6 END
                  AND game_adm_g10_native_principal_allowed(g.environment,g.principal,g.character_id,
                                                           g.activation_sha256,r.roster_sha256)
            )",
        )
        .bind(character.as_bytes().as_slice())
        .bind(session)
        .fetch_one(tx)
        .await?;
        Ok(ghost)
    }

    pub async fn staff_live_status(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<StaffLiveStatus, DurabilityError> {
        self.read_staff_live_status(authority, node, fence, true)
            .await
    }

    /// Periodic enforcement defers when an admission write already holds the fence.
    pub async fn observe_staff_live_status(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<StaffLiveStatus, DurabilityError> {
        self.read_staff_live_status(authority, node, fence, false)
            .await
    }

    async fn read_staff_live_status(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        wait: bool,
    ) -> Result<StaffLiveStatus, DurabilityError> {
        self.with_staff_fence(authority, node, fence, wait, |tx, fence, environment, activation| Box::pin(async move {
            let row = sqlx::query("SELECT game_admin_enforcement_banned((SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid),encode($1,'hex')::uuid) AS banned, EXISTS(SELECT 1 FROM game_staff_disconnects d WHERE ($3::text IS NULL OR d.environment=$3) AND (d.game_session_id=encode($2,'hex')::uuid OR EXISTS(SELECT 1 FROM game_activity_runtime_returns a WHERE a.destination_game_session_id=encode($2,'hex')::uuid AND a.source_game_session_id=d.game_session_id))) OR game_security_session_revoked(encode($2,'hex')::uuid) AS kicked, EXISTS(SELECT 1 FROM game_staff_actor_flags f WHERE f.game_session_id=encode($2,'hex')::uuid AND f.character_id=encode($1,'hex')::uuid AND ($3::text IS NULL OR f.environment=$3) AND f.ghost) AS ghost, EXISTS(SELECT 1 FROM game_staff_actor_flags f WHERE f.game_session_id=encode($2,'hex')::uuid AND f.character_id=encode($1,'hex')::uuid AND ($3::text IS NULL OR f.environment=$3) AND f.invisible) AS invisible, COALESCE((SELECT g.group_id FROM game_staff_character_groups g JOIN game_staff_control_heads h ON h.environment=g.environment AND h.activation_sha256=g.activation_sha256 JOIN game_staff_rosters sr ON sr.environment=g.environment AND sr.activation_sha256=g.activation_sha256 AND sr.principal=g.principal WHERE g.character_id=encode($1,'hex')::uuid AND ($3::text IS NULL OR g.environment=$3) AND $4::text IS NOT NULL AND g.activation_sha256=$4 AND game_adm_g10_native_principal_allowed(g.environment,g.principal,g.character_id,$4,sr.roster_sha256) ORDER BY g.group_id DESC LIMIT 1),0)::smallint AS staff_group")
                .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(environment).bind(activation).fetch_one(tx).await?;
            let group = u8::try_from(row.try_get::<i16,_>("staff_group")?).map_err(|_| DurabilityError::InvalidStoredState)?;
            Ok(StaffLiveStatus {
                banned: row.try_get("banned")?, kicked: row.try_get("kicked")?,
                ghost: group >= 4 && row.try_get("ghost")?, invisible: group >= 4 && row.try_get("invisible")?,
                group,
            })
        })).await
    }

    /// A retained signed operation proves its historical outcome only. Acquiring
    /// a new live effect additionally requires the currently configured roster
    /// and this issuer's exact principal binding under the current activation.
    pub async fn staff_tools_actor_authorized(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        principal: &str,
        minimum_group: u8,
    ) -> Result<bool, DurabilityError> {
        if !rules::atom(principal) || !(4..=6).contains(&minimum_group) {
            return Ok(false);
        }
        let principal = principal.to_owned();
        let roster = self
            .staff_trust()
            .map(|trust| trust.current_roster().to_owned());
        self.with_staff_tools_fence(authority,node,fence,move |tx,fence,environment,activation| Box::pin(async move {
            let (Some(environment),Some(activation),Some(roster))=(environment,activation,roster) else { return Ok(false); };
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_staff_character_groups g JOIN game_staff_control_heads h ON h.environment=g.environment JOIN game_staff_rosters r ON r.environment=g.environment AND r.activation_sha256=g.activation_sha256 AND r.principal=g.principal WHERE g.environment=$1 AND g.character_id=encode($2,'hex')::uuid AND g.principal=$3 AND g.activation_sha256=$4 AND h.activation_sha256=$4 AND r.roster_sha256=$5 AND g.group_id>=$6 AND g.group_id=CASE r.role WHEN 'GM' THEN 4 WHEN 'SENIOR_GM' THEN 5 WHEN 'ADMIN' THEN 6 END AND game_adm_g10_native_principal_allowed(g.environment,g.principal,g.character_id,$4,$5))")
                .bind(environment).bind(fence.character_id.as_bytes().as_slice()).bind(principal).bind(activation).bind(roster)
                .bind(i16::from(minimum_group)).fetch_one(tx).await.map_err(Into::into)
        })).await
    }

    /// A captured disconnect survives unban and belongs to this exact lost
    /// session, not a later fresh session on the same account.
    pub async fn staff_lost_session_kicked(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        account: AccountId,
        epoch: crate::foundation::ControlLossEpochRefV1,
    ) -> Result<bool, DurabilityError> {
        self.with_staff_tools_fence(authority,node,fence,move |tx,fence,environment,_| Box::pin(async move {
            let kicked:Option<bool>=sqlx::query_scalar("SELECT game_security_session_revoked(s.game_session_id) OR EXISTS(SELECT 1 FROM game_staff_disconnects d WHERE ($5::text IS NULL OR d.environment=$5) AND (d.game_session_id=s.game_session_id OR EXISTS(SELECT 1 FROM game_activity_runtime_returns a WHERE a.destination_game_session_id=s.game_session_id AND a.source_game_session_id=d.game_session_id))) FROM game_durability_reconnect_sessions s WHERE s.game_session_id=encode($1,'hex')::uuid AND s.account_id=encode($2,'hex')::uuid AND s.session_state=1 AND s.current_transport_ref IS NULL AND s.control_loss_epoch=$3::text::numeric AND s.current_generation=$4::text::numeric FOR SHARE OF s")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(account.as_bytes().as_slice()).bind(epoch.get().to_string()).bind(fence.connection_generation.get().to_string()).bind(environment).fetch_optional(tx).await?;
            kicked.ok_or(DurabilityError::Unavailable)
        })).await
    }

    /// Whether an active ban other than a Namelock holds this character or its
    /// account. A Namelock alone has its own answer behind the verified grant.
    pub async fn staff_admission_banned_beyond_namelock(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        account: AccountId,
        character: CharacterId,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    // The first call is the complete rule. With an active Namelock it is
                    // true anyway, so only then the other bans are looked up on their own.
                    let banned = sqlx::query_scalar(
                        "SELECT game_admin_enforcement_banned(t.account, t.character) AND (
                   NOT game_enforcement_namelocked(t.character) OR EXISTS (
                     SELECT FROM game_platform_enforcement_streams s
                      WHERE s.account_id = t.account
                        AND (s.profile = 'BAN_ACCOUNT'
                             OR (s.profile = 'BAN_CHARACTER' AND s.character_id = t.character))
                        AND s.state IN ('PENDING', 'ACTIVE')
                        AND s.effective_at_ms <= game_platform_enforcement_now_ms()
                        AND (s.expires_at_ms IS NULL
                             OR s.expires_at_ms > game_platform_enforcement_now_ms())))
                 FROM (SELECT encode($1,'hex')::uuid AS account,
                              encode($2,'hex')::uuid AS character) t",
                    )
                    .bind(account.as_bytes().as_slice())
                    .bind(character.as_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(banned)
                })
            })
            .await
    }

    pub async fn staff_admission_banned(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        account: AccountId,
        character: CharacterId,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            let banned = sqlx::query_scalar(
                "SELECT game_admin_enforcement_banned(encode($1,'hex')::uuid, encode($2,'hex')::uuid)",
            )
            .bind(account.as_bytes().as_slice())
            .bind(character.as_bytes().as_slice())
            .fetch_one(&mut *tx)
            .await?;
            commit_semantic_read(tx, deadline).await?;
            Ok(banned)
        })).await
    }
}
