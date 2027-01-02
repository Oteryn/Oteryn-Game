//! Current Channel-only advisory preview; original161 remains the sole allocation writer.
use crate::gameplay_transport::host::{AdmittedSession, ProgressionHost, ProgressionOwner};
use oteryn_gameplay_progression::{
    wheel::{WheelAllocation, WheelDomain, WheelRuleset, WheelSlots},
    wheel_gem_data::WheelGemData,
};
use oteryn_protocol_oteryn::wheel_presentation as wire;
#[path = "wheel_presentation/catalogue.rs"]
mod catalogue;
#[path = "wheel_presentation/effects.rs"]
mod effects;

pub async fn execute(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    a: AdmittedSession,
    r: wire::Request,
) -> Option<Vec<u8>> {
    if !a.continuity.selected_capabilities.contains(148) {
        return None;
    }
    let fence = a.item_fence?;
    if !matches!(
        fence.runtime_scope,
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) {
        return None;
    }
    {
        let runtime = owner.runtime.lock().await;
        if !crate::gameplay_transport::host::actor_is_current(&runtime, a) {
            return None;
        }
    }
    let rules = owner.wheel_ruleset.as_ref()?;
    let data = WheelGemData::embedded().ok()?;
    if rules.revision() != data.revision() {
        return None;
    }
    let read = owner
        .root
        .read_wheel_presentation(
            owner.character,
            owner.holder,
            fence,
            std::sync::Arc::clone(rules),
            owner.premium_coordinator?,
        )
        .await
        .ok()?;
    if read.allocation.wheel_revision != r.wheel_revision
        || read.atelier.as_ref().map_or(0, |a| a.revision) != r.atelier_revision
    {
        return None;
    }
    let actor = a.runtime_actor?;
    let removal = owner
        .host
        .wheel_removal_permitted(actor, a.game_session_id)
        .await;
    let slots = WheelSlots::new(r.points).ok()?;
    // The presentation draft still carries four legacy cells; place them into the ordered
    // Gem Vessel slots the same way the allocation route does.
    let draft_vessels = oteryn_gameplay_progression::atelier::vessels::from_legacy_cells(
        &read.vessels,
        &r.vessels,
        |id| {
            read.atelier
                .as_ref()?
                .gems
                .get(&u128::from_be_bytes(id))
                .map(|gem| gem.quality)
        },
    );
    let draft_result = draft_vessels.map_or(
        Err(oteryn_gameplay_progression::wheel::WheelRefusal::RulesetNotCurrent),
        |vessels| read.validate_draft(rules, &slots, &vessels, removal),
    );
    let eligible = oteryn_gameplay_progression::wheel::eligibility(
        rules,
        &read.vocation,
        read.level,
        read.promoted,
        read.premium_permitted,
    )
    .is_ok()
        && read.allocation.current;
    let mut current = effects::configured(
        &data,
        rules,
        &read.allocation,
        effects::Facts {
            vocation: &read.vocation,
            level: read.level,
            promoted: read.promoted,
            premium: read.premium_permitted,
        },
        read.atelier.as_ref(),
    )?;
    let mut draft = if draft_result.is_ok() {
        let mut allocation = read.allocation.clone();
        allocation.slots = slots;
        let mut atelier = read.atelier.clone();
        if let (Some(a), Some(vessels)) = (&mut atelier, &draft_vessels) {
            oteryn_gameplay_progression::atelier::vessels::project(a, vessels);
        }
        effects::configured(
            &data,
            rules,
            &allocation,
            effects::Facts {
                vocation: &read.vocation,
                level: read.level,
                promoted: read.promoted,
                premium: read.premium_permitted,
            },
            atelier.as_ref(),
        )?
    } else {
        Vec::new()
    };
    let budget = read.budget;
    let mut sources = format!(
        "Points from promotion scrolls: {}, task board: {}, The Way of the Monk pilgrimage: {}, grade IV: {}",
        budget.promotion_scrolls,
        budget.task_board,
        budget.pilgrimage,
        budget.available.checked_sub(budget.unlock_points)?
    );
    if let Some(native) = owner.active_generation.and_then(|g| g.native_gameplay()) {
        use crate::content::ReferenceItemField::Known;
        for (key, points) in budget.scroll_sources.into_iter().flatten() {
            let Some(policy) = native
                .item_index()
                .and_then(|index| index.revision(key))
                .and_then(|revision| native.item_policy(key, revision))
            else {
                continue;
            };
            let Known(presentation) = &policy.record().semantics.presentation else {
                continue;
            };
            if let Known(name) = &presentation.name {
                let detail = format!(", {name} +{points}");
                if sources.len() + detail.len() <= 256 && !detail.chars().any(char::is_control) {
                    sources.push_str(&detail);
                }
            }
        }
    }
    if draft_result.is_ok() {
        draft.push(sources.clone());
    }
    current.push(sources);
    let (nodes, revelations) = catalogue::project(&data, rules, &read.vocation)?;
    let may_change;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.host.spell_states().lock().await;
        may_change = runtime.assert_actor_spell_unreserved(actor).is_ok()
            && !states.has_pending_spell_commit(actor, a.game_session_id)
            && states
                .get(&runtime, actor, a.game_session_id)
                .is_some_and(|s| s.health > 0);
    }
    let after = owner.current_quest_fence(a.game_session_id).await.ok()??;
    if after.item_fence() != fence {
        return None;
    }

    {
        let runtime = owner.runtime.lock().await;
        if !crate::gameplay_transport::host::actor_is_current(&runtime, a) {
            return None;
        }
    }
    wire::Reply {
        request: r,
        catalogue: format!("{}@{}", data.revision(), data.source_candidate_sha256()),
        vocation: read.vocation,
        available: read.budget.available,
        unlock_points: read.budget.unlock_points,
        removal_permitted: removal,
        eligible: eligible && may_change,
        draft_valid: draft_result.is_ok() && may_change,
        reason: if !may_change {
            "The current actor cannot change the Wheel yet".into()
        } else {
            draft_result.err().map_or(String::new(), refusal_text)
        },
        nodes,
        revelations,
        current,
        draft,
    }
    .encode()
}
fn refusal_text(r: oteryn_gameplay_progression::wheel::WheelRefusal) -> String {
    use oteryn_gameplay_progression::wheel::{WheelIneligibility as E, WheelRefusal as R};
    match r {
        R::Exhausted => "Wait for the existing action interval",
        R::NotEligible(E::NoVocation) => "A supported vocation is required",
        R::NotEligible(E::Level) => "The character has not reached the required level",
        R::NotEligible(E::NotPromoted) => "Promotion is required",
        R::NotEligible(E::NotPremium) => "Current Premium permission is required",
        R::OverCapacity => "A slot exceeds its current capacity",
        R::OverPoints => "The draft exceeds the current point budget",
        R::NotAdjacent => "The draft needs a full open unlock link or more ring-unlock points",
        R::RemovalNotAtTemple => "Removing points is currently blocked by the combat-lock owner",
        R::RulesetNotCurrent => "The Wheel or selected vessels do not match the current ruleset",
        R::StaleRevision => "The committed Wheel changed; refresh",
        R::NoChange => "The draft has no changes",
    }
    .into()
}

pub async fn gift_status_snapshot(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    admitted: AdmittedSession,
) -> Option<(u8, Option<u64>)> {
    let runtime = owner.runtime.lock().await;
    if !oteryn_gameplay_dispatch_core::gameplay_transport::battle_instinct_status::actor_is_current(
        &runtime, admitted,
    ) {
        return None;
    }
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor?;
    let session = admitted.game_session_id;
    if !states.current_cooldown_transport(actor, session, admitted.continuity.connection_generation)
    {
        return None;
    }
    let state = states.get(&runtime, actor, session)?;
    let now = owner.owner_now().get();
    let stage = state.wheel_gift_stage(now);
    let remaining = if stage == 0 {
        Some(0)
    } else {
        state
            .wheel_gift_save(now, true)
            .map(|(_, remaining)| remaining)
    };
    Some((stage, remaining))
}
