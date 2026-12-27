//! Native dispatch boundary for Gem Atelier/Fragment Workshop commands.
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, command_refusal_detail_selected};

use crate::durability::character_atelier::EncodeAtelierRefusal;
use crate::durability::character_wheel::EncodeVesselRefusal;

#[path = "atelier/resources.rs"]
mod resources;
#[path = "atelier/v2.rs"]
mod v2;
#[path = "atelier/workshop.rs"]
mod workshop;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::atelier::dispatch_atelier;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::GemBuildAttempt;
pub use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::{
    AtelierWireReply, GemBuildCommand, GemBuildOutcome,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_items::gameplay_transport::atelier::{
    atelier_change_id, atelier_price_quotes,
};
pub use oteryn_gameplay_progression::atelier::{
    AtelierAction, AtelierCommit, AtelierRefusal, AtelierState,
};

#[cfg(test)]
pub(super) mod checkout_probe {
    use crate::durability::{DurabilityRoot, IssuedSemanticPass};

    pub(in  crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::BUSY;
    pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::Read;
    pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::atelier::checkout_probe::{beside, hold, release};
}

impl super::ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn atelier_wire(
        &self,
        admitted: super::connection::AdmittedSession,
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

    async fn atelier_v1_wire(
        &self,
        admitted: super::connection::AdmittedSession,
        kind: u32,
        payload: &[u8],
        refresh: bool,
    ) -> AtelierWireReply {
        self.items()
            .atelier_v1_wire(admitted, kind, payload, refresh)
            .await
    }

    /// Mod Reshaping reads the Supply Stash through a hireling only where the stash owner
    /// already grants it: the current Steward hireling serving this session's open stash.
    pub(super) async fn reshape_hireling_stash(
        &self,
        actor: Option<crate::foundation::ExactActorRef>,
        game_session_id: crate::foundation::GameSessionId,
        item_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    ) -> bool {
        let Some(actor) = actor else {
            return false;
        };
        let command = super::connection::UseCommand {
            game_session_id,
            command_id: 0,
            item_fence,
        };
        super::npc_command::hireling_services::stash_access(self, actor, command)
            .await
            .is_ok_and(|access| access.is_some())
    }

    pub(super) async fn initialize_atelier_session(
        &self,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    ) -> Result<
        Option<AtelierState>,
        crate::durability::character_progression::CharacterProgressionError,
    > {
        self.items().initialize_atelier_session(fence).await
    }

    #[cfg(test)]
    pub async fn execute_gem_atelier(
        &self,
        session: crate::foundation::GameSessionId,
        command: GemBuildCommand<'_>,
    ) -> Result<GemBuildOutcome, crate::durability::character_progression::CharacterProgressionError>
    {
        self.items().execute_gem_atelier(session, command).await
    }

    pub(super) async fn commit_gem_build_at(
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
        #[cfg(test)]
        let checkout = checkout_probe::hold(self.root, checkout_probe::Read::Fence);
        let fence = self.current_quest_fence_durable(session).await;
        #[cfg(test)]
        checkout_probe::release(checkout).await;
        let fence = fence
            .map_err(|error| match error {
                crate::durability::DurabilityError::CommitRejected => Error::AuthorityRejected,
                error if error.is_holder_unavailable() => {
                    if expected.is_some() && !initializing {
                        super::command_write::record_prewrite_read_error(&error);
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
            v2::encode_atelier_refusal(
                read,
                ruleset,
                at_temple,
                refusal.unwrap_or_else(|| v2::atelier_refusal(reason)),
            )
        };
        let encode_vessel = |read| v2::encode_vessel_refusal(read, ruleset, at_temple);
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
            super::command_write::record_prewrite_read_error(error);
        }
        Ok((fence.character_id, outcome))
    }

    pub(super) async fn finish_gem_build(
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

    async fn reload_gem_build_projection(
        &self,
        session: crate::foundation::GameSessionId,
        character: crate::domain::CharacterId,
    ) -> Result<(), crate::durability::character_progression::CharacterProgressionError> {
        use crate::durability::character_progression::CharacterProgressionError as Error;
        // Refresh current committed rows after the caller releases the spell lane.
        // A projection checkout never reissues the mutation or marks it as prewrite.
        let retry = super::AdmissionRetryBudget::for_command(self.root);
        let (allocation, atelier, _slot) = loop {
            let slot = self.revision_sequencer.acquire(character).await;
            #[cfg(test)]
            let checkout =
                checkout_probe::hold(self.root, checkout_probe::Read::GemBuildProjection);
            let read = self.root.read_character_gem_build(
                self.character,
                character,
                std::sync::Arc::clone(self.wheel_ruleset.as_ref().ok_or(Error::InvalidInput)?),
            );
            #[cfg(test)]
            let read = checkout_probe::beside(checkout, read);
            let result = read.await;
            match result {
                Ok((allocation, atelier)) => break (allocation, atelier, slot),
                Err(Error::Unavailable(error)) if error.is_holder_unavailable() => {
                    drop(slot);
                    if !retry.retries_holder_until_deadline().await {
                        return Err(Error::Unavailable(
                            crate::durability::DurabilityError::Unavailable,
                        ));
                    }
                }
                Err(_) => {
                    return Err(Error::Unavailable(
                        crate::durability::DurabilityError::Unavailable,
                    ));
                }
            }
        };
        self.states
            .atelier_sessions
            .lock()
            .map_err(|_| Error::Unavailable(crate::durability::DurabilityError::Unavailable))?
            .insert(session, atelier);
        self.states
            .wheel_sessions
            .lock()
            .map_err(|_| Error::Unavailable(crate::durability::DurabilityError::Unavailable))?
            .insert(session, Some(allocation));
        Ok(())
    }
}

macro_rules! authority_methods {
    () => {
        fn atelier_command(&self, _admitted: $crate::gameplay_transport::connection::AdmittedSession, _kind: u32, _payload: &[u8]) -> impl std::future::Future<Output = $crate::gameplay_transport::atelier::AtelierWireReply> {
            async { $crate::gameplay_transport::atelier::AtelierWireReply::Rejected }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn atelier_command(
            &self,
            admitted: connection::AdmittedSession,
            kind: u32,
            payload: &[u8],
        ) -> atelier::AtelierWireReply {
            self.atelier_wire(admitted, kind, payload).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::unwrap_used, reason = "test fixtures")]
mod tests {
    use super::*;
    use oteryn_gameplay_progression::atelier::{FragmentKind, GemQuality};

    fn funded_state() -> AtelierState {
        AtelierState {
            vocation: "elite_knight".to_owned(),
            gold: 100_000_000,
            ..AtelierState::default()
        }
    }

    fn apply(state: &mut AtelierState, action: AtelierAction) -> AtelierCommit {
        dispatch_atelier(state, state.revision, action).unwrap()
    }

    #[test]
    fn atelier_change_identity_binds_the_server_session_and_output_slot() {
        let mut session_id = [1; 16];
        session_id[6] = 0x70;
        session_id[8] = 0x80;
        let session = crate::foundation::GameSessionId::decode(&session_id).unwrap();
        session_id[15] = 2;
        let other = crate::foundation::GameSessionId::decode(&session_id).unwrap();
        let occurrence = [7; 16];
        let first = atelier_change_id(session, occurrence, 0);
        assert_eq!(first, atelier_change_id(session, occurrence, 0));
        assert_ne!(first, atelier_change_id(session, occurrence, 1));
        assert_ne!(first, atelier_change_id(other, occurrence, 0));
        assert_eq!(first[6] >> 4, 7);
        assert_eq!(first[8] >> 6, 2);
    }

    #[test]
    fn atelier_quotes_use_the_writer_catalogue_and_crystal_fragment_bounds() {
        let (qualities, grades) = atelier_price_quotes().unwrap();
        assert_eq!(
            qualities
                .iter()
                .map(|quote| quote.reveal_gold)
                .collect::<Vec<_>>(),
            vec![125_000, 1_000_000, 6_000_000]
        );
        assert_eq!(
            qualities
                .iter()
                .map(|quote| quote.switch_gold)
                .collect::<Vec<_>>(),
            vec![125_000, 250_000, 500_000]
        );
        assert_eq!(
            qualities
                .iter()
                .map(|quote| (quote.fragment_min, quote.fragment_max))
                .collect::<Vec<_>>(),
            vec![(1, 5), (2, 10), (1, 5)]
        );
        assert_eq!(
            grades
                .iter()
                .map(|quote| (quote.kind, quote.grade, quote.gold, quote.fragments))
                .collect::<Vec<_>>(),
            vec![
                (0, 1, 2_000_000, 5),
                (1, 1, 5_000_000, 5),
                (0, 2, 5_000_000, 15),
                (1, 2, 12_000_000, 15),
                (0, 3, 30_000_000, 30),
                (1, 3, 75_000_000, 30)
            ]
        );
    }

    fn reveal(state: &mut AtelierState, id: u128, quality: GemQuality, mods: Vec<u16>) {
        apply(state, AtelierAction::Drop { quality });
        apply(state, AtelierAction::Reveal { id, quality, mods });
    }

    fn refused(state: &mut AtelierState, action: AtelierAction, expected: AtelierRefusal) {
        let before = state.clone();
        assert_eq!(
            dispatch_atelier(state, state.revision, action),
            Err(expected)
        );
        assert_eq!(
            *state, before,
            "refusals must preserve every balance and revision"
        );
    }

    #[test]
    fn atelier_reveal_checks_vocation_positions_compatibility_and_exact_fees() {
        let mut state = funded_state();
        for (id, quality, mods, fee) in [
            (1, GemQuality::Lesser, vec![3], 125_000),
            (2, GemQuality::Regular, vec![3, 1], 1_000_000),
            (3, GemQuality::Greater, vec![3, 1, 0], 6_000_000),
        ] {
            let gold = state.gold;
            reveal(&mut state, id, quality, mods);
            assert_eq!(state.gold, gold - fee);
            assert_eq!(state.unrevealed[&quality], 0);
        }
        apply(
            &mut state,
            AtelierAction::Drop {
                quality: GemQuality::Greater,
            },
        );
        for mods in [
            vec![0, 1, 0],
            vec![3, 3, 0],
            vec![3, 30, 0],
            vec![3, 1, 93],
            vec![3],
        ] {
            refused(
                &mut state,
                AtelierAction::Reveal {
                    id: 4,
                    quality: GemQuality::Greater,
                    mods,
                },
                AtelierRefusal::InvalidDraw,
            );
        }
        state.gold = 5_999_999;
        refused(
            &mut state,
            AtelierAction::Reveal {
                id: 4,
                quality: GemQuality::Greater,
                mods: vec![3, 1, 0],
            },
            AtelierRefusal::InsufficientGold,
        );
    }

    #[test]
    fn atelier_gems_of_one_quality_socket_together_and_remove_releases_the_vessel() {
        // Slot occupancy and quality belong to the Gem Vessel owner; gems have no domain.
        let mut state = funded_state();
        reveal(&mut state, 1, GemQuality::Lesser, vec![3]);
        reveal(&mut state, 2, GemQuality::Lesser, vec![3]);
        apply(&mut state, AtelierAction::Socket { id: 1 });
        apply(&mut state, AtelierAction::Socket { id: 2 });
        refused(
            &mut state,
            AtelierAction::Socket { id: 2 },
            AtelierRefusal::AlreadySocketed,
        );
        apply(&mut state, AtelierAction::Remove { id: 1 });
        assert!(!state.gems[&1].vessel);
        assert!(state.gems[&2].vessel);
    }

    #[test]
    fn atelier_lock_and_dismantle_ranges_guards() {
        let mut state = funded_state();
        reveal(&mut state, 1, GemQuality::Regular, vec![3, 1]);
        apply(
            &mut state,
            AtelierAction::Lock {
                id: 1,
                locked: true,
            },
        );
        refused(
            &mut state,
            AtelierAction::Dismantle {
                id: 1,
                yield_amount: 2,
            },
            AtelierRefusal::Locked,
        );
        apply(
            &mut state,
            AtelierAction::Lock {
                id: 1,
                locked: false,
            },
        );
        reveal(&mut state, 2, GemQuality::Lesser, vec![3]);
        // Crystal 201189f player_wheel.cpp:1311-1312: Regular yields 2..=10.
        for yield_amount in [1, 11] {
            refused(
                &mut state,
                AtelierAction::Dismantle {
                    id: 1,
                    yield_amount,
                },
                AtelierRefusal::InvalidDraw,
            );
        }
        apply(
            &mut state,
            AtelierAction::Dismantle {
                id: 1,
                yield_amount: 10,
            },
        );
        assert_eq!(state.fragments[&FragmentKind::Basic], 10);
        assert!(!state.gems.contains_key(&1));
    }

    #[test]
    fn atelier_grade_catalogue_costs_revisions_and_json_reload() {
        let mut state = funded_state();
        reveal(&mut state, u128::MAX, GemQuality::Regular, vec![3, 1]);
        for (kind, mod_id) in [(FragmentKind::Basic, 32), (FragmentKind::Supreme, 93)] {
            refused(
                &mut state,
                AtelierAction::GradeUp { kind, mod_id },
                AtelierRefusal::InvalidDraw,
            );
        }
        refused(
            &mut state,
            AtelierAction::GradeUp {
                kind: FragmentKind::Basic,
                mod_id: 3,
            },
            AtelierRefusal::InsufficientFragments,
        );
        state.fragments.insert(FragmentKind::Basic, 50);
        for (gold, fragments, points) in
            [(2_000_000, 5, 0), (5_000_000, 15, 0), (30_000_000, 30, 1)]
        {
            let before = state.clone();
            let outcome = apply(
                &mut state,
                AtelierAction::GradeUp {
                    kind: FragmentKind::Basic,
                    mod_id: 3,
                },
            );
            assert_eq!(state.gold, before.gold - gold);
            assert_eq!(
                state.fragments[&FragmentKind::Basic],
                before.fragments[&FragmentKind::Basic] - fragments
            );
            assert_eq!(outcome.promotion_points, points);
            let stored = serde_json::to_value(&state).unwrap();
            assert_eq!(
                serde_json::from_value::<AtelierState>(stored).unwrap(),
                state
            );
        }
        refused(
            &mut state,
            AtelierAction::GradeUp {
                kind: FragmentKind::Basic,
                mod_id: 3,
            },
            AtelierRefusal::MaxGrade,
        );
        state.grade_ruleset_revision = Some("old-ruleset".to_owned());
        refused(
            &mut state,
            AtelierAction::GradeUp {
                kind: FragmentKind::Basic,
                mod_id: 3,
            },
            AtelierRefusal::RulesetMigrationPending,
        );
        assert_eq!(
            apply(
                &mut state,
                AtelierAction::Drop {
                    quality: GemQuality::Lesser
                }
            )
            .promotion_points,
            0
        );
    }

    #[test]
    fn atelier_overflow_stale_revision_and_noncurrent_gems_preserve_state() {
        let mut state = funded_state();
        reveal(&mut state, 1, GemQuality::Lesser, vec![3]);
        let before = state.clone();
        assert_eq!(
            dispatch_atelier(&mut state, 0, AtelierAction::Socket { id: 1 }),
            Err(AtelierRefusal::StaleRevision)
        );
        assert_eq!(state, before);
        state.gems.get_mut(&1).unwrap().ruleset_revision = "old-ruleset".to_owned();
        for action in [
            AtelierAction::Socket { id: 1 },
            AtelierAction::Lock {
                id: 1,
                locked: true,
            },
            AtelierAction::Remove { id: 1 },
            AtelierAction::Dismantle {
                id: 1,
                yield_amount: 1,
            },
        ] {
            refused(&mut state, action, AtelierRefusal::RulesetMigrationPending);
        }
        state.revision = u64::MAX;
        refused(
            &mut state,
            AtelierAction::Drop {
                quality: GemQuality::Lesser,
            },
            AtelierRefusal::InvalidDraw,
        );
        state.revision = 0;
        state.unrevealed.insert(GemQuality::Lesser, u32::MAX);
        refused(
            &mut state,
            AtelierAction::Drop {
                quality: GemQuality::Lesser,
            },
            AtelierRefusal::InvalidDraw,
        );
    }

    #[test]
    fn atelier_storage_cap_fragment_overflow_and_invalid_grade_json() {
        let mut state = funded_state();
        reveal(&mut state, 1, GemQuality::Lesser, vec![3]);
        let template = state.gems[&1].clone();
        for id in 2..=225 {
            let mut gem = template.clone();
            gem.id = id;
            state.gems.insert(id, gem);
        }
        apply(
            &mut state,
            AtelierAction::Drop {
                quality: GemQuality::Lesser,
            },
        );
        refused(
            &mut state,
            AtelierAction::Reveal {
                id: 226,
                quality: GemQuality::Lesser,
                mods: vec![3],
            },
            AtelierRefusal::Full,
        );
        state.fragments.insert(FragmentKind::Basic, u32::MAX);
        refused(
            &mut state,
            AtelierAction::Dismantle {
                id: 1,
                yield_amount: 1,
            },
            AtelierRefusal::InvalidDraw,
        );
        let mut json = serde_json::to_value(&state).unwrap();
        json["grades"] = serde_json::json!([[["Basic", 3], 4]]);
        assert!(serde_json::from_value::<AtelierState>(json.clone()).is_err());
        json["grades"] = serde_json::json!([[["Basic", 3], 1], [["Basic", 3], 2]]);
        assert!(serde_json::from_value::<AtelierState>(json).is_err());
    }

    #[test]
    fn real_dispatch_reveals_sockets_dismantles_and_grades_without_partial_refusals() {
        let mut state = AtelierState {
            gold: 100_000_000,
            vocation: "elite_knight".to_owned(),
            ..AtelierState::default()
        };
        dispatch_atelier(
            &mut state,
            0,
            AtelierAction::Drop {
                quality: GemQuality::Greater,
            },
        )
        .unwrap();
        dispatch_atelier(
            &mut state,
            1,
            AtelierAction::Reveal {
                id: 1,
                quality: GemQuality::Greater,
                mods: vec![3, 1, 0],
            },
        )
        .unwrap();
        dispatch_atelier(&mut state, 2, AtelierAction::Socket { id: 1 }).unwrap();
        let before = state.clone();
        assert_eq!(
            dispatch_atelier(
                &mut state,
                3,
                AtelierAction::Dismantle {
                    id: 1,
                    yield_amount: 3
                }
            ),
            Err(AtelierRefusal::InVessel)
        );
        assert_eq!(state, before);
        dispatch_atelier(&mut state, 3, AtelierAction::Remove { id: 1 }).unwrap();
        dispatch_atelier(
            &mut state,
            4,
            AtelierAction::Drop {
                quality: GemQuality::Lesser,
            },
        )
        .unwrap();
        dispatch_atelier(
            &mut state,
            5,
            AtelierAction::Reveal {
                id: 2,
                quality: GemQuality::Lesser,
                mods: vec![3],
            },
        )
        .unwrap();
        dispatch_atelier(
            &mut state,
            6,
            AtelierAction::Dismantle {
                id: 1,
                yield_amount: 3,
            },
        )
        .unwrap();
        state.fragments.insert(FragmentKind::Basic, 50);
        for expected in 7..10 {
            dispatch_atelier(
                &mut state,
                expected,
                AtelierAction::GradeUp {
                    kind: FragmentKind::Basic,
                    mod_id: 0,
                },
            )
            .unwrap();
        }
        assert_eq!(state.grades[&(FragmentKind::Basic, 0)], 3);
    }
}
