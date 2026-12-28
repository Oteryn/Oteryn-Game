//! Crystal201189f data-global/scripts/systems/hazard_primal.lua:23-81:
//! physical, timestamped Primal pods.

use crate::content::native_cell_lookup::NativeMovementCollisionIndex;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::view::{EntrySource, MapFacts};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::primal_pods::{
    Impact, POD_RULES, Pin, Pod, Projection, tile,
};

pub fn damage(max_health: u32, hazard: u16) -> Option<u32> {
    // hazard_primal.lua:42-48: ceil each percentage separately, then add500.
    let base = u64::from(max_health)
        .checked_mul(POD_RULES.damage_percent)?
        .div_ceil(100);
    u32::try_from(
        base.checked_mul(100 + u64::from(hazard))?
            .div_ceil(100)
            .checked_add(POD_RULES.damage_bonus)?,
    )
    .ok()
}

pub fn damage_window(created: u64, now: u64) -> Option<bool> {
    let elapsed = now.checked_sub(created)?;
    Some((POD_RULES.damage_time_ms..POD_RULES.spawn_time_ms).contains(&elapsed))
}

#[derive(Debug, PartialEq, Eq)]
pub enum ImpactResult {
    Deferred,
    Applied,
    Stale,
}

pub fn hit(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    impact: &Impact,
    now_ms: u64,
) -> ImpactResult {
    // An accepted step's delayed impact can never address a reused actor/session
    // or replacement Character lease. No invented creature is the attacker.
    if !runtime
        .bound_attacker_lease(impact.actor, impact.session)
        .is_ok_and(|lease| {
            lease.character_id().as_bytes() == &impact.character
                && lease.generation() == impact.lease
        })
        || !runtime
            .player_control_facts(impact.actor, impact.session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || states.is_dead(impact.actor)
    {
        return ImpactResult::Stale;
    }
    let Some(now) = now_ms.checked_mul(1000) else {
        return ImpactResult::Deferred;
    };
    if states
        .apply_creature_damage_kind(
            runtime,
            impact.actor,
            impact.session,
            impact.amount,
            crate::player_lethal::PlayerHitKind::LifeDrain,
            SemanticTimeMicros::from_micros(now),
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::None,
        )
        .is_none()
    {
        return ImpactResult::Deferred;
    }
    ImpactResult::Applied
}

/// The use of the Pod projection, which reaches the admission.
trait ProjectionOwner: Sized {
    fn current(
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Self>;
    fn create(
        &self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<u64>;
    fn effect(
        &self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
        effect: u16,
    ) -> bool;
}

impl ProjectionOwner for Projection {
    fn current(
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
    ) -> Option<Self> {
        match owner.movement_cells.index() {
            NativeMovementCollisionIndex::Bundle(index)
                if index.map().overlay.runtime_scope() == runtime.binding().runtime_scope() =>
            {
                Some(Self::Bundle(index.clone()))
            }
            NativeMovementCollisionIndex::Source(_) => owner
                .host
                .source_volatile_projection(runtime)
                .map(Self::Source),
            _ => None,
        }
    }
    fn create(
        &self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
    ) -> Option<u64> {
        match self {
            Self::Source(projection) => owner.host.create_source_pod(projection, runtime, position),
            Self::Bundle(index) => {
                // Reuse only an admitted Item policy and this actual map's facts.
                let policy = owner.active_generation?.native_gameplay()?.item_policy(
                    crate::content::bosses::activity_template::primal::PRIMAL_POD,
                    "definition-r1",
                )?;
                if !policy.record().admission.materializable {
                    return None;
                }
                let position = tile(position)?;
                let facts = &index.map().facts;
                if !facts.create_movement_item(position, POD_RULES.pod, 0, || true) {
                    return None;
                }
                facts
                    .base_only()
                    .movement_items(position)
                    .iter()
                    .filter_map(|entry| match entry.source {
                        EntrySource::Added(id) if entry.facts.appearance_id == POD_RULES.pod => {
                            Some(id.get())
                        }
                        _ => None,
                    })
                    .max()
            }
        }
    }
    fn effect(
        &self,
        owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
        runtime: &ChannelRuntimeV1,
        position: MovementLocalPosition,
        effect: u16,
    ) -> bool {
        match self {
            Self::Source(projection) => owner
                .host
                .emit_source_pod_effect(projection, runtime, position, effect),
            Self::Bundle(index) => tile(position)
                .is_some_and(|position| index.map().facts.emit_movement_effect(position, effect)),
        }
    }
}

pub fn spawn(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    position: MovementLocalPosition,
    now_ms: u64,
) -> bool {
    let Some(pin) = Pin::current(runtime) else {
        return false;
    };
    let scope = owner.movement_cells.scope();
    if scope.world_id != pin.scope.world_id()
        || scope.generation_digest != pin.content
        || owner
            .movement_cells
            .index()
            .lookup(
                scope,
                crate::content::LogicalCell {
                    x: position.x,
                    y: position.y,
                    z: i32::from(position.floor),
                },
            )
            .ok()
            != Some(crate::content::CollisionClass::Walkable)
    {
        return false;
    }

    let Ok(mut pods) = owner.states.primal_pods.0.lock() else {
        return false;
    };
    // Share the existing physical callback bound, rather than inventing a new
    // unbounded timer/impact queue. Consuming a pod reuses its slot for HP retry.
    if pods.len() >= crate::map::overlay::OVERLAY_BUDGET_BYTES / 512 || pods.try_reserve(1).is_err()
    {
        return false;
    }
    let Some(projection) = Projection::current(owner, runtime) else {
        return false;
    };
    let Some(key) = projection.create(owner, runtime, position) else {
        return false;
    };
    pods.push(Pod {
        pin,
        projection,
        position,
        key: Some(key),
        created_ms: now_ms,
        impact: None,
    });
    true
}

pub fn sparkle(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    position: MovementLocalPosition,
    _now_ms: u64,
) -> bool {
    if Pin::current(runtime).is_none() {
        return false;
    }
    Projection::current(owner, runtime)
        .is_some_and(|projection| projection.effect(owner, runtime, position, POD_RULES.teleport))
}

fn apply_impact(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    pod: &Pod,
    now_ms: u64,
) -> bool {
    let Some(impact) = &pod.impact else {
        return true;
    };
    match hit(runtime, states, impact, now_ms) {
        ImpactResult::Deferred => false,
        ImpactResult::Stale => true,
        ImpactResult::Applied => {
            pod.projection
                .effect(owner, runtime, pod.position, POD_RULES.energy_hit);
            pod.projection
                .effect(owner, runtime, pod.position, POD_RULES.draw_blood);
            true
        }
    }
}

/// Called only after the actual paced STEP committed under its runtime/HP owners.
pub fn step(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    now_ms: u64,
) {
    let Some(pin) = Pin::current(runtime) else {
        return;
    };
    let Ok(at) = runtime.read_actor_position(actor) else {
        return;
    };
    if runtime.player_control_facts(actor, session).is_err() {
        return;
    }
    let position = at.position();
    let Ok(mut pods) = owner.states.primal_pods.0.lock() else {
        return;
    };
    pods.retain(|pod| pod.pin.scope != pin.scope || pod.pin == pin);
    let mut index = 0;
    while index < pods.len() {
        let pod = &mut pods[index];
        if pod.pin != pin || pod.position != position || pod.impact.is_some() {
            index += 1;
            continue;
        }
        let Some(late) = damage_window(pod.created_ms, now_ms) else {
            index += 1;
            continue;
        };
        let impact = if late {
            let Some(state) = states.get(runtime, actor, session) else {
                index += 1;
                continue;
            };
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                index += 1;
                continue;
            };
            let Some(amount) = damage(
                state.vitals().max_health,
                runtime.hazard_level(actor, session).unwrap_or(0),
            ) else {
                index += 1;
                continue;
            };
            Some(Impact {
                actor,
                session,
                character: *lease.character_id().as_bytes(),
                lease: lease.generation(),
                amount,
            })
        } else {
            None
        };
        if !pod.consume() {
            pods.swap_remove(index);
            continue;
        }
        pod.impact = impact;
        if pod.impact.is_none() || apply_impact(owner, runtime, states, pod, now_ms) {
            pods.swap_remove(index);
        } else {
            index += 1;
        }
    }
}

pub fn tick(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    now_ms: u64,
) {
    let Some(pin) = Pin::current(runtime) else {
        clear(owner, runtime);
        return;
    };
    let mut states = owner.states.spell_states.try_lock().ok();
    let mut spawn_positions = Vec::new();
    let Ok(mut pods) = owner.states.primal_pods.0.lock() else {
        return;
    };
    pods.retain(|pod| pod.pin.scope != pin.scope || pod.pin == pin);
    let mut index = 0;
    while index < pods.len() {
        let pod = &mut pods[index];
        if pod.pin != pin {
            index += 1;
            continue;
        }
        if pod.impact.is_some() {
            if states
                .as_mut()
                .is_some_and(|states| apply_impact(owner, runtime, states, pod, now_ms))
            {
                pods.swap_remove(index);
            } else {
                index += 1;
            }
        } else if now_ms
            .checked_sub(pod.created_ms)
            .is_some_and(|elapsed| elapsed >= POD_RULES.spawn_time_ms)
        {
            if spawn_positions.try_reserve(1).is_err() {
                index += 1;
                continue;
            }
            if pod.consume() {
                spawn_positions.push(pod.position);
            }
            pods.swap_remove(index);
        } else {
            index += 1;
        }
    }
    drop(pods);
    drop(states);
    // hazard_primal.lua:60-68: only a still-present pod can realize this spawn;
    // failed native creature admission still removes the expired physical pod.
    for position in spawn_positions {
        let _ = super::primal_menace::spawn_fungosaurus_from_pod(owner, runtime, position);
    }
}

pub fn clear(owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>, runtime: &ChannelRuntimeV1) {
    if let Ok(mut pods) = owner.states.primal_pods.0.lock() {
        let scope = runtime.binding().runtime_scope();
        pods.retain(|pod| pod.pin.scope != scope);
    }
}
