//! `node.drain`: close World login admission and report the sessions left. A
//! drain never ends a session. Each command observes the World once; a console
//! repeats it with a new operation ID until no session remains.
use super::*;
use oteryn_admin_contracts::{DrainResult, ReadParams, WorldState};

pub(super) async fn execute(
    fence: AdmissionFence<'_, '_>,
    scope: &Scope<'_>,
    request: &Request,
    params: ReadParams,
    canonical_preview: bool,
) -> Result<(NodeResult, Option<(String, Preview)>), Reply> {
    let world = uuid_bytes(&scope.world)
        .and_then(|bytes| WorldId::decode(&bytes).ok())
        .ok_or(Reply::ReadFailed)?;
    let node = uuid_text(scope.registration.node_id().as_bytes());
    let mut admission = fence
        .inspect(world, None, false)
        .await
        .map_err(admission_error)?;
    // Admission closes for the whole World. A World shared with another node
    // is not this node's to close.
    let shared: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_runtime_scope_assignments
             WHERE world_id = $1::text::uuid AND state = 1
               AND (holder_node_id <> $2::text::uuid
                    OR holder_registration_revision <> $3::text::numeric))",
    )
    .bind(&scope.world)
    .bind(&node)
    .bind(scope.registration.registration_revision().to_string())
    .fetch_one(admission.connection())
    .await
    .map_err(read_error)?;
    if shared {
        return Err(refused(E::AdmPreconditionFailed));
    }

    let previous_state = admission.previous_state();
    let previous_revision = admission.previous_revision().map(str::to_owned);
    let preview_digest = if canonical_preview {
        let impact = PreviewImpact::NodeDrain {
            node_id: node.clone(),
            world_id: scope.world.clone(),
            previous_revision: previous_revision.clone(),
            previous_state,
        };
        bind_effect_preview(admission.connection(), request, impact).await?
    } else {
        digest(&(
            "node.drain",
            &node,
            &scope.world,
            &previous_revision,
            previous_state,
        ))
        .map_err(|_| refused(E::AdmInternal))?
    };
    // The same population that `game_lock_world_drain_population_v1` reads. The
    // relation fence keeps it still until commit.
    let sessions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_durability_reconnect_sessions
         WHERE world_id = $1::text::uuid AND session_state <> 3",
    )
    .bind(&scope.world)
    .fetch_one(admission.connection())
    .await
    .map_err(read_error)?;
    let open = previous_state == WorldState::Open;
    let closed = !open || !request.dry_run;
    let result = NodeResult::NodeDrain(DrainResult {
        admission_closed: closed,
        // Only a session writes gameplay, and a closed World admits none.
        gameplay_sealed: closed && sessions == 0,
        sessions_remaining: u32::try_from(sessions).map_err(|_| Reply::ReadFailed)?,
    });
    if request.dry_run {
        return Ok((
            result,
            Some((
                previous_revision.clone().unwrap_or_else(|| "0".into()),
                Preview {
                    effects: vec![Effect {
                        aggregate: "world_admission".into(),
                        id: scope.world.clone(),
                        before_revision: previous_revision,
                        after_revision: None,
                    }],
                    digest: preview_digest,
                },
            )),
        ));
    }
    if !canonical_preview
        && params
            .preview_digest
            .is_some_and(|expected| expected != preview_digest)
    {
        return Err(refused(E::AdmPreviewStale));
    }
    // A repeated drain keeps the closed revision, so earlier evidence stays current.
    if open {
        set_world_admission(admission, WorldState::Closed, &request.admin_operation_id)
            .await
            .map_err(admission_error)?;
    }
    Ok((result, None))
}
