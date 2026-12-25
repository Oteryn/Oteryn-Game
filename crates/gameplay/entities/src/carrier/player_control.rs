use super::*;

/// Evidence minted only by a current runtime owner after inspecting every slot.
/// It cannot be constructed from a durable session record or a kick request.
#[derive(Debug)]
pub struct RuntimeSessionAbsence {
    pub(super) session: GameSessionId,
    pub(super) scope: RuntimeScopeRefV1,
    pub(super) generation: u64,
}
impl RuntimeSessionAbsence {
    pub const fn session(&self) -> GameSessionId {
        self.session
    }
    pub const fn scope(&self) -> RuntimeScopeRefV1 {
        self.scope
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
}

impl ChannelRuntimeV1 {
    /// Facts of the committed player actor bound to exactly this GameSession.
    pub fn player_control_facts(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Result<PlayerControlFacts, CarrierError> {
        let control_loss =
            self.carrier
                .player_control_loss(&self.continuity, actor.0, game_session_id)?;
        Ok(PlayerControlFacts {
            placement_identity: actor.placement_identity(),
            placement_revision: actor.0.actor_local_generation.0,
            control_loss,
        })
    }
    /// A2: the current bound lease of `actor`'s player slot held by `game_session_id`, read
    /// without a write (ATTACK-1b Charm hooks). Same checks as the commit-time read.
    pub fn bound_attacker_lease(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Result<CharacterLease, CarrierError> {
        self.carrier
            .bound_attacker_lease(&self.continuity, actor.0, game_session_id)
    }
    /// Compare a projection's lease with its committed player slot. An in-flight
    /// write fence preserves this identity. Writes still require an unfenced lease.
    pub fn player_slot_matches_lease(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        lease: CharacterLease,
    ) -> bool {
        if self.owner_fence().is_err() {
            return false;
        }
        let Ok(index) = self
            .carrier
            .player_slot_index(&self.continuity, actor.0, game_session_id)
        else {
            return false;
        };
        self.carrier
            .attacker_authority(index, actor.0.actor_local_generation.0)
            .is_some_and(|authority| authority.lease == Some(lease))
    }
    /// Non-combat callbacks can use a durable gameplay fence before a combat lease
    /// is installed. A superseded session or pending write fence is always an error.
    pub fn unfenced_player_lease(
        &self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
    ) -> Result<Option<CharacterLease>, CarrierError> {
        self.carrier
            .unfenced_player_lease(&self.continuity, actor.0, game_session_id)
    }
    /// Read the lease of a physically present player, including reconnect grace.
    /// This is roster evidence. Damage writes still require an unfenced attacker.
    pub fn present_player_lease(
        &self,
        actor: ExactActorRef,
    ) -> Result<(GameSessionId, CharacterLease), CarrierError> {
        self.owner_fence()?;
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let Slot::Occupied {
            generation,
            game_session_id: Some(session),
            committed: true,
            position: Some(_),
            lifecycle,
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(CarrierError::SupersededAttackerSession);
        };
        if *generation != actor.0.actor_local_generation.0 {
            return Err(CarrierError::StaleActorGeneration);
        }
        let authority = self
            .carrier
            .attacker_authority(index, *generation)
            .ok_or(CarrierError::SupersededAttackerSession)?;
        if authority.fence.is_some()
            && authority.fence
                != lifecycle
                    .control_loss
                    .map(|mark| WriteFenceToken::ControlLoss(mark.epoch))
        {
            return Err(CarrierError::SupersededAttackerSession);
        }
        let lease = authority
            .lease
            .ok_or(CarrierError::SupersededAttackerSession)?;
        Ok((*session, lease))
    }
    /// Mirror one committed durable control loss onto the still-present player actor.
    /// Recording the identical decision again is a no-op; a different one conflicts.
    pub fn record_control_loss(
        &mut self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        mark: ControlLossMark,
    ) -> Result<(), CarrierError> {
        self.carrier
            .record_player_control_loss(&self.continuity, actor.0, game_session_id, mark)
    }
    /// Clear the exact recorded loss once the durable same-session recovery committed:
    /// the still-present actor is controlled again. Idempotent when already restored; a
    /// different recorded epoch is a conflict.
    pub fn restore_control(
        &mut self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        epoch: u64,
    ) -> Result<(), CarrierError> {
        self.carrier
            .restore_player_control(&self.continuity, actor.0, game_session_id, epoch)
    }
    /// The grace-expiry token of a control-loss epoch.
    pub const fn grace_expiry_fence(epoch: u64) -> WriteFenceToken {
        WriteFenceToken::ControlLoss(epoch)
    }
    /// The token of a transition id from [`Self::mint_transition_fence`].
    pub const fn transition_fence(id: u64) -> WriteFenceToken {
        WriteFenceToken::Transition(id)
    }
    /// A fresh transition id for a transition other than grace expiry.
    pub fn mint_transition_fence(&mut self) -> Result<u64, CarrierError> {
        let next = self
            .carrier
            .fence_transitions
            .checked_add(1)
            .ok_or(CarrierError::CapacityArithmeticOverflow)?;
        self.carrier.fence_transitions = next;
        Ok(next)
    }
    /// CHARM-DESC-FENCE-LEASE step (a): fence the slot's damage writes for `game_session_id`,
    /// before the durable transition. A grace-expiry token needs the slot's control-loss mark of
    /// that epoch. One transition per session: another token is `WriteFenceBusy`.
    pub fn fence_player_writes(
        &mut self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        token: WriteFenceToken,
    ) -> Result<WriteFenceSet, CarrierError> {
        self.carrier
            .fence_player_writes(&self.continuity, actor.0, game_session_id, token)
    }
    /// Step (c) for a durable outcome that left the session holding the lease: lift the fence
    /// with its exact token. Any other token is a no-op; returns whether the fence was lifted.
    pub fn lift_player_fence(
        &mut self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        token: WriteFenceToken,
    ) -> Result<bool, CarrierError> {
        self.carrier
            .lift_player_fence(&self.continuity, actor.0, game_session_id, token)
    }
    /// D295 item 4: the post-grace in-place rebind. One operation detaches the terminal session,
    /// drops its fence and control-loss mark, and binds the newly authorized session and its
    /// newer lease of the same Character. The actor reference is unchanged.
    #[allow(
        dead_code,
        reason = "the post-grace takeover is not composed into the transport yet"
    )]
    pub fn rebind_player_session(
        &mut self,
        actor: ExactActorRef,
        terminal: GameSessionId,
        successor: GameSessionId,
        lease: CharacterLease,
    ) -> Result<(), CarrierError> {
        self.carrier
            .rebind_player_session(&self.continuity, actor.0, terminal, successor, lease)
    }
    /// FND-04B §22: bind a reconstructed slot of a same-session continuation only after its
    /// durable reconcile. Terminal or unprovable refuses and leaves the slot unbound, so no
    /// damage write is admitted for the session.
    #[allow(
        dead_code,
        reason = "process-replacement continuation is not composed yet; the carrier gate is"
    )]
    pub fn bind_continuation(
        &mut self,
        actor: ExactActorRef,
        game_session_id: GameSessionId,
        reconcile: ContinuationReconcile,
    ) -> Result<(), CarrierError> {
        self.carrier
            .bind_continuation(&self.continuity, actor.0, game_session_id, reconcile)
    }
    /// Current physical player census, including grace actors and actors whose
    /// position has not been installed yet. Session projections use this to
    /// prove complete coverage without treating an absent observation as idle.
    pub fn current_player_session_count(&self) -> Result<usize, CarrierError> {
        self.owner_fence()?;
        Ok(self
            .carrier
            .slots
            .player_slots()
            .filter(|(_, slot)| {
                matches!(
                    slot,
                    Slot::Occupied {
                        game_session_id: Some(_),
                        committed: true,
                        ..
                    }
                )
            })
            .count())
    }

    /// Exact all-slot absence check for terminal-session reconciliation. Pending,
    /// positionless and control-loss slots count as present too.
    pub fn contains_player_session(&self, session: GameSessionId) -> Result<bool, CarrierError> {
        self.owner_fence()?;
        Ok(self.carrier.slots.player_slots().any(|(_, slot)| {
            matches!(slot,
            Slot::Occupied { game_session_id: Some(current), .. } if *current == session)
        }))
    }

    pub fn prove_player_session_absent(
        &self,
        session: GameSessionId,
    ) -> Result<Option<RuntimeSessionAbsence>, CarrierError> {
        let fence = self.owner_fence()?;
        if self.contains_player_session(session)? {
            return Ok(None);
        }
        Ok(Some(RuntimeSessionAbsence {
            session,
            scope: self.binding.runtime_scope,
            generation: fence.generation().get(),
        }))
    }

    /// Test-only census: (committed player actors, pending player reservations).
    #[cfg(any(test, feature = "test-support"))]
    pub fn player_slot_counts(&self) -> (usize, usize) {
        self.carrier
            .slots
            .iter()
            .fold((0, 0), |(committed, pending), slot| match slot {
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    ..
                } => (committed + 1, pending),
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: false,
                    ..
                } => (committed, pending + 1),
                _ => (committed, pending),
            })
    }
    /// Test-only census: the position revisions of committed player actors that
    /// stand at the pinned start cell under the pinned context, ascending.
    #[cfg(any(test, feature = "test-support"))]
    pub fn entry_start_player_revisions(&self) -> Vec<u64> {
        let mut revisions: Vec<u64> = self
            .carrier
            .slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    position: Some(version),
                    ..
                } if version.position == self.content.entry_start()
                    && version.context == self.pinned_position_context() =>
                {
                    Some(version.revision)
                }
                _ => None,
            })
            .collect();
        revisions.sort_unstable();
        revisions
    }
    /// Test-only census: the recorded control-loss epochs of committed players, ascending.
    #[cfg(any(test, feature = "test-support"))]
    pub fn player_control_loss_epochs(&self) -> Vec<u64> {
        let mut epochs: Vec<u64> = self
            .carrier
            .slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    lifecycle,
                    ..
                } => lifecycle.control_loss.map(|mark| mark.epoch),
                _ => None,
            })
            .collect();
        epochs.sort_unstable();
        epochs
    }
    /// Test-only census: committed player actors positioned at the pinned
    /// start cell under the pinned context by one initialization (revision 1).
    #[cfg(any(test, feature = "test-support"))]
    pub fn players_positioned_at_entry_start(&self) -> usize {
        self.carrier
            .slots
            .iter()
            .filter(|slot| {
                matches!(slot, Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    position: Some(version),
                    ..
                } if version.position == self.content.entry_start()
                    && version.revision == 1
                    && version.context == self.pinned_position_context())
            })
            .count()
    }
}

impl ChannelActorCarrier {
    pub fn reserve_player(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        game_session_id: GameSessionId,
    ) -> Result<PlayerActorReservation, CarrierError> {
        let actor_ref = self.admit_inner(
            continuity,
            ActorState(0),
            Some(game_session_id),
            false,
            None,
            false,
        )?;
        Ok(PlayerActorReservation {
            game_session_id,
            actor_ref,
        })
    }
    pub fn commit_reserved_player(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        reservation: PlayerActorReservation,
    ) -> Result<ExactActorRef, CarrierError> {
        let index = self.validate_ref(continuity, reservation.actor_ref)?;
        // SPELL-LOCK-2 §1.3: a slot reserved by a pending spell batch refuses retryably.
        self.assert_slot_spell_unreserved(index)?;
        match &mut self.slots[index] {
            Slot::Occupied {
                generation,
                game_session_id: Some(game_session_id),
                committed,
                ..
            } if *generation == reservation.actor_ref.actor_local_generation.0
                && *game_session_id == reservation.game_session_id
                && !*committed =>
            {
                *committed = true;
                Ok(ExactActorRef(reservation.actor_ref))
            }
            _ => Err(CarrierError::PlayerReservationMismatch),
        }
    }
    pub(super) fn rollback_reserved_player(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        reservation: PlayerActorReservation,
    ) -> Result<(), CarrierError> {
        let index = self.validate_ref(continuity, reservation.actor_ref)?;
        match &self.slots[index] {
            Slot::Occupied {
                generation,
                game_session_id: Some(game_session_id),
                committed,
                ..
            } if *generation == reservation.actor_ref.actor_local_generation.0
                && *game_session_id == reservation.game_session_id
                && !*committed => {}
            _ => return Err(CarrierError::PlayerReservationMismatch),
        }
        self.remove(continuity, reservation.actor_ref).map(|_| ())
    }
    pub fn remove_terminal_player(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        game_session_id: GameSessionId,
        actor: ExactActorRef,
    ) -> Result<(), CarrierError> {
        let index = self.validate_ref(continuity, actor.0)?;
        match &self.slots[index] {
            Slot::Occupied {
                generation,
                game_session_id: Some(stored_session),
                committed,
                ..
            } if *generation == actor.0.actor_local_generation.0
                && *stored_session == game_session_id
                && *committed => {}
            _ => return Err(CarrierError::PlayerReservationMismatch),
        }
        self.remove(continuity, actor.0).map(|_| ())
    }
    pub(super) fn contains_committed_player(
        &self,
        continuity: &NamespaceContinuityGuard,
        game_session_id: GameSessionId,
        actor: ExactActorRef,
    ) -> bool {
        let Ok(index) = self.validate_ref(continuity, actor.0) else {
            return false;
        };
        matches!(
            &self.slots[index],
            Slot::Occupied {
                generation,
                game_session_id: Some(stored_session),
                committed: true,
                ..
            } if *generation == actor.0.actor_local_generation.0
                && *stored_session == game_session_id
        )
    }
    pub(super) fn player_slot_index(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
    ) -> Result<usize, CarrierError> {
        let index = self.validate_ref(continuity, actor_ref)?;
        match &self.slots[index] {
            Slot::Occupied {
                generation,
                game_session_id: Some(bound),
                committed: true,
                ..
            } if *generation == actor_ref.actor_local_generation.0 && *bound == game_session_id => {
                Ok(index)
            }
            Slot::Occupied { generation, .. } | Slot::CreatureOccupied { generation, .. }
                if *generation == actor_ref.actor_local_generation.0 =>
            {
                Err(CarrierError::PlayerReservationMismatch)
            }
            _ => Err(CarrierError::StaleActorGeneration),
        }
    }
    pub fn player_control_loss(
        &self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
    ) -> Result<Option<ControlLossMark>, CarrierError> {
        let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
        match &self.slots[index] {
            Slot::Occupied { lifecycle, .. } => Ok(lifecycle.control_loss),
            _ => Err(CarrierError::PlayerReservationMismatch),
        }
    }
    pub fn record_player_control_loss(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
        mark: ControlLossMark,
    ) -> Result<(), CarrierError> {
        if mark.epoch == 0 {
            return Err(CarrierError::ControlLossConflict);
        }
        let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
        self.record_player_control_loss_at(index, mark)
    }
    pub(super) fn record_player_control_loss_at(
        &mut self,
        index: usize,
        mark: ControlLossMark,
    ) -> Result<(), CarrierError> {
        if mark.epoch == 0 {
            return Err(CarrierError::ControlLossConflict);
        }
        self.assert_slot_spell_unreserved(index)?;
        match &mut self.slots[index] {
            Slot::Occupied { lifecycle, .. } => match lifecycle.control_loss {
                None => {
                    lifecycle.control_revision = lifecycle
                        .control_revision
                        .checked_add(1)
                        .ok_or(CarrierError::ControlLossConflict)?;
                    lifecycle.control_loss = Some(mark);
                    Ok(())
                }
                Some(existing) if existing == mark => Ok(()),
                _ => Err(CarrierError::ControlLossConflict),
            },
            _ => Err(CarrierError::ControlLossConflict),
        }
    }
    pub fn restore_player_control(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
        epoch: u64,
    ) -> Result<(), CarrierError> {
        let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
        self.restore_player_control_at(index, actor_ref.actor_local_generation.0, epoch)
    }
    pub(super) fn restore_player_control_at(
        &mut self,
        index: usize,
        generation: u64,
        epoch: u64,
    ) -> Result<(), CarrierError> {
        self.assert_slot_spell_unreserved(index)?;
        match &mut self.slots[index] {
            Slot::Occupied { lifecycle, .. } => match lifecycle.control_loss {
                Some(mark) if mark.epoch == epoch => {
                    lifecycle.clear_control_loss()?;
                    // CHARM-DESC-FENCE-LEASE §3 item 3: a resume lifts the fence of its epoch.
                    if let Some(entry) = self
                        .attackers
                        .iter_mut()
                        .find(|entry| entry.index == index && entry.generation == generation)
                        && entry.authority.fence == Some(WriteFenceToken::ControlLoss(epoch))
                    {
                        entry.authority.fence = None;
                    }
                    Ok(())
                }
                None => Ok(()),
                _ => Err(CarrierError::ControlLossConflict),
            },
            _ => Err(CarrierError::ControlLossConflict),
        }
    }
    pub(super) fn bound_attacker_lease(
        &self,
        continuity: &NamespaceContinuityGuard,
        attacker: ActorRef,
        game_session_id: GameSessionId,
    ) -> Result<CharacterLease, CarrierError> {
        self.unfenced_player_lease(continuity, attacker, game_session_id)?
            .ok_or(CarrierError::SupersededAttackerSession)
    }

    fn unfenced_player_lease(
        &self,
        continuity: &NamespaceContinuityGuard,
        attacker: ActorRef,
        game_session_id: GameSessionId,
    ) -> Result<Option<CharacterLease>, CarrierError> {
        let index =
            self.player_slot_index(continuity, attacker, game_session_id)
                .map_err(|error| match error {
                    CarrierError::PlayerReservationMismatch
                    | CarrierError::StaleActorGeneration => CarrierError::SupersededAttackerSession,
                    other => other,
                })?;
        let authority = self
            .attacker_authority(index, attacker.actor_local_generation.0)
            .unwrap_or_default();
        if authority.fence.is_some() {
            return Err(CarrierError::SupersededAttackerSession);
        }
        Ok(authority.lease)
    }
    pub(super) fn attacker_authority(
        &self,
        index: usize,
        generation: u64,
    ) -> Option<PlayerAttackerAuthority> {
        self.attackers
            .iter()
            .find(|entry| entry.index == index && entry.generation == generation)
            .map(|entry| entry.authority)
    }
    /// The authority entry of the committed player slot `actor_ref` bound to `game_session_id`,
    /// inserted empty when absent.
    fn attacker_authority_mut(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
    ) -> Result<&mut PlayerAttackerAuthority, CarrierError> {
        let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
        let generation = actor_ref.actor_local_generation.0;
        self.attacker_authority_at_mut(index, generation)
    }
    fn attacker_authority_at_mut(
        &mut self,
        index: usize,
        generation: u64,
    ) -> Result<&mut PlayerAttackerAuthority, CarrierError> {
        let at = match self.attackers.iter().position(|entry| entry.index == index) {
            Some(at) => {
                // A recycled slot's stale entry; `remove` normally prunes it first.
                if self.attackers[at].generation != generation {
                    self.attackers[at] = PlayerAttackerEntry {
                        index,
                        generation,
                        authority: PlayerAttackerAuthority::default(),
                    };
                }
                at
            }
            None => {
                self.attackers
                    .try_reserve(1)
                    .map_err(|_| CarrierError::AllocationFailed)?;
                self.attackers.push(PlayerAttackerEntry {
                    index,
                    generation,
                    authority: PlayerAttackerAuthority::default(),
                });
                self.attackers.len() - 1
            }
        };
        Ok(&mut self.attackers[at].authority)
    }
    test_support_pub! {
        fn bind_attacker_lease(
            &mut self,
            continuity: &NamespaceContinuityGuard,
            actor_ref: ActorRef,
            game_session_id: GameSessionId,
            lease: CharacterLease,
        ) -> Result<(), CarrierError> {
            let authority = self.attacker_authority_mut(continuity, actor_ref, game_session_id)?;
            match authority.lease {
                None => {
                    authority.lease = Some(lease);
                    Ok(())
                }
                Some(bound) if bound == lease => Ok(()),
                Some(_) => Err(CarrierError::AttackerBindingConflict),
            }
        }
    }
    test_support_pub! {
        fn fence_player_writes(
            &mut self,
            continuity: &NamespaceContinuityGuard,
            actor_ref: ActorRef,
            game_session_id: GameSessionId,
            token: WriteFenceToken,
        ) -> Result<WriteFenceSet, CarrierError> {
            let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
            self.fence_player_writes_at(index, actor_ref.actor_local_generation.0, token)
        }
    }
    test_support_pub! {
        fn lift_player_fence(
            &mut self,
            continuity: &NamespaceContinuityGuard,
            actor_ref: ActorRef,
            game_session_id: GameSessionId,
            token: WriteFenceToken,
        ) -> Result<bool, CarrierError> {
            let index = self.player_slot_index(continuity, actor_ref, game_session_id)?;
            self.lift_player_fence_at(index, actor_ref.actor_local_generation.0, token)
        }
    }
    pub(super) fn fence_player_writes_at(
        &mut self,
        index: usize,
        generation: u64,
        token: WriteFenceToken,
    ) -> Result<WriteFenceSet, CarrierError> {
        if let WriteFenceToken::ControlLoss(epoch) = token
            && !matches!(&self.slots[index], Slot::Occupied { lifecycle, .. }
                if lifecycle.control_loss.is_some_and(|mark| mark.epoch == epoch))
        {
            return Err(CarrierError::ControlLossConflict);
        }
        let authority = self.attacker_authority_at_mut(index, generation)?;
        match authority.fence {
            None => {
                authority.fence = Some(token);
                Ok(WriteFenceSet::Fenced)
            }
            Some(set) if set == token => Ok(WriteFenceSet::Joined),
            Some(_) => Err(CarrierError::WriteFenceBusy),
        }
    }
    pub(super) fn lift_player_fence_at(
        &mut self,
        index: usize,
        generation: u64,
        token: WriteFenceToken,
    ) -> Result<bool, CarrierError> {
        let authority = self.attacker_authority_at_mut(index, generation)?;
        if authority.fence == Some(token) {
            authority.fence = None;
            return Ok(true);
        }
        Ok(false)
    }
    pub fn rebind_player_session(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        terminal: GameSessionId,
        successor: GameSessionId,
        lease: CharacterLease,
    ) -> Result<(), CarrierError> {
        // SPELL-LOCK-2 §1.3: a slot reserved by a pending spell batch keeps its session binding
        // until that batch installs or releases; the rebind refuses retryably before any write.
        let index = self.player_slot_index(continuity, actor_ref, terminal)?;
        self.assert_slot_spell_unreserved(index)?;
        let authority = self.attacker_authority_mut(continuity, actor_ref, terminal)?;
        // Only a newer lease of the same Character, under a different session, is a successor.
        match authority.lease {
            Some(bound)
                if bound.character_id() == lease.character_id()
                    && bound.generation() < lease.generation()
                    && successor != terminal => {}
            _ => return Err(CarrierError::AttackerBindingConflict),
        }
        // One step under the runtime lock: the terminal session's fence goes with its binding.
        *authority = PlayerAttackerAuthority {
            lease: Some(lease),
            fence: None,
        };
        if let Slot::Occupied {
            game_session_id,
            lifecycle,
            ..
        } = &mut self.slots[index]
        {
            *game_session_id = Some(successor);
            lifecycle.clear_control_loss()?;
        }
        Ok(())
    }
    pub fn bind_continuation(
        &mut self,
        continuity: &NamespaceContinuityGuard,
        actor_ref: ActorRef,
        game_session_id: GameSessionId,
        reconcile: ContinuationReconcile,
    ) -> Result<(), CarrierError> {
        // Terminal: only the post-grace path may attach control. Unprovable: fail closed. Both
        // leave the slot unbound, so no damage write is admitted for the session.
        let ContinuationReconcile::Proven(lease) = reconcile else {
            return Err(CarrierError::ContinuationRefused);
        };
        let authority = self.attacker_authority_mut(continuity, actor_ref, game_session_id)?;
        // A reconstructed slot carries no fence and no other binding.
        if authority.fence.is_some() || authority.lease.is_some_and(|bound| bound != lease) {
            return Err(CarrierError::ContinuationRefused);
        }
        authority.lease = Some(lease);
        Ok(())
    }
}
