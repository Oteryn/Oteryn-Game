//! Current House selection, projected from the existing custody and content owners.
use super::*;

pub async fn read<H: HouseHost>(
    owner: &HouseOwner<'_, '_, '_, '_, H>,
    admitted: AdmittedSession,
    page: u16,
) -> Option<Result<wire::Catalogue, wire::Refusal>> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_HOUSE_FURNITURE_WRAP_V1)
    {
        return None;
    }
    wire::encode_catalogue_query(page)?;
    let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
        return Some(Err(wire::Refusal::NotInHouse));
    };
    // The query stores nothing of the player's, so a read that failed for a passing reason is
    // repeated within the command's budget and then answered like a busy `execute`.
    let budget =
        super::super::house_query::host::AdmissionRetryBudget::for_item_command(owner.root);
    loop {
        let (stage, error) = match super::super::house_query::host::observe_parking(attempt(
            owner, admitted, actor, fence, page,
        ))
        .await
        .0
        {
            Ok(answer) => return answer,
            Err(failed) => failed,
        };
        if passes_later(&error)
            && budget
                .retries_unavailable(super::super::house_query::host::AdmissionRefusal::Unavailable)
                .await
        {
            record_failure(stage, "retried", &error);
            continue;
        }
        record_failure(stage, "refused", &error);
        if error.permanent_reason().is_none() {
            super::super::house_query::host::record_read_failed();
        }
        return Some(Err(wire::Refusal::Stale));
    }
}

/// One reading of the House. `None` is content this node cannot name; an error carries the stage
/// that failed.
async fn attempt<H: HouseHost>(
    owner: &HouseOwner<'_, '_, '_, '_, H>,
    admitted: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    page: u16,
) -> Result<Option<Result<wire::Catalogue, wire::Refusal>>, (&'static str, DurabilityError)> {
    let _lane = owner
        .host
        .queued_spell_lane()
        .await
        .map_err(|error| ("catalogue_lane", error))?;
    let (house, position) = {
        let runtime = owner.runtime.lock().await;
        let Ok(state) = runtime.house_actor_state(actor, admitted.game_session_id) else {
            return Ok(Some(Err(wire::Refusal::NotInHouse)));
        };
        if state.scope != fence.runtime_scope
            || state.generation != fence.scope_ownership_generation
            || state.lease.generation() != fence.character_lease_generation
            || state.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return Ok(Some(Err(wire::Refusal::Stale)));
        }
        let Some(house) = HouseId::new(admitted.world_id, &state.house) else {
            return Ok(None);
        };
        (
            house,
            [
                state.position.x,
                state.position.y,
                i32::from(state.position.floor),
            ],
        )
    };
    let snapshot = match owner
        .root
        .house_furniture_catalogue(owner.holder, fence, house)
        .await
        .map_err(|error| ("catalogue", error))?
    {
        Ok(snapshot) => snapshot,
        Err(refusal) => return Ok(Some(Err(refusal))),
    };
    let Some(native) = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
    else {
        return Ok(None);
    };
    let mut entries = Vec::new();
    for item in snapshot.items {
        let request = wire::Request {
            action: item.action,
            item: item.item,
            expected_revision: item.revision,
            acl_revision: snapshot.acl_revision,
            position,
        };
        let Some(output) = draft(request, &item.definition, item.target.as_ref()) else {
            continue;
        };
        let label_key = if item.action == wire::Action::Unwrap {
            &output
        } else {
            &item.definition
        };
        let number = label_key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|id| id.parse().ok());
        let name = number.and_then(furniture_catalog::name).or_else(|| {
            let policy = native.item_policy(label_key, "definition-r1")?;
            let ReferenceItemField::Known(presentation) = &policy.record().semantics.presentation
            else {
                return None;
            };
            let ReferenceItemField::Known(name) = &presentation.name else {
                return None;
            };
            Some(name.as_str())
        });
        let Some(name) = name else {
            continue;
        };
        let mut end = name.len().min(if item.action == wire::Action::Unwrap {
            116
        } else {
            120
        });
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        if end == 0 {
            continue;
        }
        let label = if item.action == wire::Action::Unwrap {
            format!("{} kit", &name[..end])
        } else {
            name[..end].into()
        };
        entries.push(wire::CatalogueEntry {
            item: item.item,
            revision: item.revision,
            action: item.action,
            name: label,
        });
    }
    let start = usize::from(page) * wire::CATALOGUE_PAGE_SIZE;
    let more = entries.len() > start + wire::CATALOGUE_PAGE_SIZE;
    Ok(Some(Ok(wire::Catalogue {
        page,
        more,
        acl_revision: snapshot.acl_revision,
        position,
        entries: entries
            .into_iter()
            .skip(start)
            .take(wire::CATALOGUE_PAGE_SIZE)
            .collect(),
    })))
}
