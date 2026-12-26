//! Offline Channel placement owner for character.rescue.teleport v1.
use super::{
    CheckoutOutcome, DurabilityError, DurabilityRoot, E, NodeAdminRequest, NodeReceipt, NodeResult,
    Reply, Scope, append_ledger, check_custody, check_expiry, digest, node_command_binding,
    read_error, refused, uuid_text, write_error,
};
use crate::content::{CollisionClass, LogicalCell, NativeEntryMovementCells};
use crate::map::boot::{BundleCollisionIndexExt, bundle_frame_binding_digest};
use crate::{
    durability::{
        character_last_position::LastPositionCell, runtime_scope_assignment::NodeRegistrationFact,
    },
    foundation::{ChannelId, WorldId},
    node::character_relocation::{CharacterRelocation, relocate_character},
};
use oteryn_admin_contracts::{
    CHARACTER_RESCUE_PERMISSION, CharacterRescueParams, CharacterRescueResult, Effect,
    EnforcementId, EvidenceReference, NodeCommand, Preview, RiskClass,
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgConnection;

/// The Channel's boot-pinned map and its current topology registration.
pub struct RescuePlacementMap<'a> {
    pub world: WorldId,
    pub channel: ChannelId,
    pub registration: NodeRegistrationFact,
    pub generation: u64,
    pub cells: &'a NativeEntryMovementCells,
    pub activation_sequence: u64,
    pub frame_digest: [u8; 32],
    pub client_digest: [u8; 32],
    pub map_digest: [u8; 32],
    pub reset_epoch: u64,
}

pub async fn execute_character_rescue(
    root: &DurabilityRoot,
    map: &RescuePlacementMap<'_>,
    envelope: NodeAdminRequest,
) -> Reply {
    let scope = Scope {
        spawn: None,
        raid: None,
        world: uuid_text(map.world.as_bytes()),
        channel: uuid_text(map.channel.as_bytes()),
        registration: map.registration,
        generation: map.generation,
        staff_rename_recovery: None,
        value_changes: None,
        messages: None,
        saves: None,
    };
    let input = match Input::decode(&scope, &envelope) {
        Ok(input) => input,
        Err(reply) => return reply,
    };
    let mut connection = match root.checkout_ready().checkout_outcome() {
        CheckoutOutcome::Acquired(connection) => connection,
        CheckoutOutcome::Busy(_) => return refused(E::AdmBusy),
        CheckoutOutcome::Failed(error) => {
            return refused(if matches!(error, DurabilityError::RootTaskFailed) {
                E::AdmTargetUnavailable
            } else {
                E::AdmInternal
            });
        }
    };
    execute_transaction(&mut connection, &scope, map, &envelope, input)
        .await
        .unwrap_or_else(|reply| reply)
}

struct Input<'a> {
    account: &'a str,
    character: &'a str,
    params: CharacterRescueParams,
    dry_run: bool,
    intent: String,
    binding: String,
}

impl<'a> Input<'a> {
    fn decode(scope: &Scope<'_>, envelope: &'a NodeAdminRequest) -> Result<Self, Reply> {
        let r = &envelope.request;
        let NodeCommand::CharacterRescueTeleport(params) =
            NodeCommand::decode(r).map_err(refused)?
        else {
            return Err(refused(E::AdmUnknownOperation));
        };
        let invalid = || refused(E::AdmInvalidParams);
        let account = r.target.account_ref.as_deref().ok_or_else(invalid)?;
        let character = r.target.character_id.as_deref().ok_or_else(invalid)?;
        if r.target.world_id.as_deref() != Some(&scope.world)
            || params.channel_id.as_str() != scope.channel
        {
            return Err(refused(E::AdmTargetNotFound));
        }
        if r.actor.permission != CHARACTER_RESCUE_PERMISSION {
            return Err(refused(E::AdmForbidden));
        }
        if r.risk_class != RiskClass::R3 {
            return Err(refused(E::AdmRiskClassMismatch));
        }
        if !r.approvals.is_empty() || (r.dry_run && params.preview_digest.is_some()) {
            return Err(invalid());
        }
        if [&r.request_id, &r.admin_operation_id]
            .into_iter()
            .any(|id| EnforcementId::try_from(id.clone()).is_err())
        {
            return Err(invalid());
        }
        if r.reason.as_ref().is_none_or(|reason| {
            reason.code.trim().is_empty()
                || reason.code.len() > 64
                || reason.text.trim().is_empty()
                || reason.text.len() > 1024
                || reason
                    .ticket_ref
                    .as_ref()
                    .is_none_or(|ticket| EvidenceReference::try_from(ticket.clone()).is_err())
        }) {
            return Err(refused(E::AdmControlMissing));
        }
        if !r.dry_run && params.preview_digest.is_none() {
            return Err(refused(E::AdmPreviewStale));
        }
        let intent = params.intent_digest(r).map_err(|_| invalid())?;
        let binding = node_command_binding(r).map_err(|_| invalid())?;
        Ok(Self {
            account,
            character,
            params,
            dry_run: r.dry_run,
            intent,
            binding,
        })
    }
}

async fn execute_transaction(
    holder: &mut PgConnection,
    scope: &Scope<'_>,
    map: &RescuePlacementMap<'_>,
    envelope: &NodeAdminRequest,
    input: Input<'_>,
) -> Result<Reply, Reply> {
    let r = &envelope.request;
    let deadline = tokio::time::Instant::now() + super::COMMAND_TIMEOUT;
    let mut tx = crate::durability::begin_semantic_transaction(holder, deadline)
        .await
        .map_err(super::admin_begin_reply)?;
    sqlx::query("SET LOCAL lock_timeout = '100ms'")
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;

    // Only the current environment's issuer can read a retained result or start a move.
    let (issuer, _) = authorize_effect(&mut tx, scope, envelope, &input.intent).await?;
    let locked: bool =
        sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("admin-world:{}", scope.world))
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
    if !locked {
        return Err(refused(E::AdmBusy));
    }
    if let Some(receipt) = retained(&mut tx, envelope, &input, &issuer).await? {
        return Ok(Reply::Completed {
            receipt: Box::new(receipt),
        });
    }

    check_controls(&mut tx, envelope).await?;
    // The same relations fence normal movement, logout, reconnect and new admissions.
    sqlx::query(
        "LOCK TABLE game_durability_admission_account_guards,
        game_durability_admission_character_guards, game_durability_reconnect_sessions
        IN SHARE ROW EXCLUSIVE MODE NOWAIT",
    )
    .execute(&mut *tx)
    .await
    .map_err(read_error)?;
    check_custody(&mut tx, scope).await?;
    check_map(&mut tx, scope, map).await?;
    let placement = read_placement(&mut tx, scope, &input).await?;
    if placement.frame != map.frame_digest {
        return Err(refused(E::AdmPreconditionFailed));
    }
    let destination = destination(&mut tx, scope, map, &input, r.dry_run).await?;
    let restriction = check_restrictions(&mut tx, &input).await?;
    let plan = plan(
        scope,
        &input,
        placement,
        destination,
        restriction,
        (map.activation_sequence, map.reset_epoch),
        &issuer,
    )?;

    let preview = if r.dry_run {
        Some(Preview {
            effects: vec![
                Effect {
                    aggregate: "character_placement".into(),
                    id: input.character.into(),
                    before_revision: Some(plan.before.clone()),
                    after_revision: Some(plan.after.clone()),
                },
                Effect {
                    aggregate: "character_rescue_destination".into(),
                    id: input.params.safe_destination_id.as_str().into(),
                    before_revision: Some(input.params.destination_policy_revision.as_str().into()),
                    after_revision: None,
                },
            ],
            digest: plan.preview_digest.clone(),
        })
    } else {
        let issued: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT FROM admin_character_rescue_audit
             WHERE issuer=$1 AND preview_digest=$2 AND dry_run)",
        )
        .bind(&issuer)
        .bind(&plan.preview_digest)
        .fetch_one(&mut *tx)
        .await
        .map_err(read_error)?;
        if !issued {
            return Err(refused(E::AdmPreviewStale));
        }
        None
    };

    // Authorization is verified again at the effect boundary. Its grant/revocation locks
    // must remain held through COMMIT, as do the topology, treatment and session fences.
    let (current_issuer, authorization_revision) =
        authorize_effect(&mut tx, scope, envelope, &input.intent).await?;
    if current_issuer != issuer {
        return Err(refused(E::AdmForbidden));
    }
    check_expiry(&mut tx, &r.expires_at).await?;
    if !r.dry_run {
        if !plan.destination.is_safe_on(map, scope) {
            return Err(refused(E::AdmPreconditionFailed));
        }
        let to = &plan.destination;
        let relocated = relocate_character(
            &mut tx,
            CharacterRelocation {
                character_id: input.character,
                world_id: &scope.world,
                character_lease_generation: &plan.lease,
                expected_write_sequence: &plan.previous_sequence,
                coordinate_frame_digest: &plan.frame,
                map_revision_digest: &to.map_digest,
                server_artifact_digest: &to.server_digest,
                destination: LastPositionCell {
                    x: to.tile_x,
                    y: to.tile_y,
                    floor: to.tile_floor,
                },
            },
        )
        .await
        .map_err(write_error)?;
        if !relocated {
            return Err(refused(E::AdmPreviewStale));
        }
    }
    let result = NodeResult::CharacterRescueTeleport(CharacterRescueResult {
        prior_location_ref: plan.prior_location_ref.clone(),
        resolved_destination_id: input.params.safe_destination_id.clone(),
        location_revision: plan
            .after
            .clone()
            .try_into()
            .map_err(|_| Reply::ReadFailed)?,
        relocation_receipt: r
            .admin_operation_id
            .clone()
            .try_into()
            .map_err(|_| Reply::ReadFailed)?,
    });
    let (ledger_id, completed_at) = append_ledger(&mut tx, envelope, &result).await?;
    let receipt = NodeReceipt {
        ledger_id,
        completed_at,
        preview,
        preview_revision: None,
        result,
        request_id: r.request_id.clone(),
        operation_id: r.admin_operation_id.clone(),
    };
    sqlx::query(
        "INSERT INTO admin_node_receipts(operation_id,request_id,binding,receipt)
                 VALUES($1::uuid,$2::uuid,$3,$4)",
    )
    .bind(&r.admin_operation_id)
    .bind(&r.request_id)
    .bind(&input.binding)
    .bind(sqlx::types::Json(&receipt))
    .execute(&mut *tx)
    .await
    .map_err(write_error)?;
    sqlx::query("INSERT INTO admin_character_rescue_audit
                 (issuer,operation_id,intent_digest,authorization_revision,preview_digest,dry_run,decision,expires_at)
                 VALUES($1,$2::uuid,$3,$4,$5,$6,$7,$8::text::timestamptz)")
        .bind(issuer).bind(&r.admin_operation_id).bind(input.intent).bind(authorization_revision)
        .bind(plan.preview_digest).bind(r.dry_run).bind(plan.audit).bind(&r.expires_at)
        .execute(&mut *tx).await.map_err(write_error)?;
    check_expiry(&mut tx, &r.expires_at).await?;
    crate::durability::commit_holder_transaction(tx, deadline)
        .await
        .map_err(|error| match error {
            crate::durability::HolderCommitError::Commit(db)
                if db
                    .as_database_error()
                    .is_some_and(|db| db.code().as_deref() == Some("OTR05")) =>
            {
                refused(E::AdmExpired)
            }
            error => super::admin_commit_reply(error),
        })?;
    Ok(Reply::Completed {
        receipt: Box::new(receipt),
    })
}

async fn authorize_effect(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    envelope: &NodeAdminRequest,
    intent: &str,
) -> Result<(String, String), Reply> {
    // The GPO-0 adapter owns the trust decision and the grant/revocation fence. An
    // uninstalled adapter disables this operation, even for a privileged local peer.
    let installed: bool = sqlx::query_scalar(
        "SELECT pg_catalog.to_regprocedure(
            'public.game_admin_authorize_character_rescue(jsonb,uuid,uuid,numeric,text)'
         ) IS NOT NULL",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if !installed {
        return Err(refused(E::AdmForbidden));
    }
    let decisions: Vec<(String, String)> = sqlx::query_as(
        "SELECT issuer, authorization_revision FROM public.game_admin_authorize_character_rescue(
             $1, $2::uuid, $3::uuid, $4::text::numeric, $5
         ) WHERE issuer <> '' AND authorization_revision <> '' LIMIT 2",
    )
    .bind(sqlx::types::Json(envelope))
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(scope.generation.to_string())
    .bind(intent)
    .fetch_all(tx)
    .await
    .map_err(read_error)?;
    let mut decisions = decisions.into_iter();
    match (decisions.next(), decisions.next()) {
        (Some(decision), None) => Ok(decision),
        _ => Err(refused(E::AdmForbidden)),
    }
}

#[derive(sqlx::FromRow)]
struct Retained {
    operation_id: String,
    request_id: String,
    binding: Option<String>,
    issuer: Option<String>,
    intent_digest: Option<String>,
    receipt: Option<Value>,
}

async fn retained(
    tx: &mut PgConnection,
    envelope: &NodeAdminRequest,
    input: &Input<'_>,
    issuer: &str,
) -> Result<Option<NodeReceipt>, Reply> {
    let r = &envelope.request;
    let rows: Vec<Retained> =
        sqlx::query_as(
            "SELECT c.operation_id::text, c.request_id::text, n.binding, a.issuer, a.intent_digest, n.receipt
             FROM admin_command_claims c LEFT JOIN admin_node_receipts n USING(operation_id)
             LEFT JOIN admin_character_rescue_audit a USING(operation_id)
             WHERE c.operation_id=$1::uuid OR c.request_id=$2::uuid LIMIT 2",
        )
        .bind(&r.admin_operation_id).bind(&r.request_id)
        .fetch_all(tx).await.map_err(read_error)?;
    match rows.as_slice() {
        [] => Ok(None),
        [row]
            if row.operation_id == r.admin_operation_id
                && row.request_id == r.request_id
                && row.issuer.as_deref() == Some(issuer)
                && row.intent_digest.as_ref() == Some(&input.intent)
                && row.binding.as_ref() == Some(&input.binding) =>
        {
            let receipt = row.receipt.clone().ok_or(Reply::ReadFailed)?;
            serde_json::from_value(receipt)
                .map(Some)
                .map_err(|_| Reply::ReadFailed)
        }
        _ => Err(refused(E::AdmIdempotencyConflict)),
    }
}

async fn check_controls(tx: &mut PgConnection, envelope: &NodeAdminRequest) -> Result<(), Reply> {
    let r = &envelope.request;
    let (current, step_up): (bool, bool) = sqlx::query_as(
        "SELECT clock_timestamp() < expires AND issued <= clock_timestamp() + interval '30 seconds'
                AND expires > issued AND expires <= issued + interval '5 minutes',
                COALESCE(step_up <= issued AND step_up >= issued - interval '5 minutes', false)
         FROM (SELECT $1::text::timestamptz issued, $2::text::timestamptz expires,
                      $3::text::timestamptz step_up) t",
    )
    .bind(&r.issued_at)
    .bind(&r.expires_at)
    .bind(&r.actor.step_up_at)
    .fetch_one(tx)
    .await
    .map_err(read_error)?;
    if !current {
        return Err(refused(E::AdmExpired));
    }
    if !step_up {
        return Err(refused(E::AdmControlMissing));
    }
    Ok(())
}

async fn check_map(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    map: &RescuePlacementMap<'_>,
) -> Result<(), Reply> {
    let valid: bool =
        sqlx::query_scalar("SELECT game_world_reset_map_epoch_current($1::uuid,$2::text::numeric)")
            .bind(&scope.world)
            .bind(map.reset_epoch.to_string())
            .fetch_one(&mut *tx)
            .await
            .map_err(read_error)?;
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
        .bind(format!(
            "oteryn:content-activation:{}:{}",
            scope.world, scope.channel
        ))
        .execute(&mut *tx)
        .await
        .map_err(read_error)?;
    let active: Option<bool> = sqlx::query_scalar(
        "SELECT activation_sequence=$3::text::numeric AND server_artifact_digest=$4
             AND client_artifact_digest=$5
         FROM game_content_activations WHERE world_id=$1::uuid AND channel_id=$2::uuid
         ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(map.activation_sequence.to_string())
    .bind(map.cells.scope().generation_digest.as_slice())
    .bind(map.client_digest.as_slice())
    .fetch_optional(tx)
    .await
    .map_err(read_error)?;
    if !valid || active != Some(true) {
        return Err(refused(E::AdmTargetUnavailable));
    }
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
struct Placement {
    lease: String,
    sequence: String,
    frame: Vec<u8>,
}

async fn read_placement(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    input: &Input<'_>,
) -> Result<Placement, Reply> {
    // Lock the canonical root against portfolio changes and World transfer. The relation
    // fence also covers a missing session/presence row and in-flight admissions.
    let root: Option<bool> = sqlx::query_scalar(
        "SELECT lifecycle=1 FROM game_character_roots
         WHERE character_id=$1::uuid AND account_id=$2::uuid AND world_id=$3::uuid FOR SHARE",
    )
    .bind(input.character)
    .bind(input.account)
    .bind(&scope.world)
    .fetch_optional(&mut *tx)
    .await
    .map_err(read_error)?;
    if root != Some(true) {
        return Err(refused(E::AdmTargetNotFound));
    }
    let busy: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT FROM game_durability_reconnect_sessions
                    WHERE character_id=$1::uuid AND session_state IN (1,2))
             OR EXISTS (SELECT FROM game_durability_admission_character_guards
                    WHERE character_id=$1::uuid AND holder_game_session_id IS NOT NULL)
             OR EXISTS (SELECT FROM game_durability_admission_account_guards
                    WHERE account_id=$2::uuid AND holder_game_session_id IS NOT NULL)
             OR EXISTS (SELECT FROM game_character_pending_respawns WHERE character_id=$1::uuid)
             OR game_channel_switch_lock($1::uuid,$3::uuid,$4::uuid) IS NOT NULL",
    )
    .bind(input.character)
    .bind(input.account)
    .bind(&scope.world)
    .bind(&scope.channel)
    .fetch_one(&mut *tx)
    .await
    .map_err(read_error)?;
    if busy {
        return Err(refused(E::AdmBusy));
    }
    if input.params.expected_session_generation.is_some() {
        return Err(refused(E::AdmPreconditionFailed));
    }

    // The switch guard remembers the Channel, but a same-Channel relog leaves
    // its session ID untouched. Prove the placement against its own writing lease.
    sqlx::query_as(
        "SELECT p.character_lease_generation::text AS lease, p.write_sequence::text AS sequence,
                 p.coordinate_frame_digest AS frame
         FROM game_character_last_positions p
         JOIN game_channel_switch_guards c USING(character_id,world_id)
         JOIN game_durability_admission_character_guards g
           ON g.character_id=p.character_id AND g.world_id=p.world_id
         JOIN game_durability_admission_account_guards a ON a.account_id=g.account_id
         WHERE p.character_id=$1::uuid AND p.world_id=$2::uuid AND c.last_channel_id=$3::uuid
           AND g.account_id=$4::uuid AND g.eligible AND g.lease_generation=p.character_lease_generation
           AND a.holder_game_session_id IS NULL AND p.house_key IS NULL
           AND EXISTS (
               SELECT FROM game_durability_reconnect_sessions s
               WHERE s.character_id=p.character_id AND s.account_id=g.account_id AND s.world_id=p.world_id
                 AND s.character_lease_generation=p.character_lease_generation
                 AND s.runtime_scope_kind=1 AND s.runtime_scope_channel_id=c.last_channel_id
                 AND s.session_state=3
           )
         FOR UPDATE OF p",
    )
    .bind(input.character)
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(input.account)
    .fetch_optional(tx)
    .await
    .map_err(read_error)?
    .ok_or_else(|| refused(E::AdmPreconditionFailed))
}

#[derive(Serialize, sqlx::FromRow)]
struct Destination {
    policy_revision: String,
    server_digest: Vec<u8>,
    map_digest: Vec<u8>,
    tile_x: i32,
    tile_y: i32,
    tile_floor: i16,
}

async fn destination(
    tx: &mut PgConnection,
    scope: &Scope<'_>,
    map: &RescuePlacementMap<'_>,
    input: &Input<'_>,
    dry_run: bool,
) -> Result<Destination, Reply> {
    let destination: Destination = sqlx::query_as(
        "SELECT policy_revision::text, server_digest, map_digest, tile_x, tile_y, tile_floor
         FROM game_admin_character_rescue_destination($1::uuid,$2::uuid,$3)",
    )
    .bind(&scope.world)
    .bind(&scope.channel)
    .bind(input.params.safe_destination_id.as_str())
    .fetch_optional(tx)
    .await
    .map_err(read_error)?
    .ok_or_else(|| refused(E::AdmPreconditionFailed))?;
    if destination.policy_revision != input.params.destination_policy_revision.as_str() {
        return Err(stale(dry_run));
    }
    if !destination.is_safe_on(map, scope) {
        return Err(refused(E::AdmPreconditionFailed));
    }
    Ok(destination)
}

impl Destination {
    fn is_safe_on(&self, map: &RescuePlacementMap<'_>, scope: &Scope<'_>) -> bool {
        use crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle;

        let cells = map.cells;
        let Bundle(index) = cells.index() else {
            return false;
        };
        let world = index.map();
        let Some(channel) = world.overlay.channel_id() else {
            return false;
        };
        let logical = LogicalCell {
            x: self.tile_x,
            y: self.tile_y,
            z: i32::from(self.tile_floor),
        };
        let Some(position) = crate::content::bundle_spell_tiles::tile_pos(logical) else {
            return false;
        };
        self.server_digest == cells.scope().generation_digest
            && self.map_digest == map.map_digest
            && map.frame_digest
                == bundle_frame_binding_digest(map.world, cells.scope().map_revision.as_str())
            && uuid_text(cells.scope().world_id.as_bytes()) == scope.world
            && uuid_text(channel.as_bytes()) == scope.channel
            && cells.index().lookup(cells.scope(), logical) == Ok(CollisionClass::Walkable)
            && world
                .overlay
                .base()
                .tile(position.x, position.y, position.floor)
                .is_some_and(|tile| tile.protection_zone() && !tile.no_logout())
            && world.zone_flags(position) == Some((false, true))
            && world.facts.house_id(position).is_none()
            && !world.facts.doors().at(position)
            && !world.floors.contains(position)
            && world.floors.teleport(position).is_none()
    }
}

async fn check_restrictions(
    tx: &mut PgConnection,
    input: &Input<'_>,
) -> Result<(String, String), Reply> {
    sqlx::query_as(
        "SELECT policy_revision,stream_revision FROM game_admin_character_rescue_restrictions($1::uuid,$2::uuid)",
    )
    .bind(input.account).bind(input.character)
    .fetch_optional(tx).await.map_err(read_error)?
    .ok_or_else(|| refused(E::AdmForbidden))
}

fn stale(dry_run: bool) -> Reply {
    refused(if dry_run {
        E::AdmPreconditionFailed
    } else {
        E::AdmPreviewStale
    })
}

struct Plan {
    before: String,
    after: String,
    lease: String,
    previous_sequence: String,
    prior_location_ref: String,
    preview_digest: String,
    destination: Destination,
    frame: Vec<u8>,
    audit: Value,
}

fn plan(
    scope: &Scope<'_>,
    input: &Input<'_>,
    placement: Placement,
    destination: Destination,
    restriction_revision: (String, String),
    content_revision: (u64, u64),
    issuer: &str,
) -> Result<Plan, Reply> {
    let before = format!("{}:{}", placement.lease, placement.sequence);
    if before != input.params.expected_location_revision.as_str() {
        return Err(stale(input.dry_run));
    }
    let sequence = placement
        .sequence
        .parse::<u64>()
        .ok()
        .and_then(|sequence| sequence.checked_add(1))
        .ok_or(Reply::ReadFailed)?
        .to_string();
    let after = format!("{}:{sequence}", placement.lease);
    let prior_location_ref = digest(&("character.rescue.location.v1", input.character, &before))
        .map_err(|_| refused(E::AdmInternal))?;
    let audit = json!({
        "world_id":scope.world, "channel_id":scope.channel, "owner_generation":scope.generation.to_string(),
        "activation_sequence":content_revision.0.to_string(), "reset_epoch":content_revision.1.to_string(),
        "source":prior_location_ref, "before_revision":before, "after_revision":after,
        "destination_id":input.params.safe_destination_id, "destination":destination,
        "movement_restriction_decision":"unrestricted",
        "movement_restriction_policy_revision":restriction_revision.0,
        "movement_restriction_stream_revision":restriction_revision.1,
        "character_lease_generation":placement.lease, "session_generation":null, "frame_digest":placement.frame
    });
    let preview_digest = digest(&(
        "character.rescue.teleport.preview.v1",
        issuer,
        &input.intent,
        &audit,
    ))
    .map_err(|_| refused(E::AdmInternal))?;
    if !input.dry_run
        && input.params.preview_digest.as_ref().map(|d| d.as_str()) != Some(&preview_digest)
    {
        return Err(stale(false));
    }
    Ok(Plan {
        before,
        after,
        lease: placement.lease,
        previous_sequence: placement.sequence,
        prior_location_ref,
        preview_digest,
        destination,
        frame: placement.frame,
        audit,
    })
}
