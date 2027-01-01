//! Basic server ingress reads and the sealed leave proof. The dispatch owner retains the
//! runtime, spell and attack guards until commit; SQL locks protect absent PvP state too.
use super::*;
use crate::durability::DurabilityError;
use crate::foundation::{CommandRef, ExactActorRef};
use oteryn_gameplay_combat_rules::attack::AttackState;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_simulation_determinism::SemanticTimeMicros;

#[derive(Debug)]
pub struct PartyIngressView {
    pub source: PartySnapshot,
    pub members: Vec<([u8; 16], String)>,
    pub invitations: Vec<([u8; 16], String, u64)>,
}
/// Read only the acting character's own party and pending invitations under the World owner.
pub async fn read_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
) -> Result<PartyIngressView> {
    let source = read_world_party_in_transaction(tx, authority).await?;
    complete_view(tx, source).await
}

impl super::super::DurabilityRoot {
    /// The same view for the owner of a sampled session who only looks at it: one snapshot on a
    /// read connection, without the World owner, a row lock or a write. `None` when the session
    /// no longer matches the sample; the caller checks the sample again before it answers.
    pub async fn look_at_own_party(
        &self,
        recovery: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
        presence: &CurrentPartyPresence,
    ) -> std::result::Result<Option<PartyIngressView>, DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let sampled = presence.sampled();
        let node = node.clone();
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                let scope = sampled.runtime_scope();
                if !crate::durability::character_progression::observe_runtime_scope_fence(
                    tx,
                    scope,
                    sampled.scope_generation(),
                    &node,
                )
                .await?
                {
                    return Ok(None);
                }
                let Some(character) = sampled.observe_current_character(tx).await? else {
                    return Ok(None);
                };
                let view = async {
                    let source =
                        look_at_world_party(tx, *scope.world_id().as_bytes(), character).await?;
                    complete_view(tx, source).await
                }
                .await;
                view.map(Some).map_err(|error| match error {
                    SpellItemError::Durability(error) => error,
                    SpellItemError::Database(error) => error.into(),
                    _ => DurabilityError::InvalidStoredState,
                })
            })
        })
        .await
    }
}

/// The names and pending invitations beside a membership that `tx` has read.
async fn complete_view(
    tx: &mut Transaction<'_, Postgres>,
    source: PartySnapshot,
) -> Result<PartyIngressView> {
    if !source.is_well_formed() {
        return Err(reject("party ingress shape"));
    }
    let locals = std::collections::BTreeMap::from([(source.character, source.party_id)]);
    let views = source
        .party_id
        .map(|party| (party, source.members.iter().map(|member| member.character)));
    oteryn_gameplay_social_rules::party::validate_memberships(&locals, views)
        .map_err(|_| reject("party membership rules"))?;
    let members = if let Some(party) = source.party_id {
        let rows = sqlx::query("SELECT r.character_id::text,r.name FROM game_party_members m JOIN game_character_roots r USING(character_id) WHERE m.party_id=encode($1,'hex')::uuid ORDER BY m.seq LIMIT 50")
            .bind(party.as_slice()).fetch_all(&mut **tx).await?;
        rows.into_iter()
            .map(|row| Ok((uuid(row.try_get("character_id")?)?, row.try_get("name")?)))
            .collect::<Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    let rows = sqlx::query("SELECT i.party_id::text,r.name,ceil(extract(epoch FROM i.expires_at))::bigint AS expires FROM game_party_invitations i JOIN game_parties p USING(party_id) JOIN game_character_roots r ON r.character_id=p.leader_character_id WHERE i.invitee=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid AND i.expires_at>clock_timestamp() ORDER BY i.created_at,i.party_id LIMIT 20")
        .bind(source.character.as_slice()).bind(source.world.as_slice()).fetch_all(&mut **tx).await?;
    let invitations = rows
        .into_iter()
        .map(|row| {
            Ok((
                uuid(row.try_get("party_id")?)?,
                row.try_get("name")?,
                u64::try_from(row.try_get::<i64, _>("expires")?)
                    .map_err(|_| reject("party expiry"))?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(PartyIngressView {
        source,
        members,
        invitations,
    })
}

pub fn party_icon_topic(world: [u8; 16]) -> String {
    let world: String = world.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("oteryn_party_icons_{world}")
}

/// Publish a presentation hint as part of the party command transaction. PostgreSQL
/// releases the hint at commit. Its payload contains opaque recipient tokens,
/// and receivers must re-read the existing scoped party projection.
pub async fn notify_party_icons_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    party: [u8; 16],
) -> Result<String> {
    let (world, _) = owner(tx, authority).await?;
    // The World party invariant permits 50 members and 50 live invitations.
    // 100 hex SHA-256 tokens plus separators fit one PostgreSQL notification.
    let recipients: String = sqlx::query_scalar(
        "SELECT COALESCE(string_agg(encode(sha256(uuid_send(recipient)), 'hex'), ',' ORDER BY recipient), '')
         FROM (
             SELECT m.character_id AS recipient FROM game_party_members m JOIN game_parties p USING(party_id)
             WHERE p.party_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
             UNION
             SELECT i.invitee FROM game_party_invitations i JOIN game_parties p USING(party_id)
             WHERE p.party_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
                 AND i.expires_at>clock_timestamp()
         ) AS recipients",
    )
    .bind(party.as_slice())
    .bind(world.as_slice())
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query("SELECT pg_notify($1, $2)")
        .bind(party_icon_topic(world))
        .bind(&recipients)
        .execute(&mut **tx)
        .await?;
    Ok(recipients)
}

struct CurrentLogoutProof {
    character: [u8; 16],
    command: CommandRef,
    transaction: String,
    clear: bool,
}
impl super::logout_owner_seal::Sealed for CurrentLogoutProof {}
impl PartyLogoutEligibility for CurrentLogoutProof {
    fn matches(&self, authority: &SpellItemAuthority, transaction: &str) -> bool {
        self.character == authority.character_id_bytes()
            && self.command == authority.command()
            && self.transaction == transaction
    }
    fn locks_clear(&self) -> bool {
        self.clear
    }
}
/// Only the physical runtime owner calls this with its borrowed attack state while retaining
/// all owning guards. The independently fenced SQL authority is required on every retry.
pub async fn leave_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
    attack: Option<&AttackState<ExactActorRef, CommandRef>>,
    now: SemanticTimeMicros,
) -> Result<PreparedWorldPartyReceipt> {
    check_transaction(tx, authority).await?;
    let binding = runtime.binding();
    if runtime.owner_fence().is_err()
        || authority.runtime_scope() != binding.runtime_scope()
        || authority.scope_generation() != binding.scope_generation().get()
        || !runtime
            .player_control_facts(actor, authority.game_session_id())
            .is_ok_and(|p| p.control_loss.is_none())
    {
        return Err(reject("party leave runtime owner"));
    }
    super::super::party_pz_fact::lock_in_transaction(tx, &authority.character_id_bytes()).await?;
    let stored = super::super::pvp_state::load_pvp_state(
        tx,
        crate::domain::CharacterId::from_bytes(authority.character_id_bytes())
            .map_err(|_| reject("party character"))?,
    )
    .await?;
    let pvp_blocked = stored.is_some_and(|s| s.readmission_clock.has_running_lock());
    let proof = CurrentLogoutProof {
        character: authority.character_id_bytes(),
        command: authority.command(),
        transaction: sqlx::query_scalar("SELECT pg_current_xact_id()::text")
            .fetch_one(&mut **tx)
            .await?,
        clear: !pvp_blocked && !attack.is_some_and(|a| a.in_fight(now)),
    };
    apply_world_party_command_with_logout_in_transaction(
        tx,
        authority,
        PartyAction::Leave,
        None,
        &proof,
    )
    .await
}

/// A price list is stored with qualified identities, never generation-local wire references.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct HuntPrice {
    pub key: String,
    pub revision: String,
    pub loot: Option<u64>,
    pub supply: Option<u64>,
}

pub enum HuntChange {
    Reset,
    Market,
    Leader(Vec<HuntPrice>),
}

pub struct HuntSettings {
    pub interval: u64,
    pub elapsed_seconds: u64,
    pub leader_prices: Option<Vec<HuntPrice>>,
}

/// The World owner serializes party commands and their immutable replies.
pub async fn read_hunt_receipt(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    binding: [u8; 32],
) -> std::result::Result<Option<Vec<u8>>, RefusalDetail> {
    read_hunt_receipt_for_command(
        tx,
        authority.command(),
        authority.character_id_bytes(),
        binding,
    )
    .await
}

async fn read_hunt_receipt_for_command(
    tx: &mut Transaction<'_, Postgres>,
    command: CommandRef,
    character: [u8; 16],
    binding: [u8; 32],
) -> std::result::Result<Option<Vec<u8>>, RefusalDetail> {
    let row = sqlx::query(
        "SELECT binding, result FROM game_world_party_receipts
         WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
           AND character_id=encode($3,'hex')::uuid",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(character.as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(|_| RefusalDetail::Unavailable)?;
    let Some(row) = row else { return Ok(None) };
    let stored: Vec<u8> = row
        .try_get("binding")
        .map_err(|_| RefusalDetail::Unavailable)?;
    if stored != binding {
        return Err(RefusalDetail::ReplayConflict);
    }
    let result: Value = row
        .try_get("result")
        .map_err(|_| RefusalDetail::Unavailable)?;
    let payload = serde_json::from_value(result["hunt_reply"].clone())
        .map_err(|_| RefusalDetail::Unavailable)?;
    Ok(Some(payload))
}

impl crate::durability::DurabilityRoot {
    /// Read a proved original analyser result without executing a second mutation.
    pub async fn recover_party_hunt_receipt(
        &self,
        authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
        binding: [u8; 32],
    ) -> std::result::Result<Option<Vec<u8>>, DurabilityError> {
        use crate::durability::character_authority::assert_recovery_fence;
        use crate::durability::db::{begin_semantic_transaction, commit_semantic_read};

        if command.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let record = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &record).await?;
                    lock_world_owner(&mut tx, fence.runtime_scope.world_id().as_bytes()).await?;
                    let reply = read_hunt_receipt_for_command(
                        &mut tx,
                        command,
                        *fence.character_id.as_bytes(),
                        binding,
                    )
                    .await
                    .map_err(|reason| match reason {
                        RefusalDetail::Unavailable => DurabilityError::Unavailable,
                        _ => DurabilityError::InvalidStoredState,
                    })?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(reply)
                })
            })
            .await
    }
}

pub async fn write_hunt_receipt(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    command_type: u32,
    binding: [u8; 32],
    payload: &[u8],
) -> std::result::Result<[u8; 16], DurabilityError> {
    let command = authority.command();
    let world = authority.runtime_scope().world_id();
    // Keep the shared intent valid JSON for the party invitation rate query.
    let intent = serde_json::to_vec(&json!({
        "schema": "WORLD_PARTY_HUNT_COMMAND/v1",
        "command_type": command_type,
    }))
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    let receipt: Vec<u8> = sqlx::query_scalar(
        "INSERT INTO game_world_party_receipts
         (game_session_id,command_id,receipt_id,world_id,character_id,connection_generation,
          lease_generation,scope_generation,intent,binding,result)
         VALUES(encode($1,'hex')::uuid,$2::text::numeric,game_character_uuid_v7(),
                encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5::text::numeric,$6::text::numeric,
                $7::text::numeric,$8,$9,$10) RETURNING uuid_send(receipt_id)",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(world.as_bytes().as_slice())
    .bind(authority.character_id_bytes().as_slice())
    .bind(authority.connection_generation().get().to_string())
    .bind(authority.character_lease_generation().to_string())
    .bind(authority.scope_generation().to_string())
    .bind(intent)
    .bind(binding.as_slice())
    .bind(json!({"hunt_reply": payload}))
    .fetch_one(&mut **tx)
    .await?;
    receipt
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)
}

/// Resolve a staged hunt boundary using the immutable receipt inserted by its transaction.
pub async fn hunt_receipt_committed(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    receipt: [u8; 16],
) -> std::result::Result<bool, RefusalDetail> {
    let (world, _) = owner(tx, authority)
        .await
        .map_err(|_| RefusalDetail::Unavailable)?;
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_world_party_receipts
         WHERE receipt_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid)",
    )
    .bind(receipt.as_slice())
    .bind(world.as_slice())
    .fetch_one(&mut **tx)
    .await
    .map_err(|_| RefusalDetail::Unavailable)
}

pub async fn hunt_settings_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    party: &PartySnapshot,
    change: Option<HuntChange>,
) -> std::result::Result<HuntSettings, RefusalDetail> {
    let unavailable = |_| RefusalDetail::Unavailable;
    check_transaction(tx, authority)
        .await
        .map_err(|error| match error {
            SpellItemError::Rejected(_) => RefusalDetail::AuthorityChanged,
            _ => RefusalDetail::Unavailable,
        })?;
    let character = authority.character_id_bytes();
    let world = *authority.runtime_scope().world_id().as_bytes();
    if party.character != character || party.world != world {
        return Err(RefusalDetail::AuthorityChanged);
    }
    let id = party.party_id.ok_or(RefusalDetail::NotInParty)?;
    if let Some(change) = change {
        // The SQL predicate independently proves current leadership. The caller obtained its
        // snapshot in this transaction under the World party owner lock.
        let (sql, prices) = match change {
            HuntChange::Reset => (
                "UPDATE game_parties SET hunt_interval=hunt_interval+1,hunt_started_at=clock_timestamp() WHERE party_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND leader_character_id=encode($3,'hex')::uuid AND $4::jsonb IS NULL",
                None,
            ),
            HuntChange::Market => (
                "UPDATE game_parties SET hunt_uses_leader_prices=false WHERE party_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND leader_character_id=encode($3,'hex')::uuid AND $4::jsonb IS NULL",
                None,
            ),
            HuntChange::Leader(prices) => (
                "UPDATE game_parties SET hunt_uses_leader_prices=true,hunt_price_owner=leader_character_id,hunt_leader_prices=$4 WHERE party_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND leader_character_id=encode($3,'hex')::uuid",
                Some(sqlx::types::Json(prices)),
            ),
        };
        let updated = sqlx::query(sql)
            .bind(id.as_slice())
            .bind(world.as_slice())
            .bind(character.as_slice())
            .bind(prices)
            .execute(&mut **tx)
            .await
            .map_err(unavailable)?;
        if updated.rows_affected() != 1 {
            return Err(RefusalDetail::NotPartyLeader);
        }
    }
    let row = sqlx::query("SELECT hunt_interval, coalesce(greatest(0,floor(extract(epoch FROM clock_timestamp()-hunt_started_at))),0)::bigint AS elapsed, CASE WHEN hunt_uses_leader_prices THEN CASE WHEN hunt_price_owner=leader_character_id THEN hunt_leader_prices ELSE '[]'::jsonb END END AS prices FROM game_parties WHERE party_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid")
        .bind(id.as_slice()).bind(world.as_slice()).fetch_one(&mut **tx).await.map_err(unavailable)?;
    Ok(HuntSettings {
        interval: u64::try_from(
            row.try_get::<i64, _>("hunt_interval")
                .map_err(unavailable)?,
        )
        .map_err(|_| RefusalDetail::Unavailable)?,
        elapsed_seconds: u64::try_from(row.try_get::<i64, _>("elapsed").map_err(unavailable)?)
            .map_err(|_| RefusalDetail::Unavailable)?,
        leader_prices: row
            .try_get::<Option<sqlx::types::Json<Vec<HuntPrice>>>, _>("prices")
            .map_err(|_| RefusalDetail::ValuationUnavailable)?
            .map(|prices| prices.0),
    })
}

/// Bounded batch for one party page. Match both definition key and revision and count
/// one history row per eligible settlement, using the market statistics' 30-day horizon.
pub async fn hunt_market_prices_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    definitions: &[(String, String)],
) -> Result<Vec<(String, String, u64)>> {
    if definitions.is_empty() {
        return Ok(Vec::new());
    }
    if definitions.len() > 16384 {
        return Err(reject("party hunt market batch"));
    }
    check_transaction(tx, authority).await?;
    let (keys, revisions): (Vec<_>, Vec<_>) = definitions.iter().cloned().unzip();
    let rows = sqlx::query(
        "WITH stamp AS (SELECT floor(extract(epoch FROM statement_timestamp())*1000000)::bigint AS now_us)
         SELECT d.key, d.revision, floor(avg(trades.price))::bigint AS price
         FROM unnest($2::text[], $3::text[]) AS d(key,revision)
         CROSS JOIN stamp
         CROSS JOIN LATERAL (
            SELECT DISTINCT ON (s.transaction_id) h.price
            FROM game_market_offers o JOIN game_market_settlements s ON s.offer_id=o.offer_id
            JOIN game_market_history h ON h.transaction_id=s.transaction_id
            WHERE o.world_id=encode($1,'hex')::uuid AND o.definition_key=d.key
              AND o.definition_revision=d.revision AND s.world_id=o.world_id AND s.kind IN (2,5)
              AND s.occurred_at_us BETWEEN stamp.now_us-2592000000000 AND stamp.now_us
            ORDER BY s.transaction_id,h.character_id
         ) trades GROUP BY d.key,d.revision",
    )
    .bind(authority.runtime_scope().world_id().as_bytes().as_slice())
    .bind(keys).bind(revisions).fetch_all(&mut **tx).await?;
    rows.into_iter()
        .map(|row| {
            Ok((
                row.try_get("key")?,
                row.try_get("revision")?,
                u64::try_from(row.try_get::<i64, _>("price")?)
                    .map_err(|_| reject("party hunt market price"))?,
            ))
        })
        .collect()
}
