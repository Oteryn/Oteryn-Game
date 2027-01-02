//! Literal Soul War World triggers after the canonical physical STEP commits.

use crate::durability::HolderBusy;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::raid_schedule::ClaustrophobicRaidStart;
use crate::foundation::{MovementLocalPosition, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome;
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::PendingStepPublication;
use oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked;
use oteryn_gameplay_encounter_rules::raid::source_claustrophobic::{Position, Raid, spec};
use sha2::{Digest, Sha256};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoulWarWorldContent {
    #[serde(rename = "source")]
    pub _source: &'static str,
    pub reward_gate: [i32; 3],
    pub reward_landing: [i32; 3],
    pub hunts: [([i32; 3], [i32; 3]); 5],
    pub low_level: &'static str,
    pub denied: &'static str,
    pub reward_refusal: &'static str,
    pub level: u32,
    pub effect: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ENTRANCES: std::sync::LazyLock<SoulWarWorldContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/movement/soul-war-entrances.json"
    ))
    .expect("invalid soul war world content")
});

#[test]
pub fn soul_war_world_content_invariants() {
    assert_eq!(ENTRANCES.hunts.len(), 5);
    assert!(ENTRANCES.hunts.windows(2).all(|w| w[0].0 < w[1].0));
}

pub fn is_reward_gate_cell(at: MovementLocalPosition) -> bool {
    // The published World frame uses Global z. This only selects which
    // ordinary STEP needs a relocation acknowledgement.
    [at.x, at.y, i32::from(at.floor)] == ENTRANCES.reward_gate
}

pub async fn committed_step(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    step: &mut PendingStepPublication,
) -> Result<(), HolderBusy> {
    if let Some(origin) = step.origin
        && !hunt_entry(owner, origin, step).await?
    {
        raid_entry(owner, origin, step).await;
    }
    Ok(())
}

/// Hunt entries (Crystal 201189f moveevent-soul_war_entrances.lua:1-49) and the
/// reward gate (Soul War evidence element 296) are independent of boss rooms.
async fn hunt_entry(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    origin: MovementPositionSnapshot,
    step: &mut PendingStepPublication,
) -> Result<bool, HolderBusy> {
    enum Entrance {
        Hunt([i32; 3]),
        Reward,
    }

    let (actor, session, committed) = (step.actor, step.session, step.at);
    let Some(room) = owner.rooms().gate_monster_ai() else {
        return Ok(false);
    };
    let Some(active) = owner.active_generation else {
        return Ok(false);
    };
    let runtime = owner.runtime.lock().await;
    let Some(context) = active.qualify_published_world_context(room, runtime.content_pin()) else {
        return Ok(false);
    };
    if !matches!(
        runtime.binding().runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Channel { .. }
    ) || runtime.read_actor_position(actor) != Ok(committed)
        || runtime.player_control_facts(actor, session).is_err()
    {
        return Ok(false);
    }
    let at = committed.position();
    let frame = context.source_frame();
    let Some(source) = frame.source_position((at.x, at.y, at.floor)) else {
        return Ok(false);
    };
    let entrance = if let Ok(index) = ENTRANCES.hunts.binary_search_by_key(&source, |row| row.0) {
        Entrance::Hunt(ENTRANCES.hunts[index].1)
    } else if source == ENTRANCES.reward_gate && step.translated == committed {
        Entrance::Reward
    } else {
        return Ok(false);
    };
    let reward = matches!(entrance, Entrance::Reward);
    // The relocation rides on the STEP acknowledgement while its receipt is live.
    // A later drain still applies the gate, as an ordinary source step.
    let receipt = reward && {
        let states = owner.states.spell_states.lock().await;
        owner.host.step_reward_is_current(step, &states)
    };
    drop(runtime);
    let fence = match owner.current_quest_fence_durable(session).await {
        Ok(Some(fence)) => fence,
        Err(error) if reward => return checkout_outcome(&error).map_or(Ok(true), Err),
        _ => return Ok(true),
    };
    if receipt && fence.connection_generation.get() != step.generation {
        return Ok(true);
    }
    let state = match owner
        .root
        .read_soul_war_state(owner.character, owner.holder, fence)
        .await
    {
        Ok(state) => state,
        Err(CharacterProgressionError::Unavailable(error)) if reward => {
            return checkout_outcome(&error).map_or(Ok(true), Err);
        }
        Err(_) => return Ok(true),
    };
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    if !context.matches(room, runtime.content_pin())
        || runtime.owner_fence().is_err()
        || runtime.read_actor_position(actor) != Ok(committed)
        || !runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        || !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
        || states.is_dead(actor)
    {
        return Ok(true);
    }
    let Some(player) = states.get(&runtime, actor, session) else {
        return Ok(true);
    };
    let (message, destination) = match entrance {
        Entrance::Hunt(destination) => {
            let message = if player.character_facts().level < ENTRANCES.level {
                Some(ENTRANCES.low_level)
            } else if !state.access() {
                Some(ENTRANCES.denied)
            } else {
                None
            };
            (message, message.is_none().then_some(destination))
        }
        Entrance::Reward => {
            if runtime.binding().runtime_scope() != fence.runtime_scope
                || runtime.binding().scope_generation() != fence.scope_ownership_generation
            {
                return Ok(true);
            }
            (None, state.completed().then_some(ENTRANCES.reward_landing))
        }
    };
    let reward_return = reward && destination.is_none();
    let reward_message = ENTRANCES.reward_refusal;
    let destination = if let Some(destination) = destination {
        let Some((x, y, floor)) = frame.physical_position(destination) else {
            return Ok(true);
        };
        MovementLocalPosition { x, y, floor }
    } else {
        origin.position()
    };
    let Some(map) = owner.bundle_map() else {
        return Ok(true);
    };
    let closed = crate::map::floor::BundleDoors(&map.facts);
    if reward_return {
        if let Ok(proof) = crate::map::floor::prepare_quest_step_return(
            &runtime,
            owner.movement_cells(),
            actor,
            session,
            committed,
            origin.position(),
            &closed,
            committed.facing(),
        ) {
            // A receipt that expired meanwhile hands the proof back for an
            // ordinary source step.
            let proof = if receipt {
                owner
                    .host
                    .commit_step_reward(step, &mut runtime, &states, proof)
            } else {
                Err(proof)
            };
            let returned = match proof {
                Ok(committed) => committed,
                Err(proof) => runtime.commit_source_step(proof).is_ok(),
            };
            if returned {
                owner.states.server_messages.send_current(
                    session,
                    oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(
                        reward_message.into(),
                    ),
                );
            }
        }
        return Ok(true);
    }
    let blocked = pz_blocked(&states, actor, session, owner.owner_now());
    let Ok(proof) = crate::map::floor::prepare_scripted_quest_teleport_facing(
        &runtime,
        owner.movement_cells(),
        actor,
        session,
        committed,
        destination,
        blocked,
        &closed,
        committed.facing(),
        !reward,
    ) else {
        return Ok(true);
    };
    let proof = if receipt {
        match owner
            .host
            .commit_step_reward(step, &mut runtime, &states, proof)
        {
            Ok(_) => return Ok(true),
            Err(proof) => proof,
        }
    } else {
        proof
    };
    if runtime.commit_source_step(proof).is_err() {
        return Ok(true);
    }
    if let Some(message) = message {
        owner.states.server_messages.send_current(
            session,
            oteryn_protocol_oteryn::zones_nologout::ServerMessage::Advance(message.into()),
        );
    }
    // Convert the current physical frame to the map's negative source floor.
    let effect = |at: crate::foundation::MovementLocalPosition| {
        if let Some([x, y, z]) = frame.source_position((at.x, at.y, at.floor))
            && let Some(z) = z.checked_neg()
            && let (Ok(x), Ok(y), Ok(floor)) = (x.try_into(), y.try_into(), z.try_into())
        {
            map.facts.emit_movement_effect(
                crate::map::overlay::TilePos { x, y, floor },
                ENTRANCES.effect,
            );
        }
    };
    if message.is_none() && !reward {
        effect(origin.position());
    }
    effect(destination);
    Ok(true)
}

pub async fn raid_entry(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    origin: MovementPositionSnapshot,
    step: &PendingStepPublication,
) {
    let (actor, session, committed) = (step.actor, step.session, step.at);
    let Some(room) = owner.effective_rooms().gate_monster_ai() else {
        return;
    };
    let Some(active) = owner.active_generation else {
        return;
    };
    let Some(native) = active.native_gameplay() else {
        return;
    };
    let runtime = owner.runtime.lock().await;
    let Ok(current) = runtime.read_actor_position(actor) else {
        return;
    };
    if current != committed
        || runtime.bound_attacker_lease(actor, session).is_err()
        || runtime.owner_fence().is_err()
        || !matches!(
            runtime.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        )
        || !native.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest())
    {
        return;
    }
    let Some(context) = active.qualify_published_world_context(room, runtime.content_pin()) else {
        return;
    };
    let frame = context.source_frame();
    let convert = |snapshot: MovementPositionSnapshot| {
        let p = snapshot.position();
        frame
            .source_position((p.x, p.y, p.floor))
            .map(|[x, y, z]| Position {
                x,
                y,
                floor: z as i16,
            })
    };
    let (Some(from), Some(to)) = (convert(origin), convert(committed)) else {
        return;
    };
    let Some(raid) = Raid::from_sand(to).filter(|raid| spec(*raid).ingress(from, to)) else {
        return;
    };
    let generation = runtime.binding().scope_generation();
    let mut hash = Sha256::new();
    hash.update(b"oteryn:soul-war:claustrophobic:committed-step:v1");
    hash.update(owner.world_id.as_bytes());
    hash.update(owner.channel_id.as_bytes());
    hash.update(owner.reset_epoch.to_be_bytes());
    hash.update(actor.placement_identity());
    hash.update(session.as_bytes());
    hash.update(generation.get().to_be_bytes());
    hash.update(origin.revision().to_be_bytes());
    hash.update(committed.revision().to_be_bytes());
    for position in [from, to] {
        hash.update(position.x.to_be_bytes());
        hash.update(position.y.to_be_bytes());
        hash.update(position.floor.to_be_bytes());
    }
    hash.update(runtime.content_pin().server_artifact_digest());
    hash.update(runtime.content_pin().frame_binding_digest());
    hash.update(runtime.content_pin().map_revision_digest());
    let digest = hash.finalize();
    let mut firing = [0u8; 16];
    firing.copy_from_slice(&digest[..16]);
    firing[6] = (firing[6] & 0x0f) | 0x70;
    firing[8] = (firing[8] & 0x3f) | 0x80;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        room.movement_cells().index()
    else {
        return;
    };
    let request = ClaustrophobicRaidStart {
        world: owner.world_id,
        channel: owner.channel_id,
        generation,
        reset_epoch: owner.reset_epoch,
        bundle_digest: index.map().overlay.base().digest(),
        firing_id: firing,
        raid,
        from,
        to,
        now_ms: match crate::world_clock::now_utc_ms().and_then(|v| i64::try_from(v).ok()) {
            Some(v) => v,
            None => return,
        },
    };
    // The retained movement lane prevents another physical command overtaking
    // this observation. SQL independently validates its current ownership facts.
    drop(runtime);
    if owner
        .root
        .start_claustrophobic_raid(owner.character, owner.holder, request)
        .await
        .is_err()
    {
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
            "soul_war_claustrophobic_step_retry",
        );
    }
}
