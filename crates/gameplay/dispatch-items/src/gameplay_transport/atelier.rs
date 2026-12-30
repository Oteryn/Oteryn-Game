//! Native dispatch boundary for Gem Atelier/Fragment Workshop commands.

use crate::durability::character_atelier::EncodeAtelierRefusal;
use crate::durability::character_wheel::EncodeVesselRefusal;
use oteryn_protocol_oteryn::refusal_detail::command_refusal_detail_selected;
pub mod resources;
pub mod v2;
pub mod workshop;

use crate::durability::character_atelier::AtelierRefusalReply;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmissionRefusal;
use oteryn_gameplay_progression::atelier::AtelierState;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

/// Server commands on the admitted Character owner, shared by admission and the Wheel wire route.
pub enum GemBuildCommand<'a> {
    Atelier(crate::durability::character_atelier::AtelierRequest<'a>),
    Wheel(Box<crate::durability::character_wheel::WheelChangeRequest>),
}

#[derive(Debug)]
pub enum GemBuildOutcome {
    Atelier(crate::durability::character_atelier::AtelierOutcome),
    Wheel(Box<crate::durability::character_wheel::WheelCommitOutcome>),
}

// The outer error is an admission refusal. A writer outcome carries the
// verified Character whose projections were invalidated.
pub type GemBuildAttempt = Result<
    (
        crate::domain::CharacterId,
        Result<
            GemBuildOutcome,
            crate::durability::character_progression::CharacterProgressionError,
        >,
    ),
    crate::durability::character_progression::CharacterProgressionError,
>;

#[derive(Debug)]
pub enum AtelierWireReply {
    Rejected,
    RejectedWithDetail(RefusalDetail),
    Payload(Vec<u8>),
    RecordedRefusal(AtelierRefusalReply),
    RefusedPayload(Vec<u8>, RefusalDetail),
    Unavailable,
    /// The change is stored, but a read after it failed. [`ItemsOwner::atelier_wire`] repeats
    /// the request, whose receipt answers it, and never returns this to a client.
    StoredUnread,
}

impl AtelierWireReply {
    pub fn payload(bytes: Vec<u8>, refusal: Option<RefusalDetail>) -> Self {
        match refusal {
            Some(reason) => Self::RefusedPayload(bytes, reason),
            None => Self::Payload(bytes),
        }
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn atelier_v1_wire(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
        refresh: bool,
    ) -> AtelierWireReply {
        use oteryn_protocol_oteryn::atelier as wire;
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_WHEEL_ALLOCATION_V1)
        {
            return AtelierWireReply::Rejected;
        }
        let Some(expected) = admitted.item_fence else {
            return AtelierWireReply::RejectedWithDetail(RefusalDetail::AuthorityChanged);
        };
        if expected.game_session_id != admitted.game_session_id
            || expected.connection_generation.get() != admitted.continuity.connection_generation
        {
            return AtelierWireReply::RejectedWithDetail(RefusalDetail::AuthorityChanged);
        }
        if kind == wire::resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY {
            return self
                .atelier_resources_wire(admitted, expected, payload)
                .await;
        }
        // Switch Domain is retired with the gem domain (Winter Update 2026): a capability 148
        // client still decodes it and receives a refusal without any write.
        let mut refusal = None;
        let request = match kind {
            wire::COMMAND_TYPE_ATELIER_QUERY => {
                if wire::decode_query(payload).is_err() {
                    return AtelierWireReply::Rejected;
                }
                None
            }
            wire::COMMAND_TYPE_ATELIER_SET_LOCK => {
                let Ok(request) = wire::decode_set_lock(payload) else {
                    return AtelierWireReply::Rejected;
                };
                Some(crate::durability::character_atelier::AtelierRequest {
                    occurrence: request.occurrence,
                    expected_atelier_revision: request.expected_revision,
                    mutation: crate::durability::character_atelier::AtelierMutation::SetLock {
                        gem: request.gem,
                        locked: request.locked,
                    },
                    resources: None,
                })
            }
            wire::COMMAND_TYPE_ATELIER_MUTATE => {
                let Ok(request) = wire::decode_mutate(payload) else {
                    return AtelierWireReply::Rejected;
                };
                if matches!(request.mutation, wire::Mutation::SwitchDomain { .. }) {
                    refusal = Some(RefusalDetail::InvalidRequest);
                    None
                } else {
                    let Some(mutation) = paid_wire_mutation(request.mutation) else {
                        return AtelierWireReply::Rejected;
                    };
                    Some(crate::durability::character_atelier::AtelierRequest {
                        occurrence: request.occurrence,
                        expected_atelier_revision: request.expected_revision,
                        mutation,
                        resources: None,
                    })
                }
            }
            _ => return AtelierWireReply::Rejected,
        };
        self.atelier_v1_apply(admitted, expected, kind, request, refusal, refresh)
            .await
    }

    /// Commits one decoded request through the one Atelier writer and builds the capability
    /// 148 reply. Mod Reshaping (capability 483) enters here with its own decoded request.
    /// A request that arrives with a refusal is a replay probe: it reaches the writer
    /// without resources, so a committed occurrence replays its receipt and a fresh one is
    /// refused with nothing written.
    pub async fn atelier_v1_apply(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        expected: crate::durability::item_transfer::CurrentCharacterItemFence,
        kind: u32,
        request: Option<crate::durability::character_atelier::AtelierRequest<'static>>,
        mut refusal: Option<RefusalDetail>,
        refresh: bool,
    ) -> AtelierWireReply {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        use oteryn_protocol_oteryn::atelier as wire;
        let mut recorded = None;
        let replay_only = refusal.is_some();
        if let Some(request) = request {
            // Rebuilt so the resources may borrow this call's pinned content.
            let mut request = crate::durability::character_atelier::AtelierRequest {
                occurrence: request.occurrence,
                expected_atelier_revision: request.expected_atelier_revision,
                mutation: request.mutation,
                resources: None,
            };
            let Some(permit) = self.host.optional_spell_lane_permit().await else {
                return AtelierWireReply::Unavailable;
            };
            {
                let states = self.states.spell_states.lock().await;
                let Some(actor) = admitted
                    .runtime_actor
                    .filter(|actor| !states.is_dead(*actor))
                else {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::AuthorityChanged);
                };
                if states.has_pending_spell_commit(actor, admitted.game_session_id) {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::Busy);
                }
            }
            // A Steward hireling serving an open stash grants the same stash access as a
            // depot locker; it is re-read here, before the runtime lock is taken.
            let reshape = matches!(
                request.mutation,
                crate::durability::character_atelier::AtelierMutation::Reshape { .. }
                    | crate::durability::character_atelier::AtelierMutation::OfferReshape { .. }
            );
            let hireling_stash = reshape
                && !replay_only
                && self
                    .host
                    .reshape_hireling_stash(
                        admitted.runtime_actor,
                        admitted.game_session_id,
                        Some(expected),
                    )
                    .await;
            let backpack = if kind == wire::v2::COMMAND_TYPE_RESOLVE_RESHAPE {
                None
            } else {
                match self
                    .root
                    .read_character_backpack(self.character, expected.character_id)
                    .await
                {
                    Ok(backpack) => backpack,
                    Err(crate::durability::item_transfer::ItemTransferError::Unavailable(
                        error,
                    )) if error.is_holder_unavailable() => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                        return AtelierWireReply::Unavailable;
                    }
                    Err(_) => return AtelierWireReply::Unavailable,
                }
            };
            let content = self
                .active_generation
                .and_then(crate::content::ActiveGeneration::native_gameplay)
                .map(|native| {
                    oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(native).for_admission(&self.0)
                });
            {
                let mut runtime = self.runtime.lock().await;
                let binding = runtime.binding();
                if admitted.world_id != binding.world_id()
                    || binding.channel_id() != Some(admitted.channel_id)
                    || expected.runtime_scope != binding.runtime_scope()
                    || expected.scope_ownership_generation != binding.scope_generation()
                    || runtime.owner_fence().is_err()
                    || !admitted.runtime_actor.is_some_and(|actor| {
                        runtime
                            .player_control_facts(actor, admitted.game_session_id)
                            .is_ok_and(|facts| facts.control_loss.is_none())
                            && runtime
                                .bound_attacker_lease(actor, admitted.game_session_id)
                                .is_ok_and(|lease| {
                                    lease.character_id().as_bytes()
                                        == expected.character_id.as_bytes()
                                        && lease.generation() == expected.character_lease_generation
                                })
                    })
                {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::AuthorityChanged);
                }
                if admitted
                    .runtime_actor
                    .is_some_and(|actor| runtime.assert_actor_spell_unreserved(actor).is_err())
                {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::Busy);
                }
                // Pinned native definitions and the ordinary backpack/coin owner supply all
                // economic facts. Missing resources do not hide an already committed receipt.
                // Mod Reshaping may draw on the Supply Stash only where the stash is open:
                // at a depot locker, read from the live position at commit time, or at a
                // Steward hireling serving the stash (owner decisions WU26-10).
                let at_locker = reshape
                    && admitted.runtime_actor.is_some_and(|actor| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, self.movement_cells(), actor)
                            .as_ref()
                            .and_then(oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker)
                            .is_some()
                    });
                let supply_stash = reshape
                    && oteryn_gameplay_progression::atelier::reshape::supply_stash_open(
                        at_locker,
                        hireling_stash,
                    );
                if !replay_only && let Some(content) = &content {
                    request.resources = atelier_wire_resources(
                        self,
                        &runtime,
                        backpack.as_ref(),
                        content,
                        admitted.game_session_id,
                        &request,
                        supply_stash,
                    );
                }
            }
            let at_temple = if request.mutation.is_paid() {
                let Some(actor) = admitted.runtime_actor else {
                    return AtelierWireReply::Rejected;
                };
                self.host
                    .removal_permitted(actor, admitted.game_session_id)
                    .await
            } else {
                false
            };
            let result = self
                .commit_gem_build_at(
                    admitted.game_session_id,
                    GemBuildCommand::Atelier(request),
                    at_temple,
                    Some(expected),
                    refusal,
                )
                .await;
            if kind == wire::COMMAND_TYPE_ATELIER_MUTATE
                && matches!(
                    &result,
                    Ok((_, Ok(GemBuildOutcome::Atelier(
                        crate::durability::character_atelier::AtelierOutcome::Committed { .. }
                            | crate::durability::character_atelier::AtelierOutcome::AlreadyCommitted { .. }
                    ))))
                )
                && let Some(actor) = admitted.runtime_actor
            {
                // Carried payment may consume an equipped leaf. Keep the spell lane
                // until the current equipment owner has replaced cached combat facts;
                // receipt replay reads today's equipment, never the old payment proof.
                self.states
                    .attack
                    .lock()
                    .await
                    .forget_weapon(actor, admitted.game_session_id);
                let Ok(effects) = self.host.read_admission_effects(admitted.game_session_id).await
                else {
                    return AtelierWireReply::StoredUnread;
                };
                let runtime = self.runtime.lock().await;
                if self
                    .host.install_admission_suppressions(
                        &runtime,
                        actor,
                        admitted.game_session_id,
                        effects,
                    )
                    .await
                    .is_none()
                {
                    return AtelierWireReply::StoredUnread;
                }
            }
            drop(permit);
            let stored = kind == wire::COMMAND_TYPE_ATELIER_MUTATE
                && matches!(
                    &result,
                    Ok((
                        _,
                        Ok(GemBuildOutcome::Atelier(
                            crate::durability::character_atelier::AtelierOutcome::Committed { .. }
                                | crate::durability::character_atelier::AtelierOutcome::AlreadyCommitted { .. }
                        ))
                    ))
                );
            let result = self
                .finish_gem_build(admitted.game_session_id, result)
                .await;
            match result {
                Ok(GemBuildOutcome::Atelier(
                    crate::durability::character_atelier::AtelierOutcome::Refused(reason),
                )) => {
                    refusal.get_or_insert_with(|| {
                        crate::gameplay_transport::atelier::v2::atelier_refusal(reason)
                    });
                }
                Ok(GemBuildOutcome::Atelier(
                    crate::durability::character_atelier::AtelierOutcome::RecordedRefusal(reply),
                )) => {
                    return reply.map_or(
                        AtelierWireReply::Rejected,
                        AtelierWireReply::RecordedRefusal,
                    );
                }
                Ok(GemBuildOutcome::Atelier(
                    crate::durability::character_atelier::AtelierOutcome::Committed {
                        state, ..
                    }
                    | crate::durability::character_atelier::AtelierOutcome::AlreadyCommitted {
                        state,
                        ..
                    },
                )) => {
                    refusal = None;
                    recorded = Some(state);
                }
                Err(Error::AuthorityRejected) => {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::AuthorityChanged);
                }
                Err(Error::InvalidInput | Error::ConflictingOccurrence) => {
                    return AtelierWireReply::RejectedWithDetail(RefusalDetail::InvalidRequest);
                }
                _ if stored => return AtelierWireReply::StoredUnread,
                _ => return AtelierWireReply::Unavailable,
            }
            if let Some(actor) = admitted.runtime_actor {
                self.host
                    .refresh_wheel_vitals(actor, admitted.game_session_id)
                    .await;
            }
        }
        if kind == wire::v2::COMMAND_TYPE_RESOLVE_RESHAPE {
            return AtelierWireReply::payload(vec![u8::from(refusal.is_some())], refusal);
        }
        let state = recorded.or_else(|| {
            self.states
                .atelier_sessions
                .lock()
                .ok()
                .and_then(|states| states.get(&admitted.game_session_id).cloned().flatten())
        });
        let state = match state {
            Some(state) => Some(state),
            None => match self
                .root
                .read_character_atelier(self.character, expected.character_id)
                .await
            {
                Ok(None) if refresh => match self.initialize_atelier_session(expected).await {
                    Ok(state) => state,
                    Err(Error::AuthorityRejected) => {
                        return AtelierWireReply::RejectedWithDetail(
                            RefusalDetail::AuthorityChanged,
                        );
                    }
                    Err(_) => return AtelierWireReply::Unavailable,
                },
                Ok(state) => state,
                Err(_) => return AtelierWireReply::Unavailable,
            },
        };
        let Some(reply) = project_atelier_board(
            state.as_ref(),
            refusal.is_some(),
            kind == wire::COMMAND_TYPE_ATELIER_QUERY,
        ) else {
            return AtelierWireReply::Unavailable;
        };
        if state.is_none() {
            refusal.get_or_insert(RefusalDetail::AtelierIneligible);
        }
        wire::encode_reply(&reply).map_or(AtelierWireReply::Unavailable, |bytes| {
            AtelierWireReply::payload(bytes, refusal)
        })
    }

    /// Admission and refresh use the same fenced GEM_INIT occurrence.
    pub async fn initialize_atelier_session(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<
        Option<AtelierState>,
        crate::durability::character_progression::CharacterProgressionError,
    > {
        use crate::durability::character_atelier::AtelierOutcome;
        use crate::durability::character_atelier::AtelierRequest;
        use crate::durability::character_progression::CharacterProgressionError as Error;

        let outcome = self
            .commit_gem_build_at(
                fence.game_session_id,
                GemBuildCommand::Atelier(AtelierRequest::initialize(fence.character_id)),
                false,
                Some(fence),
                None,
            )
            .await;
        match self.finish_gem_build(fence.game_session_id, outcome).await {
            Ok(GemBuildOutcome::Atelier(AtelierOutcome::Committed { state, .. })) => {
                Ok(Some(state))
            }
            Ok(GemBuildOutcome::Atelier(AtelierOutcome::AlreadyCommitted { .. })) => self
                .states
                .atelier_sessions
                .lock()
                .map_err(|_| Error::Unavailable(crate::durability::DurabilityError::Unavailable))
                .map(|states| states.get(&fence.game_session_id).cloned().flatten()),
            Ok(GemBuildOutcome::Atelier(AtelierOutcome::Refused(_)))
            | Err(Error::MissingProgressionState) => Ok(None),
            Ok(_) => Err(Error::InvalidInput),
            Err(error) => Err(error),
        }
    }

    /// Runtime Gem Atelier entry point.
    ///
    /// All player-facing Atelier and vessel commands must enter here rather than calling a
    /// durability writer directly. The entry resolves the current session fence, serializes the
    /// Character revision, and refreshes both projections only after the atomic writer returns.
    pub async fn execute_gem_atelier(
        &self,
        session: crate::foundation::GameSessionId,
        command: GemBuildCommand<'_>,
    ) -> Result<GemBuildOutcome, crate::durability::character_progression::CharacterProgressionError>
    {
        self.commit_gem_build(session, command).await
    }

    pub async fn commit_gem_build(
        &self,
        session: crate::foundation::GameSessionId,
        command: GemBuildCommand<'_>,
    ) -> Result<GemBuildOutcome, crate::durability::character_progression::CharacterProgressionError>
    {
        let result = self
            .commit_gem_build_at(session, command, false, None, None)
            .await;
        self.finish_gem_build(session, result).await
    }
}

pub fn project_atelier_board(
    state: Option<&AtelierState>,
    refused: bool,
    query: bool,
) -> Option<oteryn_protocol_oteryn::atelier::AtelierReply> {
    use oteryn_protocol_oteryn::atelier as wire;
    let Some(state) = state else {
        return Some(wire::AtelierReply {
            refused: true,
            revision: 0,
            gems: Vec::new(),
            grades: Vec::new(),
            quality_quotes: Vec::new(),
            grade_quotes: Vec::new(),
        });
    };
    let (quality_quotes, grade_quotes) = if query {
        atelier_price_quotes()?
    } else {
        // Mutation replies are immutable receipt projections. Current prices and
        // derived vessel flags come from a subsequent live query.
        (Vec::new(), Vec::new())
    };
    let grades = if query {
        crate::gameplay_transport::atelier::workshop::grades_for_query(state)?
    } else {
        state
            .grades
            .iter()
            .map(|(&(kind, mod_id), &grade)| wire::GradeView {
                kind: match kind {
                    oteryn_gameplay_progression::atelier::FragmentKind::Basic => 0,
                    oteryn_gameplay_progression::atelier::FragmentKind::Supreme => 1,
                },
                mod_id,
                grade,
            })
            .collect()
    };
    let legacy = oteryn_gameplay_progression::atelier::vessels::legacy_cells(
        &oteryn_gameplay_progression::atelier::vessels::from_state(state),
    );
    let gems = state
        .gems
        .values()
        .map(|gem| {
            // Gems have no domain. Capability 148 clients index their four vessel
            // cells by this field, so a gem in a legacy cell reports that cell. A gem
            // socketed beyond the four cells stays socketed but is shown unsocketed,
            // since the client refuses two socketed gems in one cell.
            let cell = legacy
                .iter()
                .position(|cell| *cell == Some(gem.id.to_be_bytes()))
                .and_then(|cell| u8::try_from(cell).ok());
            wire::GemView {
                id: gem.id.to_be_bytes(),
                quality: match gem.quality {
                    oteryn_gameplay_progression::atelier::GemQuality::Lesser => 0,
                    oteryn_gameplay_progression::atelier::GemQuality::Regular => 1,
                    oteryn_gameplay_progression::atelier::GemQuality::Greater => 2,
                },
                domain: cell.unwrap_or(0),
                locked: gem.locked,
                vessel: cell.is_some(),
                modifiers: gem.mods.clone(),
            }
        })
        .collect();
    Some(wire::AtelierReply {
        refused,
        revision: state.revision,
        gems,
        grades,
        quality_quotes,
        grade_quotes,
    })
}

pub fn atelier_price_quotes() -> Option<(
    Vec<oteryn_protocol_oteryn::atelier::QualityQuote>,
    Vec<oteryn_protocol_oteryn::atelier::GradeQuote>,
)> {
    use oteryn_gameplay_progression::atelier::GemQuality;
    use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
    use oteryn_protocol_oteryn::atelier::GradeQuote;
    use oteryn_protocol_oteryn::atelier::QualityQuote;
    let data = WheelGemData::embedded().ok()?;
    let catalogue = &data.gems()["catalogue"];
    let atelier = &catalogue["atelier"];
    let mut qualities = Vec::with_capacity(3);
    for (quality, key, kind) in [
        (0, "lesser", GemQuality::Lesser),
        (1, "regular", GemQuality::Regular),
        (2, "greater", GemQuality::Greater),
    ] {
        let (fragment_min, fragment_max) = kind.revealed_fragment_yield();
        qualities.push(QualityQuote {
            quality,
            reveal_gold: atelier["fees"]["reveal"][key].as_u64()?,
            switch_gold: atelier["fees"]["switch_domain"][key].as_u64()?,
            fragment_kind: match atelier["fragment_yields"][key]["fragment"].as_str()? {
                "basic" => 0,
                "supreme" => 1,
                _ => return None,
            },
            fragment_min,
            fragment_max,
        });
    }
    let mut grades = Vec::with_capacity(6);
    for grade in 1..=3 {
        for (kind, key) in [(0, "basic"), (1, "supreme")] {
            let cost = &catalogue["grade_costs"][usize::from(grade - 1)][key];
            grades.push(GradeQuote {
                kind,
                grade,
                gold: cost["gold"].as_u64()?,
                fragments: u32::try_from(cost["fragments"].as_u64()?).ok()?,
            });
        }
    }
    Some((qualities, grades))
}

pub fn paid_wire_mutation(
    action: oteryn_protocol_oteryn::atelier::Mutation,
) -> Option<crate::durability::character_atelier::AtelierMutation> {
    use crate::durability::character_atelier::AtelierMutation;
    use oteryn_gameplay_progression::atelier::FragmentKind;
    use oteryn_gameplay_progression::atelier::GemQuality;
    use oteryn_protocol_oteryn::atelier::Mutation;
    Some(match action {
        Mutation::Reveal { quality } => AtelierMutation::Reveal {
            quality: match quality {
                0 => GemQuality::Lesser,
                1 => GemQuality::Regular,
                2 => GemQuality::Greater,
                _ => return None,
            },
        },
        Mutation::Dismantle { gem } => AtelierMutation::Dismantle { gem },
        Mutation::SwitchDomain { .. } => return None,
        Mutation::GradeUp { kind, mod_id } => AtelierMutation::GradeUp {
            kind: match kind {
                0 => FragmentKind::Basic,
                1 => FragmentKind::Supreme,
                _ => return None,
            },
            mod_id,
        },
    })
}

pub fn atelier_change_id(
    session: crate::foundation::GameSessionId,
    occurrence: [u8; 16],
    slot: u8,
) -> [u8; 16] {
    use sha2::Digest;
    use sha2::Sha256;
    let mut hash = Sha256::new();
    hash.update(b"oteryn:atelier:coin-change:v1");
    // An occurrence is Character-local; coin ItemInstance identities are global.
    hash.update(session.as_bytes());
    hash.update(occurrence);
    hash.update([slot]);
    let digest = hash.finalize();
    let mut id = occurrence;
    id[6..].copy_from_slice(&digest[..10]);
    id[6] = (id[6] & 15) | 0x70;
    id[8] = (id[8] & 63) | 0x80;
    id
}

pub fn atelier_wire_resources<'a>(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    runtime: &crate::foundation::ChannelRuntimeV1,
    backpack: Option<&crate::durability::item_transfer::CharacterBackpack>,
    content: &'a dyn crate::durability::item_loop_move::ItemLoopContent,
    session: crate::foundation::GameSessionId,
    request: &crate::durability::character_atelier::AtelierRequest<'_>,
    supply_stash: bool,
) -> Option<Box<crate::durability::character_atelier::AtelierResources<'a>>> {
    use crate::durability::character_atelier::AtelierMutation;
    use crate::durability::character_atelier::AtelierResources;
    use oteryn_gameplay_progression::atelier::FragmentKind;
    use oteryn_gameplay_progression::atelier::GemQuality;
    if matches!(
        request.mutation,
        AtelierMutation::SetLock { .. }
            | AtelierMutation::Initialize
            | AtelierMutation::ResolveReshape { .. }
    ) {
        return None;
    }
    let supreme = match request.mutation {
        AtelierMutation::GradeUp { kind, .. } => kind == FragmentKind::Supreme,
        // Mod Reshaping pays greater fragments only for the third position.
        AtelierMutation::Reshape { position, .. }
        | AtelierMutation::OfferReshape { position, .. } => position == 3,
        AtelierMutation::Dismantle { gem } => admission
            .states
            .atelier_sessions
            .lock()
            .ok()
            .and_then(|sessions| {
                sessions
                    .get(&session)
                    .and_then(Option::as_ref)
                    .and_then(|state| state.gems.get(&u128::from_be_bytes(gem)))
                    .map(|gem| gem.quality == GemQuality::Greater)
            })
            .unwrap_or(false),
        _ => false,
    };
    let key = if supreme {
        FRAGMENTS.supreme
    } else {
        FRAGMENTS.ordinary
    };
    let index =
        oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(
            runtime,
            admission.active_generation,
        )?;
    let coins = oteryn_gameplay_dispatch_core::gameplay_transport::charm_progression::fee_change(
        admission,
        runtime,
        backpack,
        [
            atelier_change_id(session, request.occurrence, 0),
            atelier_change_id(session, request.occurrence, 1),
        ],
    )?;
    Some(Box::new(AtelierResources {
        content,
        coins,
        fragment: crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: index.revision(key)?.into(),
        },
        supply_stash,
    }))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FragmentsContent {
    pub supreme: &'static str,
    pub ordinary: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static FRAGMENTS: std::sync::LazyLock<FragmentsContent> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/atelier-fragments.json"
    ))
    .expect("invalid items/atelier-fragments content")
});

#[test]
pub fn load_fragments_content() {
    assert!(!FRAGMENTS.supreme.is_empty());
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    pub async fn atelier_wire(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> AtelierWireReply {
        let reply = self.atelier_wire_once(admitted, kind, payload).await;
        if !matches!(reply, AtelierWireReply::StoredUnread) {
            return reply;
        }
        // The change is stored: its receipt gives the answer again, so a busy holder behind
        // the write never turns it into a refusal.
        let retry = AdmissionRetryBudget::for_command(self.root);
        while retry
            .retries_unavailable(AdmissionRefusal::Unavailable)
            .await
        {
            let reply = self.atelier_wire_once(admitted, kind, payload).await;
            if !matches!(
                reply,
                AtelierWireReply::StoredUnread | AtelierWireReply::Unavailable
            ) {
                return reply;
            }
        }
        AtelierWireReply::Unavailable
    }

    async fn atelier_wire_once(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
    ) -> AtelierWireReply {
        use oteryn_protocol_oteryn::atelier::v2 as wire;
        if (wire::COMMAND_TYPE_ATELIER_V2_QUERY..=wire::COMMAND_TYPE_ATELIER_V2_RESHAPE)
            .contains(&kind)
            || kind == wire::COMMAND_TYPE_RESOLVE_RESHAPE
        {
            match self.atelier_v2_wire(admitted, kind, payload).await {
                AtelierWireReply::RejectedWithDetail(_)
                    if !command_refusal_detail_selected(
                        &admitted.continuity.selected_capabilities.to_vec(),
                    ) =>
                {
                    AtelierWireReply::Rejected
                }
                reply => reply,
            }
        } else {
            match self
                .atelier_v1_wire(
                    admitted,
                    kind,
                    payload,
                    kind == oteryn_protocol_oteryn::atelier::COMMAND_TYPE_ATELIER_QUERY,
                )
                .await
            {
                AtelierWireReply::RejectedWithDetail(_) => AtelierWireReply::Rejected,
                AtelierWireReply::RefusedPayload(bytes, _) => AtelierWireReply::Payload(bytes),
                AtelierWireReply::RecordedRefusal(reply) => AtelierWireReply::Payload(reply.legacy),
                reply => reply,
            }
        }
    }

    pub async fn commit_gem_build_at(
        &self,
        session: crate::foundation::GameSessionId,
        command: GemBuildCommand<'_>,
        at_temple: bool,
        expected: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
        refusal: Option<RefusalDetail>,
    ) -> GemBuildAttempt {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        let ruleset = self.wheel_ruleset.as_ref().ok_or(Error::InvalidInput)?;
        let gate = self.premium_coordinator.ok_or(Error::InvalidInput)?;
        let initializing = matches!(
            &command,
            GemBuildCommand::Atelier(request) if matches!(
                request.mutation, crate::durability::character_atelier::AtelierMutation::Initialize
            )
        );
        #[cfg(any(test, feature = "test-support"))]
        let checkout = oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::hold(self.root, oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::Read::Fence);
        let fence = self.current_quest_fence_durable(session).await;
        #[cfg(any(test, feature = "test-support"))]
        oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::release(
            checkout,
        )
        .await;
        let fence = fence
            .map_err(|error| match error {
                crate::durability::DurabilityError::CommitRejected => Error::AuthorityRejected,
                error if error.is_holder_unavailable() => {
                    if expected.is_some() && !initializing {
                        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                    }
                    Error::Unavailable(error)
                }
                error if initializing => Error::Unavailable(error),
                _ => Error::AuthorityRejected,
            })?
            .ok_or(Error::AuthorityRejected)?;
        if expected.is_some_and(|expected| {
            expected.character_id != fence.character_id
                || expected.game_session_id != fence.game_session_id
                || expected.connection_generation != fence.connection_generation
                || expected.character_lease_generation != fence.character_lease_generation
                || expected.runtime_scope != fence.runtime_scope
                || expected.scope_ownership_generation != fence.scope_ownership_generation
        }) {
            return Err(Error::AuthorityRejected);
        }
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        // A failed or unknown commit must not leave a usable stale actor projection.
        self.states
            .wheel_sessions
            .lock()
            .map_err(|_| Error::InvalidInput)?
            .insert(session, None);
        self.states
            .atelier_sessions
            .lock()
            .map_err(|_| Error::InvalidInput)?
            .insert(session, None);
        // The durable writer invokes this only after its locked receipt lookup.
        // Keep the first decision across the Character sequencer's revision retry;
        // the leaf gate lock is released before any database or owner await.
        let admitted = std::sync::OnceLock::new();
        let admit = || {
            *admitted.get_or_init(|| {
                self.states.world_gate.lock().is_ok_and(|mut gate| {
                    gate.admit_wheel_mutation(
                        session,
                        std::time::Duration::from_micros(self.owner_now().get()),
                    )
                })
            })
        };
        let encode_atelier = |read, reason| {
            crate::gameplay_transport::atelier::v2::encode_atelier_refusal(
                read,
                ruleset,
                at_temple,
                refusal.unwrap_or_else(|| {
                    crate::gameplay_transport::atelier::v2::atelier_refusal(reason)
                }),
            )
        };
        let encode_vessel = |read| {
            crate::gameplay_transport::atelier::v2::encode_vessel_refusal(read, ruleset, at_temple)
        };
        let outcome = match command {
            GemBuildCommand::Atelier(request) => slot
                .atelier_with_admission(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                    request,
                    std::sync::Arc::clone(ruleset),
                    gate,
                    &admit,
                    expected.map(|_| &encode_atelier as &EncodeAtelierRefusal<'_>),
                )
                .await
                .map(GemBuildOutcome::Atelier),
            GemBuildCommand::Wheel(request) => slot
                .commit_wheel_with_admission(
                    self.root,
                    self.character,
                    self.holder,
                    fence,
                    *request,
                    std::sync::Arc::clone(ruleset),
                    crate::durability::character_wheel::WheelChangeFacts { at_temple },
                    gate,
                    &admit,
                    expected.map(|_| &encode_vessel as &EncodeVesselRefusal<'_>),
                )
                .await
                .map(|outcome| GemBuildOutcome::Wheel(Box::new(outcome))),
        };
        if let Err(Error::Unavailable(error)) = &outcome
            && error.is_holder_unavailable()
            && expected.is_some()
            && !initializing
            && admitted.get().is_none()
        {
            oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(error);
        }
        Ok((fence.character_id, outcome))
    }

    pub async fn finish_gem_build(
        &self,
        session: crate::foundation::GameSessionId,
        result: GemBuildAttempt,
    ) -> Result<GemBuildOutcome, crate::durability::character_progression::CharacterProgressionError>
    {
        // An outer error refused before the writer invalidated the projections.
        let (character, outcome) = result?;
        // Refresh even when the writer rejected the request. A reload failure
        // leaves the invalidated projections unavailable and is returned, so no
        // caller refreshes vitals from a missing Wheel projection.
        self.reload_gem_build_projection(session, character).await?;
        outcome
    }
}
