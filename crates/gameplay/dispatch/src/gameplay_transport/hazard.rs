//! Hazard level selection, composed with the admitted Character and native durability.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::hazard as wire;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn admit_hazard(&self, admitted: AdmittedSession) -> bool {
        // A transfer has already installed the destination actor. A busy
        // holder must not interrupt publication of that successor between
        // physical installation and the connection's scope barrier.
        super::AdmissionRetryBudget::for_command(self.root)
            .retry_unavailable(async || self.admit_hazard_once(admitted).await)
            .await
            .is_ok()
    }

    pub(super) async fn admit_hazard_once(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(), super::AdmissionRefusal> {
        use super::{AdmissionRefusal::Rejected, connection::join_recovery::retain_entry_refusal};
        let reject = |cause| {
            retain_entry_refusal("hazard", cause);
            Rejected
        };
        let actor = admitted
            .runtime_actor
            .ok_or_else(|| reject("actor_missing"))?;
        let fence =
            super::character_gameplay_fence::current_once(self, admitted.game_session_id, false)
                .await
                .map_err(|error| {
                    retain_entry_refusal("hazard_fence", format_args!("{error:?}"));
                    super::post_entry_checkout_refusal(error)
                })?
                .ok_or_else(|| reject("character_fence_missing"))?;
        let (_, selected, _) = self
            .root
            .character_hazard(self.character, self.holder, fence, None)
            .await
            .map_err(|error| {
                retain_entry_refusal("hazard", format_args!("{error:?}"));
                super::post_entry_progression_refusal(error)
            })?
            .ok_or_else(|| reject("hazard_state_missing"))?;
        let mut runtime = self.runtime.lock().await;
        let frame = qualified_source_frame(&runtime, self.movement_cells()).unwrap_or("");
        runtime
            .install_hazard_world_frame(actor, admitted.game_session_id, frame)
            .map_err(|_| reject("hazard_frame_rejected"))?;
        runtime
            .install_hazard_level(actor, admitted.game_session_id, selected)
            .map_err(|_| reject("hazard_level_rejected"))?;
        Ok(())
    }

    pub(super) async fn hazard_wire(
        &self,
        admitted: AdmittedSession,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> super::guild_intent::GuildReply {
        use super::guild_intent::GuildReply;
        let (Some(actor), Some(fence)) = (admitted.runtime_actor, admitted.item_fence) else {
            return GuildReply::Rejected;
        };
        if id == 0
            || kind != wire::COMMAND_TYPE_HAZARD
            || !admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_HAZARD_V1)
            || wire::decode_request(payload).is_err()
            || fence.game_session_id != admitted.game_session_id
            || fence.connection_generation.get() != admitted.continuity.connection_generation
        {
            return GuildReply::Rejected;
        }
        {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            if admitted.world_id != binding.world_id()
                || binding
                    .channel_id()
                    .is_some_and(|channel| channel != admitted.channel_id)
                || fence.runtime_scope != binding.runtime_scope()
                || fence.scope_ownership_generation != binding.scope_generation()
                || runtime.owner_fence().is_err()
                || !runtime
                    .player_control_facts(actor, admitted.game_session_id)
                    .is_ok_and(|f| f.control_loss.is_none())
            {
                return GuildReply::Rejected;
            }
        }
        let Some(fence) =
            super::character_gameplay_fence::current(self, admitted.game_session_id, false).await
        else {
            return GuildReply::Rejected;
        };
        if fence.connection_generation.get() != admitted.continuity.connection_generation
            || admitted.item_fence.is_none_or(|expected| {
                expected.character_id != fence.character_id
                    || expected.character_lease_generation != fence.character_lease_generation
                    || expected.runtime_scope != fence.runtime_scope
                    || expected.scope_ownership_generation != fence.scope_ownership_generation
            })
        {
            return GuildReply::Rejected;
        }
        let Ok(selection) = wire::decode_request(payload) else {
            return GuildReply::Rejected;
        };
        match self
            .root
            .character_hazard(
                self.character,
                self.holder,
                fence,
                selection.map(|level| (id, level)),
            )
            .await
        {
            Ok(Some((_, selected, response))) => {
                let mut runtime = self.runtime.lock().await;
                let frame = qualified_source_frame(&runtime, self.movement_cells()).unwrap_or("");
                if runtime
                    .install_hazard_world_frame(actor, admitted.game_session_id, frame)
                    .is_err()
                    || runtime
                        .install_hazard_level(actor, admitted.game_session_id, selected)
                        .is_err()
                {
                    return GuildReply::Unavailable;
                }
                GuildReply::Payload(response)
            }
            Ok(None) => GuildReply::Rejected,
            Err(_) => GuildReply::Unavailable,
        }
    }
}

macro_rules! authority_methods {
    () => {
        fn hazard_command(
            &self,
            _admitted: $crate::gameplay_transport::connection::AdmittedSession,
            _id: u64,
            _kind: u32,
            _payload: &[u8],
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::guild_intent::GuildReply>
        {
            async { $crate::gameplay_transport::guild_intent::GuildReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn hazard_command(
            &self,
            admitted: connection::AdmittedSession,
            id: u64,
            kind: u32,
            payload: &[u8],
        ) -> crate::gameplay_transport::guild_intent::GuildReply {
            self.hazard_wire(admitted, id, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

/// Resolve current zone membership and source creature eligibility through the combat owner.
pub(super) fn effects(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
) -> Option<oteryn_gameplay_encounters::bosses::hazard_primal::HazardAreaEffects> {
    oteryn_gameplay_combat::hazard::effects_for_monster(runtime, actor, session, target)
}

pub(super) fn outgoing_damage(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    target: crate::foundation::ExactActorRef,
    damage: i64,
    occurrence: (u64, u16),
) -> i64 {
    use sha2::{Digest, Sha256};
    let Some(effects) = effects(runtime, actor, session, target) else {
        return damage;
    };
    let digest = Sha256::new()
        .chain_update(b"HAZARD/dodge/v1")
        .chain_update(actor.placement_identity())
        .chain_update(target.placement_identity())
        .chain_update(target.actor_local_generation().to_be_bytes())
        .chain_update(session.as_bytes())
        .chain_update(occurrence.0.to_be_bytes())
        .chain_update(occurrence.1.to_be_bytes())
        .finalize();
    let draw = u64::from_be_bytes(digest[..8].try_into().unwrap_or_default()) % 1_000_000;
    if effects.creature_dodges(draw as u32) {
        0
    } else {
        damage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HazardDrop {
    PrimalPod,
    PlunderPatriarch,
}

/// One drop of hazard_primal.lua:99-135, drawn at the death and realized by the Channel's
/// next creature think turn.
#[derive(Debug, Clone, Copy)]
pub(super) struct HazardDeathDrop {
    pub(super) drop: HazardDrop,
    pub(super) target: crate::foundation::ExactActorRef,
    /// The dead creature's position, and the position of the player the donor searches near.
    pub(super) at: crate::foundation::MovementLocalPosition,
    pub(super) near: crate::foundation::MovementLocalPosition,
}

/// The death event of hazard_primal.lua:99-135 for a masterless creature that is no reward
/// boss; the caller proves both and calls this once per death.
pub(super) fn death_drop(
    runtime: &crate::foundation::ChannelRuntimeV1,
    target: crate::foundation::ExactActorRef,
    occurrence: [u8; 16],
    damagers: &std::collections::BTreeSet<[u8; 16]>,
    forced_draws: Option<(u32, u32)>,
) -> Option<HazardDeathDrop> {
    use oteryn_gameplay_encounter_rules::hazard::{
        gnomprona_runtime_contains, provisional_effects,
    };
    let at = runtime.read_actor_position(target).ok()?.position();
    if !gnomprona_runtime_contains("oteryn:frame/world-bundle-v3", at.x, at.y, at.floor) {
        return None;
    }
    // hazard.lua:30-48: the lowest level among the players of the damage map.
    let mut framed = false;
    let mut lowest = None;
    for (actor, _, session) in runtime.positioned_player_census().ok()? {
        if !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| damagers.contains(lease.character_id().as_bytes()))
        {
            continue;
        }
        framed |= runtime.hazard_world_frame(actor, session);
        let level = runtime.hazard_level(actor, session).unwrap_or(0).max(1);
        if lowest.is_none_or(|(known, _)| level < known) {
            lowest = Some((level, runtime.read_actor_position(actor).ok()?.position()));
        }
    }
    let (level, near) = lowest?;
    if !framed {
        return None;
    }
    let effects = provisional_effects(level).ok()?;
    let draw = |purpose, minimum, maximum| {
        super::echo_warden::draw(runtime, occurrence, purpose, minimum, maximum)
    };
    let pod = forced_draws
        .map(|forced| forced.0)
        .or_else(|| draw("HAZARD_PRIMAL_POD", 0, 999_999))?;
    // hazard_primal.lua:118-131: a pod ends the event, so only a miss can raise the Patriarch.
    let drop = if effects.spawns_primal_pod(pod) {
        HazardDrop::PrimalPod
    } else {
        let plunder = forced_draws
            .map(|forced| forced.1)
            .or_else(|| draw("HAZARD_PLUNDER_PATRIARCH", 1, 100_000))?;
        effects
            .raises_plunder_patriarch(plunder)
            .then_some(HazardDrop::PlunderPatriarch)?
    };
    Some(HazardDeathDrop {
        drop,
        target,
        at,
        near,
    })
}

/// Bind donor coordinates to the actual immutable bundle generation. A translated source
/// map, fixture frame or mismatched map/artifact pin cannot activate Hazard bonuses.
pub(super) fn qualified_source_frame<'a>(
    runtime: &crate::foundation::ChannelRuntimeV1,
    cells: &'a super::NativeEntryMovementCells,
) -> Option<&'a str> {
    use sha2::{Digest, Sha256};
    if !matches!(
        cells.index(),
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
    ) {
        return None;
    }
    let scope = cells.scope();
    let frame = scope.coordinate_frame.as_str();
    let pin = runtime.content_pin();
    if frame != "oteryn:frame/world-bundle-v3"
        || scope.world_id.as_bytes() != pin.world_id().as_bytes()
        || scope.generation_digest != pin.server_artifact_digest()
        || <[u8; 32]>::from(Sha256::digest(scope.map_revision.as_str().as_bytes()))
            != pin.map_revision_digest()
    {
        return None;
    }
    let mut bytes = b"OTERYN_WORLD_BUNDLE_FRAME_BINDING/v1\0".to_vec();
    bytes.extend_from_slice(pin.world_id().as_bytes());
    for part in [frame, scope.map_revision.as_str()] {
        bytes.extend_from_slice(&(part.len() as u64).to_be_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    (<[u8; 32]>::from(Sha256::digest(bytes)) == pin.frame_binding_digest()).then_some(frame)
}
